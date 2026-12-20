//! Footer 3 Exclusive Runtime Switches (`cron/jobs.json`, `slack.join_intro`, `web-token` rotation)
//! and bounded synchronous Server-Sent Events (`GET /api/v1/events`).

use std::io::Write;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, UNIX_EPOCH};

use moss_core::ask::{dir as ask_dir, Store as AskStore};
use moss_core::config::{Config, MeshRole, MossMode};
use moss_core::daemon::Paths as DaemonPaths;
use moss_core::mesh_p2p::runtime_status_path as mesh_runtime_status_path;
use moss_core::moss::act::{append_audit, audit_path};
use moss_core::proactive::{
    cron_proposals_dir, list_pending_cron_proposals, patrol_status_path, read_patrol_status,
    read_workers_status, workers_status_path, CronJob, CronMode, CronStore, CronTarget,
    CronTrigger, PatrolStatusSnapshot, WorkersStatusSnapshot,
};
use moss_core::registry::{Registry, CHANGED_FILE};
use moss_core::skills_user;
use moss_core::slack::step_up::{step_up_dir, StepUpStore};
use moss_core::slack::{
    read_status as read_slack_status, status_path as slack_status_path, SlackStatus,
};
use moss_core::slot::{now_ms, rfc3339};
use moss_core::watch::{PathWatcher, WatchEvent};
use serde::Deserialize;
use serde_json::{json, Value};

use super::auth::{format_session_cookie, scrub_secrets};
use super::{WebContext, WebResponse};

/// Hard cap on simultaneous SSE threads to prevent resource exhaustion.
pub const MAX_CONCURRENT_SSE: usize = 24;

const MACOS_OWNED_NOTE: &str = "其余 24 项客户端、引擎与 Slack 配置由 macOS cc-moss › 设置统一管理";

// ---------------------------------------------------------------- Exclusive 3 Switches

/// Serialize a [`CronJob`] into the unified Web Console JSON contract.
pub fn cron_job_to_json(j: &CronJob) -> Value {
    let (trigger_kind, schedule, run_at_ms, completed_at_ms) = match j.effective_trigger() {
        CronTrigger::Recurring { schedule } => ("recurring", schedule, None, None),
        CronTrigger::Once {
            run_at_ms,
            completed_at_ms,
        } => ("once", String::new(), Some(run_at_ms), completed_at_ms),
    };
    let (target_kind, target_id) = match j.effective_target() {
        CronTarget::Slack { channel_id } => ("slack", channel_id),
        CronTarget::Session { slot_id } => ("session", Some(slot_id)),
    };
    let (mode, prompt, command) = match &j.mode {
        CronMode::Agent { prompt } => ("agent", Some(prompt.as_str()), None),
        CronMode::NoAgent { command } => ("no_agent", None, Some(command.clone())),
    };
    let last_run_at = j.last_run_at_ms.map(rfc3339);
    json!({
        "id": j.id,
        "name": j.name,
        "trigger_kind": trigger_kind,
        "schedule": schedule,
        "run_at_ms": run_at_ms,
        "completed_at_ms": completed_at_ms,
        "target_kind": target_kind,
        "target_id": target_id,
        "mode": mode,
        "prompt": prompt,
        "command": command,
        "enabled": j.enabled,
        "silent_if_empty": j.silent_if_empty,
        "last_run_at": last_run_at,
        "last_run_at_ms": j.last_run_at_ms,
        "origin_channel": j.origin_channel,
        "origin_thread_ts": j.origin_thread_ts,
    })
}

/// `GET /api/v1/switches`
pub fn handle_switches_get(ctx: &WebContext) -> WebResponse {
    let home = ctx.moss_home();
    let cfg = Config::load_from(&ctx.cfg_path).unwrap_or_default();
    let slack_connected = read_slack_status(&ctx.state_dir).is_some_and(|s| s.connected);
    let jobs = CronStore::load(&home).unwrap_or_default();
    let cron_jobs: Vec<Value> = jobs.iter().map(cron_job_to_json).collect();

    ctx.json_ok(json!({
        "cron_jobs": cron_jobs,
        "slack_enabled": cfg.slack.enabled,
        "slack_connected": slack_connected,
        "slack_join_intro": cfg.slack.join_intro,
        "token_meta": {
            "path_display": "<state>/daemon/web-token",
            "mode": "0600",
            "agent_blocked": true,
        },
        "macos_owned_note": MACOS_OWNED_NOTE,
    }))
}

// ---------------------------------------------------------------- Unified Fleet Cron CRUD & Mute-Stop

#[derive(Debug, Deserialize)]
struct CronUpsertInput {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    trigger_kind: Option<String>,
    #[serde(default)]
    schedule: Option<String>,
    #[serde(default)]
    run_at_ms: Option<i64>,
    #[serde(default)]
    after: Option<String>,
    #[serde(default)]
    at: Option<String>,
    #[serde(default)]
    target_kind: Option<String>,
    #[serde(default)]
    target_id: Option<String>,
    #[serde(default)]
    target_channel: Option<String>,
    #[serde(default)]
    mode: Option<String>,
    #[serde(default)]
    prompt: Option<String>,
    #[serde(default)]
    command: Option<Vec<String>>,
    #[serde(default)]
    enabled: Option<bool>,
    #[serde(default)]
    silent_if_empty: Option<bool>,
}

fn build_cron_job_from_input(
    id: String,
    input: CronUpsertInput,
    existing: Option<&CronJob>,
) -> Result<CronJob, String> {
    let now = now_ms();
    let name = input
        .name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| existing.map(|e| e.name.clone()))
        .ok_or_else(|| "`name` is required".to_string())?;

    let has_trigger_input = input.trigger_kind.is_some()
        || input.schedule.is_some()
        || input.run_at_ms.is_some()
        || input.after.is_some()
        || input.at.is_some();
    let (trigger, schedule_field) = if !has_trigger_input {
        if let Some(prev) = existing {
            let eff = prev.effective_trigger();
            let s = match &eff {
                CronTrigger::Recurring { schedule } => schedule.clone(),
                CronTrigger::Once { .. } => String::new(),
            };
            (eff, s)
        } else {
            return Err("recurring cron requires `schedule` (5-field POSIX)".to_string());
        }
    } else {
        let trigger_kind = input
            .trigger_kind
            .as_deref()
            .map(|s| s.trim().to_ascii_lowercase())
            .unwrap_or_else(|| {
                if input.run_at_ms.is_some() || input.after.is_some() || input.at.is_some() {
                    "once".to_string()
                } else {
                    "recurring".to_string()
                }
            });
        match trigger_kind.as_str() {
            "recurring" => {
                let sched = input
                    .schedule
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .or_else(|| {
                        existing.and_then(|e| match e.effective_trigger() {
                            CronTrigger::Recurring { schedule } => Some(schedule),
                            CronTrigger::Once { .. } => None,
                        })
                    })
                    .ok_or_else(|| {
                        "recurring cron requires `schedule` (5-field POSIX)".to_string()
                    })?;
                (
                    CronTrigger::Recurring {
                        schedule: sched.clone(),
                    },
                    sched,
                )
            }
            "once" => {
                let run_at = if let Some(ms) = input.run_at_ms {
                    ms
                } else if let Some(ref after) = input.after {
                    let delay = crate::cmd::proactive::parse_cron_after_ms(after)
                        .map_err(|e| format!("{e:#}"))?;
                    now.saturating_add(delay)
                } else if let Some(ref at) = input.at {
                    crate::cmd::proactive::parse_cron_at_ms(at, now)
                        .map_err(|e| format!("{e:#}"))?
                } else if let Some(CronTrigger::Once { run_at_ms, .. }) =
                    existing.map(CronJob::effective_trigger)
                {
                    run_at_ms
                } else {
                    return Err(
                        "one-shot cron requires `run_at_ms`, `after` (e.g. `15m`), or `at`"
                            .to_string(),
                    );
                };
                (
                    CronTrigger::Once {
                        run_at_ms: run_at,
                        completed_at_ms: None,
                    },
                    String::new(),
                )
            }
            other => {
                return Err(format!(
                    "invalid `trigger_kind` `{other}` (expected `recurring` or `once`)"
                ));
            }
        }
    };

    let has_target_input =
        input.target_kind.is_some() || input.target_id.is_some() || input.target_channel.is_some();
    let (target, target_channel) = if !has_target_input {
        if let Some(prev) = existing {
            (prev.effective_target(), prev.target_channel.clone())
        } else {
            (CronTarget::Slack { channel_id: None }, None)
        }
    } else {
        let target_kind = input
            .target_kind
            .as_deref()
            .map(|s| s.trim().to_ascii_lowercase())
            .unwrap_or_else(|| match existing.map(CronJob::effective_target) {
                Some(CronTarget::Session { .. }) => "session".to_string(),
                _ => "slack".to_string(),
            });
        let raw_target_id = input
            .target_id
            .or(input.target_channel)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        match target_kind.as_str() {
            "slack" => (
                CronTarget::Slack {
                    channel_id: raw_target_id.clone(),
                },
                raw_target_id,
            ),
            "session" => {
                let slot_id = raw_target_id.ok_or_else(|| {
                    "session-targeted cron requires `target_id` (`moss` or `<slot_id>`)".to_string()
                })?;
                (CronTarget::Session { slot_id }, None)
            }
            other => {
                return Err(format!(
                    "invalid `target_kind` `{other}` (expected `slack` or `session`)"
                ));
            }
        }
    };

    let has_mode_input = input.mode.is_some() || input.prompt.is_some() || input.command.is_some();
    let mode = if !has_mode_input {
        if let Some(prev) = existing {
            prev.mode.clone()
        } else {
            return Err("agent cron requires non-empty `prompt`".to_string());
        }
    } else {
        let mode_kind = input
            .mode
            .as_deref()
            .map(|s| s.trim().to_ascii_lowercase())
            .unwrap_or_else(|| {
                if input.command.as_ref().is_some_and(|c| !c.is_empty()) {
                    "no_agent".to_string()
                } else {
                    "agent".to_string()
                }
            });
        match mode_kind.as_str() {
            "agent" => {
                let prompt = input
                    .prompt
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .or_else(|| {
                        existing.and_then(|e| match &e.mode {
                            CronMode::Agent { prompt } => Some(prompt.clone()),
                            CronMode::NoAgent { .. } => None,
                        })
                    })
                    .ok_or_else(|| "agent cron requires non-empty `prompt`".to_string())?;
                CronMode::Agent { prompt }
            }
            "no_agent" => {
                let command = input
                    .command
                    .filter(|c| !c.is_empty())
                    .or_else(|| {
                        existing.and_then(|e| match &e.mode {
                            CronMode::NoAgent { command } => Some(command.clone()),
                            CronMode::Agent { .. } => None,
                        })
                    })
                    .ok_or_else(|| {
                        "no_agent cron requires non-empty `command` argv array".to_string()
                    })?;
                CronMode::NoAgent { command }
            }
            other => {
                return Err(format!(
                    "invalid `mode` `{other}` (expected `agent` or `no_agent`)"
                ));
            }
        }
    };

    let job = CronJob {
        id,
        name,
        schedule: schedule_field,
        enabled: input
            .enabled
            .unwrap_or_else(|| existing.is_none_or(|e| e.enabled)),
        mode,
        target_channel,
        silent_if_empty: input
            .silent_if_empty
            .unwrap_or_else(|| existing.is_none_or(|e| e.silent_if_empty)),
        last_run_slot: existing.and_then(|e| e.last_run_slot),
        last_run_at_ms: existing.and_then(|e| e.last_run_at_ms),
        last_output_hash: existing.and_then(|e| e.last_output_hash.clone()),
        trigger: Some(trigger),
        target: Some(target),
        origin_channel: existing.and_then(|e| e.origin_channel.clone()),
        origin_thread_ts: existing.and_then(|e| e.origin_thread_ts.clone()),
        execution: existing.and_then(|e| e.execution),
        preflight_cmd: existing.and_then(|e| e.preflight_cmd.clone()),
        model: existing.and_then(|e| e.model.clone()),
        effort: existing.and_then(|e| e.effort.clone()),
        max_turns: existing.and_then(|e| e.max_turns),
        timeout_secs: existing.and_then(|e| e.timeout_secs),
        delivery: existing.and_then(|e| e.delivery),
        failure_delivery: existing.and_then(|e| e.failure_delivery),
        active_hours: existing.and_then(|e| e.active_hours.clone()),
        catch_up: existing.and_then(|e| e.catch_up),
        workdir: existing.and_then(|e| e.workdir.clone()),
    };
    job.validate().map_err(|e| format!("{e:#}"))?;
    Ok(job)
}

/// `GET /api/v1/cron`
pub fn handle_cron_list(ctx: &WebContext) -> WebResponse {
    let home = ctx.moss_home();
    let jobs = CronStore::load(&home).unwrap_or_default();
    let cron_jobs: Vec<Value> = jobs.iter().map(cron_job_to_json).collect();
    let pending_proposals = list_pending_cron_proposals(&ctx.state_dir).unwrap_or_default();
    ctx.json_ok(json!({
        "jobs": cron_jobs,
        "cron_jobs": cron_jobs,
        "pending_proposals": pending_proposals,
    }))
}

/// `POST /api/v1/cron`
pub fn handle_cron_create(ctx: &WebContext, body: &[u8]) -> WebResponse {
    if let Err(resp) = super::require_host_mode(ctx) {
        return resp;
    }
    let input: CronUpsertInput = match serde_json::from_slice(body) {
        Ok(v) => v,
        Err(e) => {
            return ctx.json_error(400, "invalid_json", &format!("invalid request body: {e}"));
        }
    };
    let id = format!(
        "cron-{}",
        moss_core::registry::generate_slot_id().to_lowercase()
    );
    let job = match build_cron_job_from_input(id, input, None) {
        Ok(j) => j,
        Err(msg) => return ctx.json_error(400, "invalid_cron_job", &msg),
    };
    let home = ctx.moss_home();
    if let Err(e) = CronStore::mutate_locked(&home, |jobs| {
        jobs.push(job.clone());
        Ok(())
    }) {
        return ctx.json_error(400, "cron_create_failed", &format!("{e:#}"));
    }

    let audit_line = json!({
        "schema": 1,
        "at": rfc3339(now_ms()),
        "by": "web-console",
        "action": "cron_create",
        "args": [job.id, job.name],
        "outcome": "done",
        "message": format!("Owner 在控制台新建了定时任务 `{}`（{}）", job.name, job.id),
    });
    let _ = append_audit(&audit_path(&ctx.state_dir), &audit_line.to_string());

    ctx.json_ok(json!({
        "ok": true,
        "job": cron_job_to_json(&job),
    }))
}

/// `PUT /api/v1/cron/:id`
pub fn handle_cron_update(ctx: &WebContext, id: &str, body: &[u8]) -> WebResponse {
    if let Err(resp) = super::require_host_mode(ctx) {
        return resp;
    }
    let input: CronUpsertInput = match serde_json::from_slice(body) {
        Ok(v) => v,
        Err(e) => {
            return ctx.json_error(400, "invalid_json", &format!("invalid request body: {e}"));
        }
    };
    let target_id = id.trim().to_string();
    if target_id.is_empty() {
        return ctx.json_error(400, "invalid_id", "cron job id is required");
    }
    let home = ctx.moss_home();
    let mut not_found = false;
    let res = CronStore::mutate_locked(&home, |jobs| {
        let Some(pos) = jobs.iter().position(|j| j.id == target_id) else {
            not_found = true;
            anyhow::bail!("cron job `{target_id}` not found");
        };
        let updated = build_cron_job_from_input(target_id.clone(), input, Some(&jobs[pos]))
            .map_err(|msg| anyhow::anyhow!("{msg}"))?;
        jobs[pos] = updated.clone();
        Ok(updated)
    });
    let job = match res {
        Ok(j) => j,
        Err(e) => {
            let status = if not_found { 404 } else { 400 };
            return ctx.json_error(status, "cron_update_failed", &format!("{e:#}"));
        }
    };

    let audit_line = json!({
        "schema": 1,
        "at": rfc3339(now_ms()),
        "by": "web-console",
        "action": "cron_update",
        "args": [job.id, job.name],
        "outcome": "done",
        "message": format!("Owner 在控制台编辑了定时任务 `{}`（{}）", job.name, job.id),
    });
    let _ = append_audit(&audit_path(&ctx.state_dir), &audit_line.to_string());

    ctx.json_ok(json!({
        "ok": true,
        "job": cron_job_to_json(&job),
    }))
}

/// `DELETE /api/v1/cron/:id`
pub fn handle_cron_delete(ctx: &WebContext, id: &str) -> WebResponse {
    if let Err(resp) = super::require_host_mode(ctx) {
        return resp;
    }
    let target_id = id.trim().to_string();
    if target_id.is_empty() {
        return ctx.json_error(400, "invalid_id", "cron job id is required");
    }
    let home = ctx.moss_home();
    let mut not_found = false;
    let res = CronStore::mutate_locked(&home, |jobs| {
        let Some(pos) = jobs.iter().position(|j| j.id == target_id) else {
            not_found = true;
            anyhow::bail!("cron job `{target_id}` not found");
        };
        Ok(jobs.remove(pos))
    });
    let removed = match res {
        Ok(j) => j,
        Err(e) => {
            let status = if not_found { 404 } else { 400 };
            return ctx.json_error(status, "cron_delete_failed", &format!("{e:#}"));
        }
    };

    let audit_line = json!({
        "schema": 1,
        "at": rfc3339(now_ms()),
        "by": "web-console",
        "action": "cron_delete",
        "args": [removed.id, removed.name],
        "outcome": "done",
        "message": format!("Owner 在控制台删除了定时任务 `{}`（{}）", removed.name, removed.id),
    });
    let _ = append_audit(&audit_path(&ctx.state_dir), &audit_line.to_string());

    ctx.json_ok(json!({
        "ok": true,
        "deleted": true,
        "id": removed.id,
    }))
}

/// `POST /api/v1/cron/:id/run`
pub fn handle_cron_run(ctx: &WebContext, id: &str) -> WebResponse {
    if let Err(resp) = super::require_host_mode(ctx) {
        return resp;
    }
    let target_id = id.trim().to_string();
    if target_id.is_empty() {
        return ctx.json_error(400, "invalid_id", "cron job id is required");
    }
    let home = ctx.moss_home();
    let jobs = CronStore::load(&home).unwrap_or_default();
    let Some(job) = jobs.into_iter().find(|j| j.id == target_id) else {
        return ctx.json_error(
            404,
            "not_found",
            &format!("cron job `{target_id}` not found"),
        );
    };

    let state = ctx.state_dir.clone();
    let cfg_path = ctx.cfg_path.clone();
    let run_id = job.id.clone();
    let _ = std::thread::Builder::new()
        .name("moss-web-cron-run".into())
        .spawn(move || {
            let _ = crate::cmd::proactive::trigger_cron_job_now(&state, &cfg_path, &run_id);
        });

    let audit_line = json!({
        "schema": 1,
        "at": rfc3339(now_ms()),
        "by": "web-console",
        "action": "cron_run",
        "args": [job.id, job.name],
        "outcome": "done",
        "message": format!("Owner 在控制台手动触发了定时任务 `{}`（{}）", job.name, job.id),
    });
    let _ = append_audit(&audit_path(&ctx.state_dir), &audit_line.to_string());

    ctx.json_ok(json!({
        "ok": true,
        "queued": true,
        "id": job.id,
    }))
}

#[derive(Debug, Deserialize)]
struct MuteStopInput {
    muted: bool,
}

/// `POST /api/v1/team/member/:slot_id/mute-stop` (Owner Decision D3 per-slot mute toggle).
pub fn handle_team_member_mute_stop(ctx: &WebContext, slot_id: &str, body: &[u8]) -> WebResponse {
    let input: MuteStopInput = match serde_json::from_slice(body) {
        Ok(v) => v,
        Err(e) => {
            return ctx.json_error(400, "invalid_json", &format!("invalid request body: {e}"));
        }
    };
    let clean_slot_id = slot_id.trim();
    if clean_slot_id.is_empty() {
        return ctx.json_error(400, "invalid_slot_id", "slot_id is required");
    }
    let db_path = ctx.state_dir.join("registry.db");
    let registry = match Registry::open(&db_path) {
        Ok(r) => r,
        Err(e) => return ctx.json_error(500, "registry_error", &format!("{e:#}")),
    };
    let slots = registry.slots().unwrap_or_default();
    if !slots.iter().any(|s| s.slot_id == clean_slot_id) {
        return ctx.json_error(
            404,
            "not_found",
            &format!("session `{clean_slot_id}` not found"),
        );
    }
    if let Err(e) = registry.set_stop_notify_muted(clean_slot_id, input.muted) {
        return ctx.json_error(500, "update_failed", &format!("{e:#}"));
    }

    let audit_line = json!({
        "schema": 1,
        "at": rfc3339(now_ms()),
        "by": "web-console",
        "action": "team.mute_stop",
        "args": [clean_slot_id, input.muted],
        "outcome": "done",
        "message": format!(
            "Owner 将会话 {clean_slot_id} 的 Stop 完成通知设为{}",
            if input.muted { "静音" } else { "开启" }
        ),
    });
    let _ = append_audit(&audit_path(&ctx.state_dir), &audit_line.to_string());

    ctx.json_ok(json!({
        "ok": true,
        "slot_id": clean_slot_id,
        "stop_notify_muted": input.muted,
    }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PatchSwitchesBody {
    #[serde(default)]
    slack_join_intro: Option<bool>,
    #[serde(default)]
    cron_toggles: Option<Vec<CronToggleInput>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CronToggleInput {
    id: String,
    enabled: bool,
}

/// `PATCH /api/v1/switches`
///
/// Strictly accepts ONLY `slack_join_intro` and `cron_toggles`. Any unknown or
/// macOS-owned config key (e.g. `moss.backend`, `slack.allow_dm`, `web.port`)
/// is rejected fail-closed with `400 Bad Request`.
pub fn handle_switches_patch(ctx: &WebContext, body: &[u8]) -> WebResponse {
    let input: PatchSwitchesBody = match serde_json::from_slice(body) {
        Ok(v) => v,
        Err(e) => {
            return ctx.json_error(
                400,
                "forbidden_setting",
                &format!(
                    "Only `slack_join_intro` and `cron_toggles` may be changed here; other settings belong to macOS cc-moss Settings ({e})"
                ),
            );
        }
    };

    if input.slack_join_intro.is_none() && input.cron_toggles.is_none() {
        return ctx.json_error(
            400,
            "empty_patch",
            "Provide `slack_join_intro` and/or `cron_toggles`",
        );
    }

    if input.slack_join_intro.is_some() {
        if let Err(resp) = super::require_slack_enabled(ctx) {
            return resp;
        }
    }
    if input.cron_toggles.is_some() {
        if let Err(resp) = super::require_host_mode(ctx) {
            return resp;
        }
    }

    if let Some(join_intro) = input.slack_join_intro {
        let val = if join_intro { "true" } else { "false" };
        if let Err(e) = crate::cmd::config::store_at(&ctx.cfg_path, "slack.join_intro", val) {
            return ctx.json_error(500, "config_write_failed", &format!("{e:#}"));
        }
    }

    if let Some(ref toggles) = input.cron_toggles {
        let home = ctx.moss_home();
        let res = CronStore::mutate_locked(&home, |jobs| {
            for toggle in toggles {
                let Some(job) = jobs.iter_mut().find(|j| j.id == toggle.id) else {
                    anyhow::bail!("cron job `{}` not found", toggle.id);
                };
                job.enabled = toggle.enabled;
            }
            Ok(())
        });
        if let Err(e) = res {
            let msg = format!("{e:#}");
            let code = if msg.contains("not found") { 404 } else { 400 };
            return ctx.json_error(code, "cron_toggle_failed", &msg);
        }
    }

    let tok = ctx.current_token_snapshot();
    let mut audit_args: Vec<String> = Vec::new();
    let mut summary_parts: Vec<String> = Vec::new();
    if let Some(join_intro) = input.slack_join_intro {
        audit_args.push(format!("slack.join_intro={join_intro}"));
        summary_parts.push(format!(
            "入群自我介绍={}",
            if join_intro { "开" } else { "关" }
        ));
    }
    if let Some(ref toggles) = input.cron_toggles {
        for toggle in toggles {
            let clean_id: String = scrub_secrets(&toggle.id, &tok)
                .chars()
                .filter(|c| !c.is_control())
                .take(64)
                .collect();
            audit_args.push(format!("cron:{clean_id}={}", toggle.enabled));
            summary_parts.push(format!(
                "定时任务 {clean_id}={}",
                if toggle.enabled { "启用" } else { "停用" }
            ));
        }
    }
    let audit_line = json!({
        "schema": 1,
        "at": rfc3339(now_ms()),
        "by": "web-console",
        "action": "update_switches",
        "args": audit_args,
        "outcome": "done",
        "message": format!("Owner 调整了运行开关：{}", summary_parts.join("，")),
    });
    let _ = append_audit(&audit_path(&ctx.state_dir), &audit_line.to_string());

    handle_switches_get(ctx)
}

/// `POST /api/v1/switches/rotate-token`
///
/// Atomically rotates `<state>/daemon/web-token` (`0o600`), invalidates all prior sessions,
/// bumps `auth_epoch` to disconnect active SSE streams, issues a fresh `HttpOnly; SameSite=Strict`
/// session cookie + CSRF token, and writes a secret-free audit log entry.
pub fn handle_switches_rotate_token(ctx: &WebContext) -> WebResponse {
    let (new_sid, new_csrf) = match ctx.rotate_and_issue_session() {
        Ok(pair) => pair,
        Err(e) => {
            return ctx.json_error(500, "rotate_failed", &format!("{e:#}"));
        }
    };

    let audit_line = json!({
        "schema": 1,
        "at": rfc3339(now_ms()),
        "by": "web-console",
        "action": "rotate_web_token",
        "args": [],
        "outcome": "done",
        "message": "Owner 轮换了本机 Web Console 访问令牌并刷新了会话",
    });
    let _ = append_audit(&audit_path(&ctx.state_dir), &audit_line.to_string());

    let mut resp = ctx.json_ok(json!({
        "rotated": true,
        "csrf_token": new_csrf,
    }));
    resp.add_header("Set-Cookie", format_session_cookie(&new_sid));
    resp
}

// ---------------------------------------------------------------- SSE Stream (`GET /api/v1/events`)

struct SseCounterGuard(Arc<AtomicUsize>);

impl Drop for SseCounterGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

fn try_acquire_sse_slot(counter: &Arc<AtomicUsize>) -> Option<SseCounterGuard> {
    let mut cur = counter.load(Ordering::SeqCst);
    loop {
        if cur >= MAX_CONCURRENT_SSE {
            return None;
        }
        match counter.compare_exchange(cur, cur + 1, Ordering::SeqCst, Ordering::SeqCst) {
            Ok(_) => return Some(SseCounterGuard(Arc::clone(counter))),
            Err(next) => cur = next,
        }
    }
}

const SSE_WRITE_TIMEOUT: Duration = Duration::from_secs(5);
const SSE_NOOP_COALESCE: Duration = Duration::from_millis(50);
const SSE_COALESCE_SLICE: Duration = Duration::from_millis(10);

fn sleep_interruptible(ctx: &WebContext, initial_epoch: u64, duration: Duration) -> bool {
    let Some(deadline) = Instant::now().checked_add(duration) else {
        return !ctx.should_stop() && ctx.auth_epoch.load(Ordering::SeqCst) == initial_epoch;
    };
    loop {
        if ctx.should_stop() || ctx.auth_epoch.load(Ordering::SeqCst) != initial_epoch {
            return false;
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return true;
        }
        std::thread::sleep(remaining.min(SSE_COALESCE_SLICE));
    }
}

struct TimedSseWriter {
    tx: Option<std::sync::mpsc::SyncSender<Vec<u8>>>,
    ack: std::sync::mpsc::Receiver<std::io::Result<()>>,
    writer_thread: Option<std::thread::JoinHandle<()>>,
    timed_out: bool,
    timeout: Duration,
}

impl TimedSseWriter {
    fn spawn(
        mut writer: Box<dyn Write + Send + 'static>,
        slot_guard: SseCounterGuard,
        timeout: Duration,
    ) -> std::io::Result<Self> {
        let (tx, rx) = std::sync::mpsc::sync_channel::<Vec<u8>>(1);
        let (ack_tx, ack_rx) = std::sync::mpsc::sync_channel::<std::io::Result<()>>(1);
        let handle = std::thread::Builder::new()
            .name("moss-web-sse-io".into())
            .spawn(move || {
                let _guard = slot_guard;
                while let Ok(bytes) = rx.recv() {
                    let res = writer.write_all(&bytes).and_then(|()| writer.flush());
                    let is_err = res.is_err();
                    let _ = ack_tx.send(res);
                    if is_err {
                        break;
                    }
                }
            })?;
        Ok(Self {
            tx: Some(tx),
            ack: ack_rx,
            writer_thread: Some(handle),
            timed_out: false,
            timeout,
        })
    }

    fn send_bytes(&mut self, bytes: Vec<u8>) -> std::io::Result<()> {
        let Some(ref tx) = self.tx else {
            return Err(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "sse writer closed",
            ));
        };
        tx.send(bytes).map_err(|_| {
            std::io::Error::new(std::io::ErrorKind::BrokenPipe, "sse writer exited")
        })?;
        match self.ack.recv_timeout(self.timeout) {
            Ok(Ok(())) => Ok(()),
            Ok(Err(e)) => Err(e),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                self.timed_out = true;
                self.tx.take();
                Err(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    "sse client write timed out",
                ))
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => Err(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "sse writer disconnected",
            )),
        }
    }

    fn send_chunk(&mut self, payload: &[u8]) -> std::io::Result<()> {
        let mut buf = Vec::with_capacity(payload.len() + 24);
        let _ = write!(&mut buf, "{:x}\r\n", payload.len());
        buf.extend_from_slice(payload);
        buf.extend_from_slice(b"\r\n");
        self.send_bytes(buf)
    }
}

impl Drop for TimedSseWriter {
    fn drop(&mut self) {
        self.tx.take();
        if !self.timed_out {
            if let Some(handle) = self.writer_thread.take() {
                let _ = handle.join();
            }
        }
    }
}

/// Hand off an authenticated `GET /api/v1/events` request to a bounded sync worker thread
/// streaming HTTP/1.1 chunked `text/event-stream`.
pub fn spawn_sse_stream(ctx: Arc<WebContext>, request: tiny_http::Request, initial_epoch: u64) {
    // Prune and reap any already-finished SSE threads before spawning a new one.
    if let Ok(mut list) = ctx.sse_workers.lock() {
        let mut active = Vec::with_capacity(list.len());
        for handle in list.drain(..) {
            if handle.is_finished() {
                let _ = handle.join();
            } else {
                active.push(handle);
            }
        }
        *list = active;
    }

    if ctx.should_stop() {
        let resp = ctx.json_error(503, "server_stopping", "Server is shutting down");
        super::send_response(request, resp);
        return;
    }

    let Some(slot_guard) = try_acquire_sse_slot(&ctx.sse_active) else {
        let msg = format!("Maximum concurrent event streams ({MAX_CONCURRENT_SSE}) reached");
        let resp = ctx.json_error(503, "too_many_streams", &msg);
        super::send_response(request, resp);
        return;
    };

    let worker_ctx = Arc::clone(&ctx);
    let spawn_res = std::thread::Builder::new()
        .name("moss-web-sse".into())
        .spawn(move || {
            run_sse_loop(&worker_ctx, request, slot_guard, initial_epoch);
        });
    if let Ok(handle) = spawn_res {
        let mut list = ctx.sse_workers.lock().unwrap_or_else(|p| p.into_inner());
        list.push(handle);
    }
}

fn run_sse_loop(
    ctx: &WebContext,
    request: tiny_http::Request,
    slot_guard: SseCounterGuard,
    initial_epoch: u64,
) {
    let Ok(mut writer) =
        TimedSseWriter::spawn(request.into_writer(), slot_guard, SSE_WRITE_TIMEOUT)
    else {
        return;
    };
    let headers = concat!(
        "HTTP/1.1 200 OK\r\n",
        "Content-Type: text/event-stream; charset=utf-8\r\n",
        "Cache-Control: no-store\r\n",
        "Transfer-Encoding: chunked\r\n",
        "Connection: close\r\n",
        "X-Accel-Buffering: no\r\n",
        "X-Frame-Options: DENY\r\n",
        "X-Content-Type-Options: nosniff\r\n",
        "Referrer-Policy: no-referrer\r\n",
        "Cross-Origin-Resource-Policy: same-origin\r\n",
        "Cross-Origin-Opener-Policy: same-origin\r\n",
        "\r\n"
    );
    if writer.send_bytes(headers.as_bytes().to_vec()).is_err() {
        return;
    }

    if ctx.auth_epoch.load(Ordering::SeqCst) != initial_epoch {
        let _ = writer.send_bytes(b"0\r\n\r\n".to_vec());
        return;
    }

    let moss_home = ctx.moss_home();
    // Register filesystem watches BEFORE computing the initial fingerprint so
    // any concurrent state mutation is delivered immediately after the pulse.
    let mut watcher = PathWatcher::new(&sse_watch_paths(&ctx.state_dir, &moss_home, &ctx.cfg_path));

    let mut cache = SemanticSnapshotCache::default();
    let init_pending = pending_summary(&ctx.state_dir, &moss_home);
    let init_data = json!({
        "kind": "overview",
        "step_up_pending": init_pending.slack_pending_total,
        "slack_pending_total": init_pending.slack_pending_total,
        "earliest_step_up_sec": init_pending.earliest_step_up_sec,
        "ts": now_ms(),
    });
    let init_frame = format!("retry: 3000\n\nevent: pulse\ndata: {init_data}\n\n");
    if writer.send_chunk(init_frame.as_bytes()).is_err() {
        return;
    }

    let mut last_fp = compute_state_fingerprint(
        &ctx.state_dir,
        &moss_home,
        &ctx.cfg_path,
        &init_pending,
        &mut cache,
    );
    let mut last_poll = Instant::now();
    let mut last_heartbeat = Instant::now();
    let mut last_keepalive = Instant::now();

    while !ctx.should_stop() {
        let ev = watcher.wait_timeout(Duration::from_millis(200), Some(&ctx.web_stop));
        if ctx.should_stop() || ctx.auth_epoch.load(Ordering::SeqCst) != initial_epoch {
            break;
        }
        let now_inst = Instant::now();

        if ev == WatchEvent::Changed || now_inst.duration_since(last_poll) >= Duration::from_secs(2)
        {
            last_poll = now_inst;
            let _ = ctx.sync_disk_token();
            if ctx.auth_epoch.load(Ordering::SeqCst) != initial_epoch {
                break;
            }
            let pending = pending_summary(&ctx.state_dir, &moss_home);
            let fp = compute_state_fingerprint(
                &ctx.state_dir,
                &moss_home,
                &ctx.cfg_path,
                &pending,
                &mut cache,
            );
            // Non-blocking drain of any watch event self-produced during read probes
            // (e.g. lockfile touch in `pending_summary`) before waiting again.
            let _ = watcher.wait_timeout(Duration::ZERO, Some(&ctx.web_stop));
            if fp != last_fp {
                let kinds = diff_kinds(&last_fp, &fp);
                last_fp = fp;
                for kind in kinds {
                    let data = json!({
                        "kind": kind,
                        "step_up_pending": pending.slack_pending_total,
                        "slack_pending_total": pending.slack_pending_total,
                        "earliest_step_up_sec": pending.earliest_step_up_sec,
                        "ts": now_ms(),
                    });
                    let frame = format!("event: state\ndata: {data}\n\n");
                    if writer.send_chunk(frame.as_bytes()).is_err() {
                        return;
                    }
                }
                last_heartbeat = now_inst;
                last_keepalive = now_inst;
                continue;
            }
            if ev == WatchEvent::Changed
                && !sleep_interruptible(ctx, initial_epoch, SSE_NOOP_COALESCE)
            {
                break;
            }
        }

        if now_inst.duration_since(last_heartbeat) >= Duration::from_secs(15) {
            last_heartbeat = now_inst;
            last_keepalive = now_inst;
            let pending = pending_summary(&ctx.state_dir, &moss_home);
            let data = json!({
                "kind": "heartbeat",
                "step_up_pending": pending.slack_pending_total,
                "slack_pending_total": pending.slack_pending_total,
                "earliest_step_up_sec": pending.earliest_step_up_sec,
                "ts": now_ms(),
            });
            let frame = format!("event: pulse\ndata: {data}\n\n");
            if writer.send_chunk(frame.as_bytes()).is_err() {
                return;
            }
        } else if now_inst.duration_since(last_keepalive) >= Duration::from_secs(4) {
            // Lightweight SSE comment probes peer liveness so navigated-away tabs
            // release their slot and `PathWatcher` FDs within <=4s without emitting events.
            last_keepalive = now_inst;
            if writer.send_chunk(b": keepalive\n\n").is_err() {
                return;
            }
        }
    }

    let _ = writer.send_bytes(b"0\r\n\r\n".to_vec());
}

fn sse_watch_paths(state_dir: &Path, moss_home: &Path, cfg_path: &Path) -> Vec<PathBuf> {
    let daemon_dir = DaemonPaths::new(state_dir).dir;
    let mut paths = vec![
        state_dir.join(CHANGED_FILE),
        state_dir.to_path_buf(),
        audit_path(state_dir),
        daemon_dir.clone(),
        daemon_dir.join("web-token"),
        state_dir.join("mesh"),
        mesh_runtime_status_path(state_dir),
        patrol_status_path(state_dir),
        workers_status_path(state_dir),
        slack_status_path(state_dir),
        step_up_dir(state_dir),
        ask_dir(state_dir),
        cron_proposals_dir(state_dir),
        moss_home.join("cron"),
        moss_home.join("cron/jobs.json"),
        moss_home.join("todos"),
        moss_home.join("todos/index.json"),
        skills_user::proposals_dir(moss_home),
        cfg_path.to_path_buf(),
    ];
    if let Some(cfg_dir) = cfg_path.parent() {
        if !cfg_dir.as_os_str().is_empty() {
            paths.push(cfg_dir.to_path_buf());
        }
    }
    paths
}

struct PendingSummary {
    slack_pending_total: usize,
    earliest_step_up_sec: Option<i64>,
}

fn pending_summary(state_dir: &Path, moss_home: &Path) -> PendingSummary {
    let now = now_ms();
    let step_ups = StepUpStore::list_pending(state_dir, now).unwrap_or_default();
    let earliest_step_up_sec = step_ups
        .iter()
        .map(|r| (r.expires_at_ms - now).max(0) / 1000)
        .min();
    let open_asks = AskStore::new(state_dir).open(now);
    let pending_proposals = skills_user::list_pending_proposals(moss_home).unwrap_or_default();
    let pending_cron_proposals = list_pending_cron_proposals(state_dir).unwrap_or_default();
    PendingSummary {
        slack_pending_total: step_ups.len()
            + open_asks.len()
            + pending_proposals.len()
            + pending_cron_proposals.len(),
        earliest_step_up_sec,
    }
}

type FileSig = (u128, u64, u64);
type DirSig = (u128, usize);
type CapabilitiesSig = (bool, MossMode, bool, MeshRole, usize);
type MeshCfgSig = (MeshRole, Option<String>, bool, usize, usize);

#[derive(Default)]
struct SemanticSnapshotCache {
    patrol_sig: Option<FileSig>,
    patrol_semantic: Option<PatrolStatusSnapshot>,
    workers_sig: Option<FileSig>,
    workers_semantic: Option<WorkersStatusSnapshot>,
    slack_sig: Option<FileSig>,
    slack_status: Option<SlackStatus>,
    cfg_sig: Option<FileSig>,
    capabilities_sig: CapabilitiesSig,
    mesh_cfg_sig: MeshCfgSig,
}

impl SemanticSnapshotCache {
    fn patrol_semantic(&mut self, state_dir: &Path) -> Option<PatrolStatusSnapshot> {
        let sig = file_sig(&patrol_status_path(state_dir));
        if self.patrol_sig != Some(sig) {
            self.patrol_sig = Some(sig);
            self.patrol_semantic = read_patrol_status(state_dir).map(|s| s.semantic_key());
        }
        self.patrol_semantic.clone()
    }

    fn workers_semantic(&mut self, state_dir: &Path) -> Option<WorkersStatusSnapshot> {
        let sig = file_sig(&workers_status_path(state_dir));
        if self.workers_sig != Some(sig) {
            self.workers_sig = Some(sig);
            self.workers_semantic = read_workers_status(state_dir).map(|s| s.semantic_key());
        }
        self.workers_semantic.clone()
    }

    fn slack_status(&mut self, state_dir: &Path) -> Option<SlackStatus> {
        let sig = file_sig(&slack_status_path(state_dir));
        if self.slack_sig != Some(sig) {
            self.slack_sig = Some(sig);
            self.slack_status = read_slack_status(state_dir);
        }
        self.slack_status.clone()
    }

    fn refresh_config(&mut self, cfg_path: &Path) {
        let sig = file_sig(cfg_path);
        if self.cfg_sig != Some(sig) {
            self.cfg_sig = Some(sig);
            let cfg = Config::load_from(cfg_path).unwrap_or_default();
            self.capabilities_sig = (
                cfg.moss.enabled,
                cfg.moss.mode,
                cfg.slack.enabled,
                cfg.mesh.role,
                cfg.peers.len(),
            );
            self.mesh_cfg_sig = (
                cfg.mesh.role,
                cfg.mesh.listen_addr,
                cfg.mesh.allow_cross_zone_relay,
                cfg.zones.len(),
                cfg.peers.len(),
            );
        }
    }

    fn capabilities_sig(&mut self, cfg_path: &Path) -> CapabilitiesSig {
        self.refresh_config(cfg_path);
        self.capabilities_sig
    }

    fn mesh_cfg_sig(&mut self, cfg_path: &Path) -> MeshCfgSig {
        self.refresh_config(cfg_path);
        self.mesh_cfg_sig.clone()
    }
}

#[derive(PartialEq, Eq)]
struct StateFingerprint {
    step_up_sig: (DirSig, DirSig, DirSig, DirSig, usize, bool),
    switches_sig: (FileSig, FileSig),
    todos_sig: FileSig,
    audit_sig: FileSig,
    mesh_sig: (FileSig, MeshCfgSig),
    overview_sig: (
        Option<PatrolStatusSnapshot>,
        Option<WorkersStatusSnapshot>,
        Option<SlackStatus>,
        CapabilitiesSig,
    ),
}

fn compute_state_fingerprint(
    state_dir: &Path,
    moss_home: &Path,
    cfg_path: &Path,
    pending: &PendingSummary,
    cache: &mut SemanticSnapshotCache,
) -> StateFingerprint {
    StateFingerprint {
        step_up_sig: (
            dir_sig(&step_up_dir(state_dir)),
            dir_sig(&ask_dir(state_dir)),
            dir_sig(&skills_user::proposals_dir(moss_home)),
            dir_sig(&cron_proposals_dir(state_dir)),
            pending.slack_pending_total,
            pending.earliest_step_up_sec.is_some(),
        ),
        switches_sig: (
            file_sig(&moss_home.join("cron/jobs.json")),
            file_sig(cfg_path),
        ),
        todos_sig: file_sig(&moss_home.join("todos/index.json")),
        audit_sig: file_sig(&audit_path(state_dir)),
        mesh_sig: (
            file_sig(&mesh_runtime_status_path(state_dir)),
            cache.mesh_cfg_sig(cfg_path),
        ),
        overview_sig: (
            cache.patrol_semantic(state_dir),
            cache.workers_semantic(state_dir),
            cache.slack_status(state_dir),
            cache.capabilities_sig(cfg_path),
        ),
    }
}

fn diff_kinds(prev: &StateFingerprint, next: &StateFingerprint) -> Vec<&'static str> {
    let mut kinds = Vec::with_capacity(6);
    if prev.step_up_sig != next.step_up_sig {
        kinds.push("step_up");
    }
    if prev.switches_sig != next.switches_sig {
        kinds.push("switches");
    }
    if prev.todos_sig != next.todos_sig {
        kinds.push("todos");
    }
    if prev.audit_sig != next.audit_sig {
        kinds.push("audit");
    }
    if prev.mesh_sig != next.mesh_sig {
        kinds.push("mesh");
    }
    if prev.overview_sig != next.overview_sig {
        kinds.push("overview");
    }
    kinds
}

fn file_sig(path: &Path) -> FileSig {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return (0, 0, 0);
    };
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    (mtime, meta.len(), meta.ino())
}

fn dir_sig(path: &Path) -> DirSig {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return (0, 0);
    };
    if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
        return (0, 0);
    }
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let count = std::fs::read_dir(path)
        .ok()
        .map(|rd| rd.flatten().take(256).count())
        .unwrap_or(0);
    (mtime, count)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::net::TcpStream;
    use std::sync::atomic::AtomicBool;

    use moss_core::moss::home_dir as moss_home_dir;
    use moss_core::proactive::{CronJob, CronMode};

    #[test]
    fn sse_slot_cap_enforces_24_concurrent_streams_and_releases_on_drop() {
        assert_eq!(MAX_CONCURRENT_SSE, 24);
        let counter = Arc::new(AtomicUsize::new(0));
        let mut guards = Vec::with_capacity(MAX_CONCURRENT_SSE);
        for _ in 0..MAX_CONCURRENT_SSE {
            guards.push(
                try_acquire_sse_slot(&counter)
                    .expect("expected slot within MAX_CONCURRENT_SSE cap"),
            );
        }
        assert_eq!(counter.load(Ordering::SeqCst), MAX_CONCURRENT_SSE);
        assert!(
            try_acquire_sse_slot(&counter).is_none(),
            "25th SSE slot must be rejected when cap is full"
        );
        guards.pop();
        assert_eq!(counter.load(Ordering::SeqCst), MAX_CONCURRENT_SSE - 1);
        assert!(
            try_acquire_sse_slot(&counter).is_some(),
            "slot must be re-acquirable immediately after guard drops"
        );
        drop(guards);
        assert_eq!(counter.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn sse_wakes_promptly_on_cron_change() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        let cfg = dir.path().join("config.toml");
        std::fs::create_dir_all(&state).unwrap();
        std::fs::write(&cfg, "").unwrap();

        let daemon_stop = Arc::new(AtomicBool::new(false));
        let mut handle =
            super::super::spawn_server(state.clone(), cfg, 0, Arc::clone(&daemon_stop)).unwrap();
        let token = std::fs::read_to_string(state.join("daemon/web-token"))
            .unwrap()
            .trim()
            .to_string();

        // Open SSE stream directly with Bearer token.
        let mut stream = TcpStream::connect(("127.0.0.1", handle.port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let req = format!(
            "GET /api/v1/events HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {token}\r\n\r\n",
            handle.port
        );
        stream.write_all(req.as_bytes()).unwrap();

        let mut head = String::new();
        let mut buf = [0u8; 2048];
        for _ in 0..10 {
            let n = stream.read(&mut buf).unwrap();
            head.push_str(&String::from_utf8_lossy(&buf[..n]));
            if head.contains("event: pulse") {
                break;
            }
        }
        assert!(
            head.contains("event: pulse"),
            "missing initial pulse: {head}"
        );

        // Wait briefly so the watcher is settled in wait_timeout, then mutate cron/jobs.json.
        std::thread::sleep(Duration::from_millis(60));
        let moss_home = moss_home_dir(&state);
        let started = Instant::now();
        CronStore::save_atomic(
            &moss_home,
            &[CronJob {
                id: "fast-wake".into(),
                name: "Fast Wake".into(),
                schedule: "0 3 * * *".into(),
                enabled: true,
                mode: CronMode::NoAgent {
                    command: vec!["/usr/bin/true".into()],
                },
                target_channel: None,
                silent_if_empty: true,
                last_run_slot: None,
                last_run_at_ms: None,
                last_output_hash: None,
                trigger: None,
                target: None,
                origin_channel: None,
                origin_thread_ts: None,
                execution: None,
                preflight_cmd: None,
                model: None,
                effort: None,
                max_turns: None,
                timeout_secs: None,
                delivery: None,
                failure_delivery: None,
                active_hours: None,
                catch_up: None,
                workdir: None,
            }],
        )
        .unwrap();

        stream
            .set_read_timeout(Some(Duration::from_millis(800)))
            .unwrap();
        let mut acc = String::new();
        for _ in 0..10 {
            let n = stream.read(&mut buf).unwrap_or(0);
            if n == 0 {
                break;
            }
            acc.push_str(&String::from_utf8_lossy(&buf[..n]));
            if acc.contains("\"kind\":\"switches\"") {
                break;
            }
        }
        let elapsed = started.elapsed();
        assert!(
            acc.contains("event: state") && acc.contains("\"kind\":\"switches\""),
            "expected switches SSE event within 800ms, got: {acc:?}"
        );
        assert!(
            elapsed < Duration::from_millis(800),
            "SSE wake latency should be well under 2s poll period, got {elapsed:?}"
        );

        drop(stream);
        handle.stop_and_join();
    }

    #[test]
    fn sse_coalesces_noop_fs_churn_and_stops_promptly() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        let cfg = dir.path().join("config.toml");
        std::fs::create_dir_all(state.join("step-up")).unwrap();
        std::fs::write(&cfg, "").unwrap();

        let daemon_stop = Arc::new(AtomicBool::new(false));
        let mut handle =
            super::super::spawn_server(state.clone(), cfg, 0, Arc::clone(&daemon_stop)).unwrap();
        let token = std::fs::read_to_string(state.join("daemon/web-token"))
            .unwrap()
            .trim()
            .to_string();

        let mut stream = TcpStream::connect(("127.0.0.1", handle.port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let req = format!(
            "GET /api/v1/events HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {token}\r\n\r\n",
            handle.port
        );
        stream.write_all(req.as_bytes()).unwrap();

        let mut head = String::new();
        let mut buf = [0u8; 2048];
        for _ in 0..10 {
            let n = stream.read(&mut buf).unwrap();
            head.push_str(&String::from_utf8_lossy(&buf[..n]));
            if head.contains("event: pulse") {
                break;
            }
        }
        assert!(head.contains("event: pulse"), "{head}");

        // Generate rapid non-semantic filesystem churn (e.g. lockfile/WAL writes in watched dirs).
        let lock = state.join("step-up/.lock");
        std::fs::write(&lock, b"").unwrap();
        for i in 0..10u8 {
            let _ = std::fs::write(state.join("registry.db-wal"), [i]);
            let _f = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(&lock)
                .unwrap();
        }

        // No spurious `event: state` should be emitted for non-semantic churn.
        stream
            .set_read_timeout(Some(Duration::from_millis(160)))
            .unwrap();
        let mut extra = String::new();
        if let Ok(n) = stream.read(&mut buf) {
            extra.push_str(&String::from_utf8_lossy(&buf[..n]));
        }
        assert!(
            !extra.contains("event: state"),
            "non-semantic churn must not emit state events: {extra:?}"
        );

        // Server shutdown must interrupt the noop coalesce cooldown promptly.
        let stop_started = Instant::now();
        drop(stream);
        handle.stop_and_join();
        assert!(
            stop_started.elapsed() < Duration::from_secs(2),
            "SSE thread did not stop promptly: {:?}",
            stop_started.elapsed()
        );
    }

    #[test]
    fn web_cron_crud_and_team_mute_stop_handlers_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        let cfg = dir.path().join("config.toml");
        std::fs::create_dir_all(&state).unwrap();
        std::fs::write(&cfg, "[moss]\nenabled = true\nmode = \"host\"\n").unwrap();

        let daemon_stop = Arc::new(AtomicBool::new(false));
        let web_stop = Arc::new(AtomicBool::new(false));
        let ctx = WebContext {
            state_dir: state.clone(),
            cfg_path: cfg.clone(),
            port: 39999,
            auth: std::sync::Mutex::new(super::super::auth::AuthState::new("test-token".into())),
            auth_epoch: std::sync::atomic::AtomicU64::new(0),
            web_stop,
            daemon_stop,
            sse_active: Arc::new(AtomicUsize::new(0)),
            sse_workers: Arc::new(std::sync::Mutex::new(Vec::new())),
        };

        // 1. POST /api/v1/cron (Once + Session)
        let create_body = serde_json::to_vec(&json!({
            "name": "Recheck deploy",
            "trigger_kind": "once",
            "after": "15m",
            "target_kind": "session",
            "target_id": "moss",
            "mode": "agent",
            "prompt": "Verify production health",
        }))
        .unwrap();
        let created = handle_cron_create(&ctx, &create_body);
        assert_eq!(created.status, 200);
        let created_json: Value = serde_json::from_slice(&created.body).unwrap();
        assert_eq!(created_json["ok"], true);
        let job_id = created_json["job"]["id"].as_str().unwrap().to_string();
        assert_eq!(created_json["job"]["trigger_kind"], "once");
        assert_eq!(created_json["job"]["target_kind"], "session");
        assert_eq!(created_json["job"]["target_id"], "moss");
        assert_eq!(created_json["job"]["mode"], "agent");

        // 2. PUT /api/v1/cron/:id (convert to Recurring + Slack)
        let update_body = serde_json::to_vec(&json!({
            "name": "Daily standup",
            "trigger_kind": "recurring",
            "schedule": "0 9 * * 1-5",
            "target_kind": "slack",
            "target_id": "C0TEAM001",
            "mode": "agent",
            "prompt": "Post standup summary",
            "enabled": true,
        }))
        .unwrap();
        let updated = handle_cron_update(&ctx, &job_id, &update_body);
        assert_eq!(updated.status, 200);
        let updated_json: Value = serde_json::from_slice(&updated.body).unwrap();
        assert_eq!(updated_json["job"]["trigger_kind"], "recurring");
        assert_eq!(updated_json["job"]["schedule"], "0 9 * * 1-5");
        assert_eq!(updated_json["job"]["target_kind"], "slack");
        assert_eq!(updated_json["job"]["target_id"], "C0TEAM001");

        // 3. GET /api/v1/switches reflects full rich schema.
        let sw = handle_switches_get(&ctx);
        assert_eq!(sw.status, 200);
        let sw_json: Value = serde_json::from_slice(&sw.body).unwrap();
        assert_eq!(sw_json["cron_jobs"][0]["trigger_kind"], "recurring");
        assert_eq!(sw_json["cron_jobs"][0]["mode"], "agent");

        // 4. DELETE /api/v1/cron/:id
        let del = handle_cron_delete(&ctx, &job_id);
        assert_eq!(del.status, 200);
        let del_json: Value = serde_json::from_slice(&del.body).unwrap();
        assert_eq!(del_json["deleted"], true);
        assert!(CronStore::load(&ctx.moss_home()).unwrap().is_empty());

        // 5. POST /api/v1/team/member/:slot_id/mute-stop
        let mut reg = Registry::open(&state.join("registry.db")).unwrap();
        reg.apply(
            &moss_core::event::Event::Start {
                source: moss_core::event::StartSource::Startup,
                session_id: "sess-mute-1".into(),
                cwd: "/tmp/work".into(),
                title: Some("worker-mute".into()),
                transcript_path: None,
            },
            &moss_core::event::Context {
                pid: None,
                pid_start: None,
                tmux: None,
                launch_args: None,
                provider: None,
                now_ms: now_ms(),
            },
        )
        .unwrap();
        let slot_id = reg.slots().unwrap()[0].slot_id.clone();
        let mute_resp = handle_team_member_mute_stop(&ctx, &slot_id, br#"{"muted":true}"#);
        assert_eq!(mute_resp.status, 200);
        let mute_json: Value = serde_json::from_slice(&mute_resp.body).unwrap();
        assert_eq!(mute_json["ok"], true);
        assert_eq!(mute_json["stop_notify_muted"], true);
        assert!(reg.slots().unwrap()[0].stop_notify_muted);
    }

    #[test]
    fn sse_wakes_promptly_on_mesh_status_and_capability_change() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        let cfg = dir.path().join("config.toml");
        std::fs::create_dir_all(state.join("mesh")).unwrap();
        std::fs::write(
            &cfg,
            "[moss]\nenabled = true\nmode = \"steward\"\n[web]\nenabled = true\n",
        )
        .unwrap();

        let daemon_stop = Arc::new(AtomicBool::new(false));
        let mut handle =
            super::super::spawn_server(state.clone(), cfg.clone(), 0, Arc::clone(&daemon_stop))
                .unwrap();
        let token = std::fs::read_to_string(state.join("daemon/web-token"))
            .unwrap()
            .trim()
            .to_string();

        let mut stream = TcpStream::connect(("127.0.0.1", handle.port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let req = format!(
            "GET /api/v1/events HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {token}\r\n\r\n",
            handle.port
        );
        stream.write_all(req.as_bytes()).unwrap();

        let mut head = String::new();
        let mut buf = [0u8; 2048];
        for _ in 0..10 {
            let n = stream.read(&mut buf).unwrap();
            head.push_str(&String::from_utf8_lossy(&buf[..n]));
            if head.contains("event: pulse") {
                break;
            }
        }
        assert!(head.contains("event: pulse"), "{head}");

        // 1. Mutating mesh/runtime-status.json emits `kind: "mesh"`.
        std::thread::sleep(Duration::from_millis(60));
        moss_core::mesh_p2p::write_runtime_status(
            &state,
            &moss_core::mesh_p2p::MeshRuntimeStatus {
                schema: moss_core::mesh_p2p::RUNTIME_STATUS_SCHEMA,
                device_id: "node-a".into(),
                role: MeshRole::Sed,
                listen_addr: None,
                allow_cross_zone_relay: false,
                local_node_state: moss_core::mesh_p2p::NodeReadiness::Ready,
                uds_active: true,
                updated_at_ms: now_ms(),
                peers: Vec::new(),
                routes: Vec::new(),
            },
        )
        .unwrap();

        stream
            .set_read_timeout(Some(Duration::from_millis(900)))
            .unwrap();
        let mut acc = String::new();
        for _ in 0..10 {
            let n = stream.read(&mut buf).unwrap_or(0);
            if n == 0 {
                break;
            }
            acc.push_str(&String::from_utf8_lossy(&buf[..n]));
            if acc.contains("\"kind\":\"mesh\"") {
                break;
            }
        }
        assert!(
            acc.contains("event: state") && acc.contains("\"kind\":\"mesh\""),
            "expected mesh SSE event on runtime-status update, got: {acc:?}"
        );

        // 2. Updating config.toml capabilities emits `kind: "overview"`.
        std::thread::sleep(Duration::from_millis(60));
        std::fs::write(
            &cfg,
            "[moss]\nenabled = true\nmode = \"host\"\n[web]\nenabled = true\n",
        )
        .unwrap();

        let mut acc2 = String::new();
        for _ in 0..10 {
            let n = stream.read(&mut buf).unwrap_or(0);
            if n == 0 {
                break;
            }
            acc2.push_str(&String::from_utf8_lossy(&buf[..n]));
            if acc2.contains("\"kind\":\"overview\"") {
                break;
            }
        }
        assert!(
            acc2.contains("event: state") && acc2.contains("\"kind\":\"overview\""),
            "expected overview SSE event on capability config change, got: {acc2:?}"
        );

        drop(stream);
        handle.stop_and_join();
    }
}
