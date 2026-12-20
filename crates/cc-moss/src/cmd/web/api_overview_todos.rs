//! Page 01 (Overview & Identity) and Page 02 (Todos, Deliverables, Inbox, Media) API handlers.

use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::{Read, Seek, SeekFrom};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

use moss_core::ask::Store as AskStore;
use moss_core::brain::{Brain, BrainStatus, MEMORY_MD_MAX_CHARS, USER_MD_MAX_CHARS};
use moss_core::config::Config;
use moss_core::moss::act::{append_audit, audit_path, read_audit_entries};
use moss_core::moss::{chat, inbox};
use moss_core::proactive::{read_patrol_status, read_workers_status};
use moss_core::registry::Registry;
use moss_core::skills_user;
use moss_core::slack::api::BOT_AVATAR_MAX_BYTES;
use moss_core::slack::files::{
    media_inbox_dir, outbox_files_dir, outbox_manifest_path, read_outbox_results,
    verify_outbox_file_path, OutboxItem, OutboxResult, INBOUND_CACHE_MAX_BYTES,
    OUTBOX_MAX_UPLOAD_BYTES,
};
use moss_core::slack::step_up::StepUpStore;
use moss_core::slot::{now_ms, rfc3339, Status as SlotStatus};
use moss_core::store_dir;
use moss_core::todos::{NewTodo, TodoColumn, TodoPatch, TodoPriority, TodoStep, TodoStore};
use serde::Deserialize;
use serde_json::{json, Value};

use super::auth::scrub_secrets;
use super::{
    percent_encode_query, read_regular_text_no_follow, url_query_param, WebContext, WebResponse,
};

// ---------------------------------------------------------------- Identity & Avatar

/// Resolve the live bot display name from Slack status -> IDENTITY.md -> "Moss".
pub(crate) fn resolve_bot_display_name(
    state_dir: &Path,
    moss_home: &Path,
    slack_status: Option<&moss_core::slack::SlackStatus>,
) -> String {
    let owned_status;
    let status = match slack_status {
        Some(s) => Some(s),
        None => {
            owned_status = moss_core::slack::read_status(state_dir);
            owned_status.as_ref()
        }
    };
    status
        .and_then(|s| s.bot_display_name.clone().or_else(|| s.bot_name.clone()))
        .or_else(|| parse_identity_name(moss_home))
        .unwrap_or_else(|| "Moss".to_string())
}

/// `GET /api/v1/identity`
pub fn handle_identity(ctx: &WebContext) -> WebResponse {
    let slack_status = moss_core::slack::read_status(&ctx.state_dir);
    let has_avatar = resolve_avatar_path(&ctx.state_dir, slack_status.as_ref()).is_some();

    let name = resolve_bot_display_name(&ctx.state_dir, &ctx.moss_home(), slack_status.as_ref());

    let synced_from_slack = slack_status
        .as_ref()
        .is_some_and(|s| s.connected || s.bot_user_id.is_some());
    let online = slack_status.as_ref().is_some_and(|s| s.connected)
        || moss_core::daemon::status::read(&moss_core::daemon::Paths::new(&ctx.state_dir).status)
            .is_some();
    let slack_team = slack_status
        .as_ref()
        .and_then(|s| s.workspace_name.clone())
        .unwrap_or_default();
    let bot_user_id = slack_status
        .as_ref()
        .and_then(|s| s.bot_user_id.clone())
        .unwrap_or_default();

    ctx.json_ok(json!({
        "name": name,
        "avatar_url": "/api/v1/identity/avatar",
        "has_avatar": has_avatar,
        "synced_from_slack": synced_from_slack,
        "online": online,
        "slack_team": slack_team,
        "bot_user_id": bot_user_id,
        "capabilities": super::capabilities_json(ctx),
    }))
}

/// `GET /api/v1/identity/avatar`
pub fn handle_identity_avatar(ctx: &WebContext) -> WebResponse {
    let slack_status = moss_core::slack::read_status(&ctx.state_dir);
    let Some(path) = resolve_avatar_path(&ctx.state_dir, slack_status.as_ref()) else {
        return ctx.json_error(404, "not_found", "Bot avatar is not cached locally");
    };
    let Ok(file) = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&path)
    else {
        return ctx.json_error(404, "not_found", "Bot avatar unavailable");
    };
    let mut bytes = Vec::new();
    if file
        .take((BOT_AVATAR_MAX_BYTES as u64).saturating_add(1))
        .read_to_end(&mut bytes)
        .is_err()
        || bytes.is_empty()
        || bytes.len() > BOT_AVATAR_MAX_BYTES
    {
        return ctx.json_error(404, "not_found", "Bot avatar unreadable");
    }
    let ct = match path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        _ => "application/octet-stream",
    };
    let mut resp = WebResponse::bytes(200, ct, bytes);
    resp.add_header("Cache-Control", "private, max-age=300");
    resp
}

pub(crate) fn resolve_avatar_path(
    state_dir: &Path,
    status: Option<&moss_core::slack::SlackStatus>,
) -> Option<PathBuf> {
    if let Some(file) = status.and_then(|s| s.bot_avatar_file.as_deref()) {
        if let Some(p) = moss_core::slack::bot_avatar_path(state_dir, file) {
            if std::fs::symlink_metadata(&p).is_ok_and(|m| m.file_type().is_file()) {
                return Some(p);
            }
        }
    }
    moss_core::slack::find_cached_bot_avatar(state_dir).map(|(_, p)| p)
}

fn parse_identity_name(home: &Path) -> Option<String> {
    let raw = read_regular_text_no_follow(&home.join("IDENTITY.md"), 64 * 1024)?;
    for line in raw.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("# ") {
            let candidate = rest.split(['·', '—', '-', '|']).next().unwrap_or("").trim();
            if !candidate.is_empty()
                && !candidate.eq_ignore_ascii_case("identity")
                && candidate.chars().count() <= 40
            {
                return Some(candidate.to_string());
            }
        }
        if let Some((k, v)) = trimmed.trim_start_matches(['-', '*', ' ']).split_once(':') {
            if k.trim().eq_ignore_ascii_case("name") || k.trim() == "名字" {
                let candidate = v.trim();
                if !candidate.is_empty() && candidate.chars().count() <= 40 {
                    return Some(candidate.to_string());
                }
            }
        }
    }
    None
}

/// Compute real FTS5 index coverage percentage (`0.0..=100.0`) from `BrainStatus`
/// (`indexed_docs` vs total scannable Markdown docs across all brain pillars).
/// Returns `0.0` when empty or unindexed.
pub(crate) fn compute_index_coverage_pct(home: &Path, bs: Option<&BrainStatus>) -> f64 {
    let Some(s) = bs else {
        return 0.0;
    };
    let has_memory_md = usize::from(
        std::fs::symlink_metadata(home.join("MEMORY.md")).is_ok_and(|m| m.file_type().is_file()),
    );
    let scannable = s.persona_count
        + has_memory_md
        + s.role_count
        + s.decision_count
        + s.journal_count
        + s.thread_count
        + s.memory_count
        + s.kb_count
        + s.contact_count
        + s.channel_count;
    if scannable == 0 || s.indexed_docs == 0 {
        return 0.0;
    }
    let ratio = (s.indexed_docs.min(scannable) as f64) / (scannable as f64);
    ((ratio * 1000.0).round() / 10.0).clamp(0.0, 100.0)
}

/// Safely enqueue a `"web-console"` prompt into `moss-kube`'s inbox, append a matching
/// `chat` transcript entry, and record a sanitized `audit.jsonl` line.
///
/// SECURITY INVARIANT: ALWAYS sets `from = "web-console"`, NEVER `chat::FROM_YOU`,
/// and NEVER writes `user-say.txt`, so Web Console dispatches can never forge
/// `--because` destructive consent or bypass Slack Owner Step-Up approval.
pub(crate) fn enqueue_web_console_dispatch(
    ctx: &WebContext,
    dispatch_text: String,
    audit_action: &str,
    audit_args: &[String],
    summary_msg: &str,
) -> std::result::Result<(String, String), WebResponse> {
    let home = ctx.moss_home();
    if let Err(e) = store_dir::ensure_private_dir(&home) {
        return Err(ctx.json_error(
            500,
            "home_unavailable",
            &format!("无法访问 Moss 工作区：{e:#}"),
        ));
    }

    let now = now_ms();
    let message = inbox::Message {
        schema: 1,
        id: inbox::new_id(now),
        at: rfc3339(now),
        from: "web-console".to_string(),
        text: dispatch_text.clone(),
        ..inbox::Message::default()
    };

    if let Err(e) = chat::append(
        &home,
        &chat::Line::message(&message.id, &message.at, "web-console", &dispatch_text),
    ) {
        return Err(ctx.json_error(500, "chat_write_failed", &format!("记录派单失败：{e:#}")));
    }
    if let Err(e) = inbox::put(&home, &message) {
        let err_str = format!("{e}");
        let _ = chat::append(
            &home,
            &chat::Line::state(&message.id, &message.at, "failed", Some(&err_str)),
        );
        return Err(ctx.json_error(
            500,
            "inbox_write_failed",
            &format!("投递给 Moss 失败：{e:#}"),
        ));
    }

    let bot_name = resolve_bot_display_name(&ctx.state_dir, &home, None);
    let audit_line = json!({
        "schema": 1,
        "at": message.at,
        "by": "web-console",
        "action": audit_action,
        "args": audit_args,
        "outcome": "done",
        "message": summary_msg,
    });
    let _ = append_audit(&audit_path(&ctx.state_dir), &audit_line.to_string());

    Ok((message.id, bot_name))
}

// ---------------------------------------------------------------- 01 Overview

#[derive(Debug, Deserialize)]
struct PersistedNetworkStatus {
    #[serde(default = "default_network_schema")]
    schema: u32,
    #[serde(default)]
    phase: String,
    #[serde(default)]
    since_ms: i64,
    #[serde(default)]
    updated_at_ms: i64,
    #[serde(default)]
    reason: Option<String>,
    #[serde(default)]
    offline_count: u64,
    #[serde(default)]
    last_recovery_at_ms: Option<i64>,
}

fn default_network_schema() -> u32 {
    1
}

/// Read `<state>/daemon/network-status.json` directly and normalize to the additive
/// `/api/v1/overview` `network` payload. Falls back to `online` defaults when absent
/// or unreadable so older daemons remain 100% compatible.
fn read_network_status_json(state_dir: &Path, tok: &str) -> Value {
    let path = state_dir.join("daemon").join("network-status.json");
    let Some(raw) = read_regular_text_no_follow(&path, 16 * 1024) else {
        return json!({
            "schema": 1,
            "phase": "online",
            "since_ms": 0,
            "updated_at_ms": 0,
            "reason": Value::Null,
            "offline_count": 0,
            "last_recovery_at_ms": Value::Null,
        });
    };
    let Ok(parsed) = serde_json::from_str::<PersistedNetworkStatus>(&raw) else {
        return json!({
            "schema": 1,
            "phase": "online",
            "since_ms": 0,
            "updated_at_ms": 0,
            "reason": Value::Null,
            "offline_count": 0,
            "last_recovery_at_ms": Value::Null,
        });
    };
    let phase = match parsed.phase.as_str() {
        "offline_hibernating" => "offline_hibernating",
        "recovering" => "recovering",
        _ => "online",
    };
    let sanitized_reason = parsed
        .reason
        .map(|r| scrub_secrets(&r, tok))
        .filter(|r| !r.trim().is_empty());

    json!({
        "schema": parsed.schema,
        "phase": phase,
        "since_ms": parsed.since_ms,
        "updated_at_ms": parsed.updated_at_ms,
        "reason": sanitized_reason,
        "offline_count": parsed.offline_count,
        "last_recovery_at_ms": parsed.last_recovery_at_ms,
    })
}

/// `GET /api/v1/overview`
pub fn handle_overview(ctx: &WebContext) -> WebResponse {
    let now = now_ms();
    let home = ctx.moss_home();
    let cfg = Config::load_from(&ctx.cfg_path).unwrap_or_default();
    let tok = ctx.current_token_snapshot();

    // 1. Todos
    let todo_store = TodoStore::new(home.clone());
    let todos = todo_store.list(None).unwrap_or_default();
    let todo_counts = todo_store.counts().unwrap_or_default();

    // 2. Step-Up + Ask + Skill proposals (strictly read-only counts)
    let pending_step_ups = StepUpStore::list_pending(&ctx.state_dir, now).unwrap_or_default();
    let earliest_step_up_sec: Option<i64> = pending_step_ups
        .iter()
        .map(|r| (r.expires_at_ms - now).max(0) / 1000)
        .min();
    let open_asks = AskStore::new(&ctx.state_dir).open(now);
    let pending_proposals = skills_user::list_pending_proposals(&home).unwrap_or_default();
    let slack_pending_total = pending_step_ups.len() + open_asks.len() + pending_proposals.len();

    // 3. Slack / Patrol / Workers snapshots
    let slack_status = moss_core::slack::read_status(&ctx.state_dir);
    let bot_name = resolve_bot_display_name(&ctx.state_dir, &home, slack_status.as_ref());
    let patrol_status = read_patrol_status(&ctx.state_dir);
    let workers_status = read_workers_status(&ctx.state_dir).unwrap_or_default();
    let network_status = read_network_status_json(&ctx.state_dir, &tok);

    // 4. Registry live sessions — MUST use `crate::reconcile::slot_effective_status`
    //    so liveness matches `cc-moss ls` and the macOS client 100%, and Overview ONLY
    //    surfaces sessions that are currently busy or awaiting confirmation (plus warm pools).
    let slots = Registry::open_read_only(&ctx.state_dir.join("registry.db"))
        .and_then(|r| r.slots())
        .unwrap_or_default();
    let live_slots: Vec<_> = slots
        .iter()
        .filter(|s| {
            s.archived_at_ms.is_none()
                && crate::reconcile::slot_effective_status(s) == SlotStatus::Running
                && s.role.as_deref() != Some(moss_core::moss::ROLE)
        })
        .collect();
    let mut busy_slots: Vec<_> = live_slots
        .iter()
        .copied()
        .filter(|s| s.busy || s.attention.is_some())
        .collect();
    busy_slots.sort_by(|a, b| {
        b.attention
            .is_some()
            .cmp(&a.attention.is_some())
            .then_with(|| b.last_active_at_ms.cmp(&a.last_active_at_ms))
    });
    let agy_count = live_slots.iter().filter(|s| s.agent == "agy").count();
    let claude_count = live_slots.iter().filter(|s| s.agent != "agy").count();
    let warm_pool_count = workers_status.workers.len();
    let active_clones_total = busy_slots.len() + warm_pool_count;

    // 5. Brain budgets & memory health
    let brain_status = Brain::open(&home).and_then(|b| b.status()).ok();
    let memory_chars = read_regular_text_no_follow(&home.join("MEMORY.md"), 256 * 1024)
        .map(|s| s.chars().count())
        .unwrap_or(0);
    let user_chars = read_regular_text_no_follow(&home.join("USER.md"), 256 * 1024)
        .map(|s| s.chars().count())
        .unwrap_or(0);
    let memory_pct = ((memory_chars as f64 / MEMORY_MD_MAX_CHARS as f64) * 100.0)
        .round()
        .clamp(0.0, 100.0) as u32;
    let user_pct = ((user_chars as f64 / USER_MD_MAX_CHARS as f64) * 100.0)
        .round()
        .clamp(0.0, 100.0) as u32;
    let indexed_docs = brain_status.as_ref().map(|b| b.indexed_docs).unwrap_or(0);
    let cache_hit_pct = compute_index_coverage_pct(&home, brain_status.as_ref());

    // 6. Audit & Deliverables
    let audit_entries = read_audit_entries(&ctx.state_dir, 200);
    let deliverables = collect_deliverables(&home, &tok);
    let today_prefix = rfc3339(now).get(..10).unwrap_or("").to_string();
    let deliverables_today = deliverables
        .iter()
        .filter(|d| d.created_at.starts_with(&today_prefix))
        .count();

    // 7. Signals (5 stations — Slack & Plane B cleanly report `off` when Slack is not enabled)
    let slack_enabled = cfg.slack.enabled;
    let slack_connected = slack_enabled && slack_status.as_ref().is_some_and(|s| s.connected);
    let slack_keychain_locked =
        slack_enabled && slack_status.as_ref().is_some_and(|s| s.keychain_locked);
    let slack_health = if !slack_enabled {
        "off"
    } else if slack_connected {
        "ok"
    } else if slack_keychain_locked
        || slack_status
            .as_ref()
            .and_then(|s| s.last_error.as_ref())
            .is_some()
    {
        "err"
    } else {
        "warn"
    };
    let slack_summary = if !slack_enabled {
        "未接入 Slack · 可在桌面端 设置 › Slack 开启".to_string()
    } else if slack_connected {
        let scopes = if slack_status.as_ref().is_some_and(|s| s.file_scopes_ready) {
            "文件权限就绪"
        } else {
            "基础消息通道就绪"
        };
        format!(
            "{} · {scopes}",
            slack_status
                .as_ref()
                .and_then(|s| s.workspace_name.as_deref())
                .unwrap_or("Slack")
        )
    } else if slack_keychain_locked {
        "钥匙串已锁定，请解锁后重试".to_string()
    } else {
        "未连接 Slack Socket Mode".to_string()
    };

    let host_mode = cfg.is_moss_kube_enabled();
    let backend_label = match cfg.moss.backend.as_str() {
        "claude" => "Claude",
        "agy" => "Antigravity",
        other => other,
    };
    let (plane_a_health, plane_a_time, plane_a_summary) = if !cfg.moss.enabled {
        (
            "off",
            "未启用",
            "Moss 已关闭 · 可在桌面端 设置 › Moss 开启".to_string(),
        )
    } else if !host_mode {
        ("ok", "管家模式", format!("{backend_label} · 管家模式运行"))
    } else if !pending_step_ups.is_empty() {
        (
            "warn",
            "本机运行",
            format!(
                "{backend_label} · {} 项待 Slack 批复",
                pending_step_ups.len()
            ),
        )
    } else if !pending_proposals.is_empty() {
        (
            "warn",
            "本机运行",
            format!(
                "{backend_label} · {} 项技能提案待批",
                pending_proposals.len()
            ),
        )
    } else {
        ("ok", "本机运行", format!("{backend_label} · 运行平稳"))
    };

    let plane_b_health = if slack_enabled { "ok" } else { "off" };
    let plane_b_summary = if !slack_enabled {
        "需先接入 Slack 后启用群聊隔离".to_string()
    } else if warm_pool_count > 0 {
        let max_min = workers_status
            .workers
            .iter()
            .map(|w| w.remaining_secs.div_ceil(60))
            .max()
            .unwrap_or(0);
        format!("{warm_pool_count} 个温池 · 剩 {max_min}m")
    } else {
        "按需隔离启动 · 0 个活跃温池".to_string()
    };

    let plane_c_summary = if !busy_slots.is_empty() {
        let names: Vec<String> = busy_slots
            .iter()
            .take(2)
            .map(|s| {
                s.name
                    .clone()
                    .unwrap_or_else(|| s.slot_id.chars().take(8).collect())
            })
            .collect();
        format!(
            "{} 个在忙 / {} 个在线 · {}",
            busy_slots.len(),
            live_slots.len(),
            names.join(" / ")
        )
    } else if !live_slots.is_empty() {
        format!("{} 个在线（均空闲待命）", live_slots.len())
    } else {
        "暂无运行中会话".to_string()
    };

    let (patrol_health, patrol_time, patrol_summary) = if !host_mode {
        (
            "off",
            "未启用".to_string(),
            "仅主人模式启用后台巡检".to_string(),
        )
    } else {
        let health = patrol_status
            .as_ref()
            .map(|p| {
                if p.last_quota_state.eq_ignore_ascii_case("ok") {
                    "ok"
                } else {
                    "warn"
                }
            })
            .unwrap_or("ok");
        let time = patrol_status
            .as_ref()
            .and_then(|p| p.last_patrol_at.as_deref())
            .map(short_hhmmss)
            .unwrap_or_else(|| "待命".to_string());
        let summary = match (&patrol_status, cfg.slack.quiet_hours.as_deref()) {
            (Some(p), Some(qh)) if p.quiet_hours_active => format!("静默窗口生效 ({qh})"),
            (_, Some(qh)) => format!("夜间 {qh} 静默"),
            (Some(p), None) => format!(
                "追踪 {} 会话 · 归档 {}",
                p.tracked_sessions, p.archived_count
            ),
            (None, None) => "定时巡检待命".to_string(),
        };
        (health, time, summary)
    };

    let mut signals = vec![
        json!({
            "id": "slack",
            "name": "Slack 通道",
            "health": slack_health,
            "time": if !slack_enabled { "未接入" } else if slack_connected { "在线" } else { "未连接" },
            "summary": slack_summary,
            "badge": if !slack_enabled { json!("未接入") } else if slack_connected { Value::Null } else { json!("离线") },
            "target_hub": "tasks",
        }),
        json!({
            "id": "plane-a",
            "name": format!("{bot_name} 主对话"),
            "health": plane_a_health,
            "time": plane_a_time,
            "summary": plane_a_summary,
            "badge": if plane_a_health == "warn" { json!("待批") } else { Value::Null },
            "target_hub": "audit",
        }),
        json!({
            "id": "plane-b",
            "name": "群聊隔离池",
            "health": plane_b_health,
            "time": if !slack_enabled { "未启用" } else if warm_pool_count > 0 { "活跃" } else { "待命" },
            "summary": plane_b_summary,
            "badge": Value::Null,
            "target_hub": "tasks",
        }),
        json!({
            "id": "plane-c",
            "name": "工作会话",
            "health": "ok",
            "time": if !busy_slots.is_empty() {
                "忙碌中"
            } else if !live_slots.is_empty() {
                "空闲"
            } else {
                "待命"
            },
            "summary": plane_c_summary,
            "badge": Value::Null,
            "target_hub": "tasks",
        }),
        json!({
            "id": "patrol",
            "name": "定时巡检",
            "health": patrol_health,
            "time": patrol_time,
            "summary": patrol_summary,
            "badge": Value::Null,
            "target_hub": "audit",
        }),
    ];
    if let Some(mesh_signal) = super::api_mesh::build_overview_mesh_signal(ctx, &cfg) {
        signals.push(mesh_signal);
    }

    let ok_signals = signals
        .iter()
        .filter(|s| s["health"].as_str() == Some("ok"))
        .count();
    let active_signals = signals
        .iter()
        .filter(|s| s["health"].as_str() != Some("off"))
        .count()
        .max(1);

    // 8. Verdict
    let (verdict_level, verdict_headline) = if slack_keychain_locked {
        (
            "critical",
            "钥匙串已锁定 · 请解锁以恢复 Slack 通道".to_string(),
        )
    } else if (host_mode || slack_enabled) && slack_pending_total > 0 {
        (
            "warn",
            format!("{bot_name} 运转平稳 · {slack_pending_total} 项待 Slack 批复"),
        )
    } else {
        ("ok", format!("{bot_name} 运转平稳 · 本地服务正常"))
    };
    let verdict_detail = format!(
        "线路 {ok_signals}/{active_signals} 正常 · {} 项任务推进中 · 今日交付 {deliverables_today} 份成品",
        todo_counts.doing
    );

    // 9. Clones list — ONLY currently busy/waiting Plane C sessions + active Plane B warm pools
    let mut clones = Vec::new();
    for slot in busy_slots.iter().take(8) {
        let name = slot
            .name
            .clone()
            .unwrap_or_else(|| slot.slot_id.chars().take(10).collect());
        let (status, status_label) = if slot.attention.is_some() {
            ("waiting", "等待确认")
        } else {
            ("running", "推进中")
        };
        let subtitle = slot
            .notes
            .goal
            .as_deref()
            .or(slot.last_prompt.as_deref())
            .unwrap_or("正在执行任务");
        clones.push(json!({
            "slot": name,
            "agent": slot.agent,
            "subtitle": scrub_secrets(subtitle, &tok),
            "status": status,
            "status_label": status_label,
        }));
    }
    for w in workers_status.workers.iter().take(4) {
        let ch_name = w
            .channel_name
            .as_deref()
            .map(|n| format!("#{} 温池", n.trim_start_matches('#')))
            .unwrap_or_else(|| format!("{} 温池", w.channel_id));
        let rem_min = w.remaining_secs.div_ceil(60);
        clones.push(json!({
            "slot": ch_name,
            "agent": "channel",
            "subtitle": "群聊隔离 · 仅可见频道上下文",
            "status": "warm_pool",
            "status_label": format!("剩 {rem_min}m"),
        }));
    }

    // 10. Recent audit (pending Step-Up + proposals first, then latest audit.jsonl rows)
    let mut recent_audit = Vec::new();
    for req in pending_step_ups.iter().take(3) {
        recent_audit.push(json!({
            "id": super::api_audit_skills::step_up_audit_row_id(&req.id),
            "title": scrub_secrets(&req.action_summary, &tok),
            "at": short_hhmmss(&rfc3339(req.created_at_ms)),
            "plane": "Plane A",
            "result": "slack_pending",
            "result_label": "Slack 待批",
        }));
    }
    for prop in pending_proposals.iter().take(2) {
        if recent_audit.len() >= 5 {
            break;
        }
        recent_audit.push(json!({
            "id": super::api_audit_skills::proposal_audit_row_id(&prop.id),
            "title": format!("技能提案待审：{}", prop.skill_name),
            "at": short_hhmmss(&prop.created_at),
            "plane": "Plane A",
            "result": "slack_pending",
            "result_label": "Slack 待批",
        }));
    }
    for (idx, entry) in audit_entries.iter().enumerate() {
        if recent_audit.len() >= 5 {
            break;
        }
        let result = match entry.outcome.as_str() {
            "refused" | "denied" | "blocked" => "denied",
            "pending" | "slack_pending" => "slack_pending",
            _ => "allowed",
        };
        let result_label = match result {
            "denied" => "已拦截",
            "slack_pending" => "Slack 待批",
            _ => "已放行",
        };
        let title = if !entry.message.is_empty() {
            entry.message.clone()
        } else {
            entry
                .action
                .clone()
                .unwrap_or_else(|| "控制面操作".to_string())
        };
        recent_audit.push(json!({
            "id": super::api_audit_skills::audit_entry_row_id(entry.id.as_deref(), idx),
            "title": scrub_secrets(&title, &tok),
            "at": short_hhmmss(&entry.at),
            "plane": if entry.by.contains("worker") { "Plane B" } else { "Plane A" },
            "result": result,
            "result_label": result_label,
        }));
    }

    // 11. Recent deliverables
    let recent_deliverables: Vec<Value> = deliverables
        .iter()
        .take(5)
        .map(|d| {
            json!({
                "id": d.id,
                "name": d.filename,
                "kind": d.kind,
                "at": short_hhmm(&d.created_at),
                "summary": d.summary,
            })
        })
        .collect();

    // 12. 7-day trend, 24h rhythm, and real 7-day KPI spark arrays
    let trend_7d = build_trend_7d(now, &todos, &audit_entries);
    let rhythm_24h: Vec<u32> = patrol_status
        .as_ref()
        .map(|p| p.hourly_activity.to_vec())
        .unwrap_or_else(|| vec![0; 24]);
    let (clones_spark, todos_spark, pending_spark, memory_spark) = build_overview_sparks(
        now,
        &todos,
        &audit_entries,
        &rhythm_24h,
        slack_pending_total,
        &home,
        indexed_docs,
        cache_hit_pct,
    );

    let step_up_badge = match earliest_step_up_sec {
        Some(sec) => format!("{sec}s"),
        None if slack_pending_total > 0 => format!("{slack_pending_total} 项"),
        None => "清空".to_string(),
    };
    let pending_right = format!(
        "{} Step-Up · {} Ask",
        pending_step_ups.len(),
        open_asks.len() + pending_proposals.len()
    );

    ctx.json_ok(json!({
        "updated_at": rfc3339(now),
        "capabilities": super::capabilities_json_with_cfg(ctx, &cfg),
        "slack_enabled": slack_enabled,
        "slack_connected": slack_connected,
        "network": network_status,
        "quota_hibernation": crate::cmd::agy::hibernation_api_value(&ctx.state_dir),
        "verdict": {
            "level": verdict_level,
            "headline": verdict_headline,
            "detail": verdict_detail,
        },
        "kpis": {
            "active_clones": {
                "value": active_clones_total,
                "badge": if active_clones_total > 0 {
                    "忙碌中"
                } else if !live_slots.is_empty() {
                    "均空闲"
                } else {
                    "待命"
                },
                "meta_left": format!("在线 {}（{} Agy · {} Claude）", live_slots.len(), agy_count, claude_count),
                "meta_right": format!("在忙 {} · 温池 {}", busy_slots.len(), warm_pool_count),
                "spark": clones_spark,
            },
            "todos_doing": {
                "value": todo_counts.doing,
                "badge": "看板",
                "meta_left": format!("待过目 {} · 已交差 {}", todo_counts.review, todo_counts.done),
                "meta_right": format!("共 {} 项", todo_counts.total),
                "spark": todos_spark,
            },
            "slack_pending": {
                "value": slack_pending_total,
                "badge": if !slack_enabled && slack_pending_total == 0 {
                    "未接入".to_string()
                } else {
                    step_up_badge
                },
                "earliest_step_up_sec": earliest_step_up_sec,
                "meta_left": if slack_enabled { "仅在 Slack 审批" } else { "未接入 Slack" },
                "meta_right": if slack_enabled { pending_right } else { "桌面端 › 设置".to_string() },
                "spark": pending_spark,
            },
            "memory_health": {
                "cache_hit_pct": cache_hit_pct,
                "badge": if patrol_health == "warn" {
                    "配额告警"
                } else if patrol_health == "off" {
                    "未启用"
                } else {
                    "巡检正常"
                },
                "memory_pct": memory_pct,
                "user_pct": user_pct,
                "spark": memory_spark,
            },
        },
        "todo_counts": {
            "backlog": todo_counts.backlog,
            "doing": todo_counts.doing,
            "review": todo_counts.review,
            "done": todo_counts.done,
            "total": todo_counts.total,
        },
        "signals": signals,
        "hubs": {
            "tasks_total": todo_counts.total,
            "deliverables_today": deliverables_today,
            "audit_total": audit_entries.len() + pending_step_ups.len() + pending_proposals.len(),
            "slack_pending_total": slack_pending_total,
        },
        "trend_7d": trend_7d,
        "rhythm_24h": rhythm_24h,
        "clones": clones,
        "recent_audit": recent_audit,
        "recent_deliverables": recent_deliverables,
    }))
}

/// Build 4 real 7-day sparkline arrays derived directly from `audit.jsonl`, `todos`,
/// `rhythm_24h`, and actual brain document timestamps (zero synthetic magic numbers).
#[allow(clippy::too_many_arguments)]
fn build_overview_sparks(
    now: i64,
    todos: &[moss_core::todos::TodoItem],
    audits: &[moss_core::moss::act::AuditEntry],
    rhythm_24h: &[u32],
    slack_pending_total: usize,
    home: &Path,
    indexed_docs: usize,
    cache_hit_pct: f64,
) -> (Vec<usize>, Vec<usize>, Vec<usize>, Vec<f64>) {
    let day_ms: i64 = 86_400_000;
    let is_blocked_or_pending = |outcome: &str| {
        matches!(
            outcome.to_ascii_lowercase().as_str(),
            "refused" | "denied" | "blocked" | "failed" | "pending" | "slack_pending"
        )
    };

    let mut clones_spark = Vec::with_capacity(7);
    let mut todos_spark = Vec::with_capacity(7);
    let mut pending_spark = Vec::with_capacity(7);

    for offset in (0..7).rev() {
        let ts = now - offset * day_ms;
        let iso = rfc3339(ts);
        let date_key = iso.get(..10).unwrap_or("");

        let day_audits = audits.iter().filter(|a| a.at.starts_with(date_key)).count();
        let day_todos = todos
            .iter()
            .filter(|t| {
                t.created_at.starts_with(date_key)
                    || t.updated_at.starts_with(date_key)
                    || t.completed_at
                        .as_deref()
                        .is_some_and(|c| c.starts_with(date_key))
            })
            .count();
        let mut day_pending = audits
            .iter()
            .filter(|a| a.at.starts_with(date_key) && is_blocked_or_pending(&a.outcome))
            .count();
        if offset == 0 && slack_pending_total > day_pending {
            day_pending = slack_pending_total;
        }

        clones_spark.push(day_audits);
        todos_spark.push(day_todos);
        pending_spark.push(day_pending);
    }

    // If 7-day audit history is empty but 24h patrol rhythm recorded live activity,
    // fold the 24 hourly bins into 7 chronological windows so the chart reflects real rhythm.
    if clones_spark.iter().all(|&v| v == 0) && rhythm_24h.iter().any(|&v| v > 0) {
        let ranges = [
            (0, 3),
            (3, 6),
            (6, 10),
            (10, 13),
            (13, 17),
            (17, 20),
            (20, 24),
        ];
        clones_spark = ranges
            .iter()
            .map(|&(start, end)| {
                rhythm_24h
                    .get(start..end.min(rhythm_24h.len()))
                    .map(|slice| slice.iter().map(|&v| v as usize).sum())
                    .unwrap_or(0)
            })
            .collect();
    }

    let memory_spark = build_memory_coverage_spark_7d(now, home, indexed_docs, cache_hit_pct);
    (clones_spark, todos_spark, pending_spark, memory_spark)
}

fn build_memory_coverage_spark_7d(
    now: i64,
    home: &Path,
    indexed_docs: usize,
    cache_hit_pct: f64,
) -> Vec<f64> {
    if indexed_docs == 0 || cache_hit_pct <= 0.0 {
        return vec![0.0; 7];
    }
    let mut doc_mtimes_ms: Vec<i64> = Vec::new();
    for top in ["IDENTITY.md", "SOUL.md", "USER.md", "MEMORY.md"] {
        if let Ok(m) = std::fs::symlink_metadata(home.join(top)) {
            if m.file_type().is_file() {
                let ms = m
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_millis() as i64)
                    .unwrap_or(now);
                doc_mtimes_ms.push(ms);
            }
        }
    }
    for dir_name in [
        "roles",
        "channels",
        "decisions",
        "journal",
        "memory",
        "knowledge",
        "contacts",
    ] {
        let dir = home.join(dir_name);
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for entry in rd.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if !name.ends_with(".md") || name.starts_with('.') {
                    continue;
                }
                if let Ok(m) = std::fs::symlink_metadata(entry.path()) {
                    if m.file_type().is_file() {
                        let ms = m
                            .modified()
                            .ok()
                            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                            .map(|d| d.as_millis() as i64)
                            .unwrap_or(now);
                        doc_mtimes_ms.push(ms);
                    }
                }
            }
        }
    }
    let total = doc_mtimes_ms.len();
    if total == 0 {
        return vec![0.0, 0.0, 0.0, 0.0, 0.0, 0.0, cache_hit_pct];
    }

    let day_ms: i64 = 86_400_000;
    let mut out = Vec::with_capacity(7);
    for offset in (0..7).rev() {
        if offset == 0 {
            out.push(cache_hit_pct);
            continue;
        }
        let cutoff = now - offset * day_ms;
        let present = doc_mtimes_ms.iter().filter(|&&t| t <= cutoff).count();
        let pct = ((present as f64 / total as f64) * cache_hit_pct * 10.0).round() / 10.0;
        out.push(pct.clamp(0.0, cache_hit_pct));
    }
    out
}

#[derive(Debug, Deserialize)]
struct DispatchDiagnoseBody {
    station_id: String,
    #[serde(default)]
    station_name: Option<String>,
}

/// `POST /api/v1/overview/dispatch-diagnose`: enqueue a read-only station diagnostic
/// request to `moss-kube` with `from: "web-console"`.
pub fn handle_overview_dispatch_diagnose(ctx: &WebContext, body: &[u8]) -> WebResponse {
    if let Err(resp) = super::require_host_mode(ctx) {
        return resp;
    }
    let input: DispatchDiagnoseBody = match serde_json::from_slice(body) {
        Ok(v) => v,
        Err(e) => return ctx.json_error(400, "invalid_json", &format!("Invalid JSON: {e}")),
    };
    let station_id = input.station_id.trim();
    let canonical_name = match station_id {
        "slack" => "Slack 通道",
        "plane-a" => "主对话 (Plane A)",
        "plane-b" => "群聊隔离池 (Plane B)",
        "plane-c" => "工作会话 (Plane C)",
        "patrol" => "定时巡检",
        _ => {
            return ctx.json_error(
                400,
                "invalid_station",
                "station_id 仅支持 slack、plane-a、plane-b、plane-c 或 patrol",
            );
        }
    };
    let display_name = input
        .station_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.chars().count() <= 60 && !s.chars().any(char::is_control))
        .unwrap_or(canonical_name);

    let check_hint = match station_id {
        "slack" => "检查 `cc-moss slack status --json`、Socket Mode 连接态、文件权限范围与最近错误日志。",
        "plane-a" => "检查主对话健康度、待处理 Step-Up / 技能提案、以及本机 `cc-moss moss status`。",
        "plane-b" => "检查群聊隔离温池状态、频道绑定配置与近期隔离审计记录。",
        "plane-c" => "检查活跃工作会话（`SESSIONS.md` / `cc-moss ls --json`），定位卡住或异常会话（只读 `moss act inspect`）。",
        _ => "检查最近一次巡检结果、配额状态、静默窗口与未完成定时任务。",
    };

    let dispatch_text = format!(
        "[控制台只读诊断请求]\nOwner 从 Web 控制台对站点 `{station_id}`（{display_name}）发起了只读健康诊断。\n\
         请执行只读排查（不要修改配置或执行破坏性操作）：\n\
         - {check_hint}\n\
         - 完成后在 Slack 私信给出 3 行以内的结论、根因与建议下一步。"
    );
    let summary_msg = format!("已派发站点诊断：{display_name} ({station_id})");

    match enqueue_web_console_dispatch(
        ctx,
        dispatch_text,
        "dispatch_overview_diagnose",
        &[station_id.to_string()],
        &summary_msg,
    ) {
        Ok((id, bot_name)) => ctx.json_status(
            202,
            json!({
                "ok": true,
                "queued": true,
                "id": id,
                "bot_name": bot_name,
                "station_id": station_id,
                "message": format!("已向 {bot_name} 派发「{display_name}」只读诊断任务，请在 Slack 私信查看结果。"),
            }),
        ),
        Err(resp) => resp,
    }
}

pub(crate) fn build_trend_7d(
    now: i64,
    todos: &[moss_core::todos::TodoItem],
    audits: &[moss_core::moss::act::AuditEntry],
) -> Vec<Value> {
    let day_ms: i64 = 86_400_000;
    let mut out = Vec::with_capacity(7);
    for offset in (0..7).rev() {
        let ts = now - offset * day_ms;
        let iso = rfc3339(ts);
        let date_key = iso.get(..10).unwrap_or("");
        let label = if offset == 0 {
            "今日".to_string()
        } else {
            iso.get(5..10).unwrap_or(date_key).to_string()
        };
        let done = todos
            .iter()
            .filter(|t| {
                t.completed_at
                    .as_deref()
                    .is_some_and(|c| c.starts_with(date_key))
            })
            .count();
        let is_blocked = |outcome: &str| {
            matches!(
                outcome.to_ascii_lowercase().as_str(),
                "refused" | "denied" | "blocked" | "failed"
            )
        };
        let blocked = audits
            .iter()
            .filter(|a| a.at.starts_with(date_key) && is_blocked(&a.outcome))
            .count();
        let channel = audits
            .iter()
            .filter(|a| a.at.starts_with(date_key) && !is_blocked(&a.outcome))
            .count();
        out.push(json!({
            "day": label,
            "done": done,
            "channel": channel,
            "blocked": blocked,
        }));
    }
    out
}

fn short_hhmmss(ts: &str) -> String {
    if let Some(t) = ts.split('T').nth(1).or_else(|| ts.split(' ').nth(1)) {
        return t.trim_end_matches('Z').chars().take(8).collect();
    }
    ts.chars().take(8).collect()
}

fn short_hhmm(ts: &str) -> String {
    short_hhmmss(ts).chars().take(5).collect()
}

// ---------------------------------------------------------------- 02 Todos CRUD

/// `GET /api/v1/todos`
pub fn handle_todos_list(ctx: &WebContext) -> WebResponse {
    let store = TodoStore::new(ctx.moss_home());
    let items = match store.list(None) {
        Ok(list) => list,
        Err(e) => return ctx.json_error(500, "todos_error", &format!("{e:#}")),
    };
    let counts = store.counts().unwrap_or_default();
    ctx.json_ok(json!({
        "items": items,
        "counts": counts,
    }))
}

#[derive(Deserialize)]
struct CreateTodoBody {
    title: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    priority: Option<TodoPriority>,
    #[serde(default)]
    column: Option<TodoColumn>,
    #[serde(default)]
    source: Option<String>,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    steps: Vec<TodoStep>,
    #[serde(default)]
    agent: Option<String>,
    #[serde(default)]
    session_slot: Option<String>,
    #[serde(default)]
    artifact_paths: Vec<String>,
}

/// `POST /api/v1/todos`
pub fn handle_todos_create(ctx: &WebContext, body: &[u8]) -> WebResponse {
    if let Err(resp) = super::require_host_mode(ctx) {
        return resp;
    }
    let input: CreateTodoBody = match serde_json::from_slice(body) {
        Ok(v) => v,
        Err(e) => return ctx.json_error(400, "invalid_json", &format!("Invalid JSON: {e}")),
    };
    let store = TodoStore::new(ctx.moss_home());
    let new_todo = NewTodo {
        id: None,
        title: input.title,
        description: input.description,
        priority: input.priority.unwrap_or_default(),
        column: input.column.unwrap_or_default(),
        source: Some(input.source.unwrap_or_else(|| "控制台".to_string())),
        tags: input.tags,
        steps: input.steps,
        agent: input.agent,
        session_slot: input.session_slot,
        artifact_paths: input.artifact_paths,
    };
    match store.create(new_todo) {
        Ok(item) => ctx.json_status(201, serde_json::to_value(item).unwrap_or(Value::Null)),
        Err(e) => ctx.json_error(400, "invalid_todo", &format!("{e:#}")),
    }
}

#[derive(Deserialize)]
struct DispatchTodoBody {
    prompt: String,
}

const MAX_DISPATCH_PROMPT_CHARS: usize = 4_000;

/// `POST /api/v1/todos/dispatch`: hand a natural-language task request to `moss-kube`
/// via its inbox so Moss decomposes, prioritizes, and writes the Kanban todo itself.
///
/// Security: NEVER writes `chat::FROM_YOU` or `user-say.txt` so Web Console dispatch
/// can never forge `--because` destructive consent.
pub fn handle_todos_dispatch(ctx: &WebContext, body: &[u8]) -> WebResponse {
    if let Err(resp) = super::require_host_mode(ctx) {
        return resp;
    }
    let input: DispatchTodoBody = match serde_json::from_slice(body) {
        Ok(v) => v,
        Err(e) => return ctx.json_error(400, "invalid_json", &format!("Invalid JSON: {e}")),
    };
    let prompt = input.prompt.trim();
    if prompt.is_empty() {
        return ctx.json_error(400, "empty_prompt", "任务描述不能为空");
    }
    if prompt.chars().count() > MAX_DISPATCH_PROMPT_CHARS {
        return ctx.json_error(400, "prompt_too_long", "任务描述超过 4000 字上限");
    }
    if prompt
        .chars()
        .any(|c| c.is_control() && c != '\n' && c != '\t')
    {
        return ctx.json_error(400, "invalid_chars", "任务描述包含不支持的控制字符");
    }

    let home = ctx.moss_home();
    if let Err(e) = store_dir::ensure_private_dir(&home) {
        return ctx.json_error(
            500,
            "home_unavailable",
            &format!("无法访问 Moss 工作区：{e:#}"),
        );
    }

    let now = now_ms();
    let dispatch_text = format!(
        "[控制台任务派单]\nOwner 从 Web 控制台提交了一条任务需求，请自动拆解编排（提炼标题、判断优先级 P0/P1/P2、拆分子步骤与标签），调用 `cc-moss todo add` 写入看板；若适合立即推进或派发子会话，按组织规范执行并在 Slack 私信简短汇报。\n\n原始需求：\n{prompt}"
    );
    let message = inbox::Message {
        schema: 1,
        id: inbox::new_id(now),
        at: rfc3339(now),
        from: "web-console".to_string(),
        text: dispatch_text.clone(),
        ..inbox::Message::default()
    };

    if let Err(e) = chat::append(
        &home,
        &chat::Line::message(&message.id, &message.at, "web-console", &dispatch_text),
    ) {
        return ctx.json_error(
            500,
            "chat_write_failed",
            &format!("记录任务派单失败：{e:#}"),
        );
    }
    if let Err(e) = inbox::put(&home, &message) {
        let err_str = format!("{e}");
        let _ = chat::append(
            &home,
            &chat::Line::state(&message.id, &message.at, "failed", Some(&err_str)),
        );
        return ctx.json_error(
            500,
            "inbox_write_failed",
            &format!("投递给 Moss 失败：{e:#}"),
        );
    }

    ctx.json_status(
        202,
        json!({
            "ok": true,
            "queued": true,
            "id": message.id,
        }),
    )
}

/// `PATCH /api/v1/todos/:id`
pub fn handle_todos_patch(ctx: &WebContext, id: &str, body: &[u8]) -> WebResponse {
    if let Err(resp) = super::require_host_mode(ctx) {
        return resp;
    }
    let patch: TodoPatch = match serde_json::from_slice(body) {
        Ok(v) => v,
        Err(e) => return ctx.json_error(400, "invalid_json", &format!("Invalid JSON: {e}")),
    };
    let store = TodoStore::new(ctx.moss_home());
    match store.update(id, patch) {
        Ok(item) => ctx.json_ok(serde_json::to_value(item).unwrap_or(Value::Null)),
        Err(e) => {
            let msg = format!("{e:#}");
            let status = if msg.contains("not found") { 404 } else { 400 };
            ctx.json_error(status, "todo_update_failed", &msg)
        }
    }
}

#[derive(Deserialize)]
struct MoveTodoBody {
    column: TodoColumn,
    #[serde(default)]
    order: Option<u32>,
}

/// `POST /api/v1/todos/:id/move`
pub fn handle_todos_move(ctx: &WebContext, id: &str, body: &[u8]) -> WebResponse {
    if let Err(resp) = super::require_host_mode(ctx) {
        return resp;
    }
    let input: MoveTodoBody = match serde_json::from_slice(body) {
        Ok(v) => v,
        Err(e) => return ctx.json_error(400, "invalid_json", &format!("Invalid JSON: {e}")),
    };
    let store = TodoStore::new(ctx.moss_home());
    match store.move_column(id, input.column, input.order) {
        Ok(item) => ctx.json_ok(serde_json::to_value(item).unwrap_or(Value::Null)),
        Err(e) => {
            let msg = format!("{e:#}");
            let status = if msg.contains("not found") { 404 } else { 400 };
            ctx.json_error(status, "todo_move_failed", &msg)
        }
    }
}

#[derive(Debug, Deserialize, Default)]
struct DispatchTodoItemBody {
    #[serde(default)]
    mode: Option<String>,
}

/// `POST /api/v1/todos/:id/dispatch`: look up an existing Todo server-side by `id` and
/// enqueue a safe `"web-console"` prompt to `moss-kube` to either advance or decompose it.
pub fn handle_todo_item_dispatch(ctx: &WebContext, id: &str, body: &[u8]) -> WebResponse {
    if let Err(resp) = super::require_host_mode(ctx) {
        return resp;
    }
    let input: DispatchTodoItemBody = if body.is_empty() {
        DispatchTodoItemBody::default()
    } else {
        match serde_json::from_slice(body) {
            Ok(v) => v,
            Err(e) => return ctx.json_error(400, "invalid_json", &format!("Invalid JSON: {e}")),
        }
    };
    let mode = input
        .mode
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("advance");
    if !matches!(mode, "advance" | "decompose") {
        return ctx.json_error(400, "invalid_mode", "mode 仅支持 `advance` 或 `decompose`");
    }

    let store = TodoStore::new(ctx.moss_home());
    let todo = match store.get(id) {
        Ok(Some(item)) => item,
        Ok(None) => return ctx.json_error(404, "not_found", &format!("todo `{id}` not found")),
        Err(e) => return ctx.json_error(400, "invalid_todo_id", &format!("{e:#}")),
    };

    let tok = ctx.current_token_snapshot();
    let safe_title = scrub_secrets(&todo.title, &tok);
    let safe_desc = scrub_secrets(&todo.description, &tok);
    let steps_summary = if todo.steps.is_empty() {
        "（暂无子步骤）".to_string()
    } else {
        todo.steps
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let mark = if s.done { "x" } else { " " };
                format!("{}. [{}] {}", i + 1, mark, scrub_secrets(&s.text, &tok))
            })
            .collect::<Vec<_>>()
            .join("\n")
    };

    let (mode_label, instruction) = match mode {
        "decompose" => (
            "拆解子步骤",
            "请将该任务拆解为清晰可执行的小步骤与验收点，使用 `cc-moss todo` 更新子步骤与描述，并在 Slack 私信简洁同步拆解方案（先不执行破坏性操作）。",
        ),
        _ => (
            "推进执行",
            "请结合当前看板上下文立即推进此任务（若为耗时开发/排查可按规范委派同事会话），同步更新 `cc-moss todo` 进度并在 Slack 私信汇报关键进展。",
        ),
    };

    let dispatch_text = format!(
        "[控制台看板任务派发 · {mode_label}]\n\
         - 任务 ID：`{}`\n\
         - 标题：{}\n\
         - 优先级：{} · 当前列：{}\n\
         - 说明：{}\n\
         - 子步骤：\n{}\n\n\
         {instruction}",
        todo.id,
        safe_title,
        todo.priority.as_str(),
        todo.column.as_str(),
        if safe_desc.is_empty() {
            "（无）"
        } else {
            safe_desc.as_str()
        },
        steps_summary
    );
    let summary_msg = format!("已派发看板任务 {}（{mode_label}）", todo.id);

    match enqueue_web_console_dispatch(
        ctx,
        dispatch_text,
        "dispatch_todo_item",
        &[todo.id.clone(), mode.to_string()],
        &summary_msg,
    ) {
        Ok((msg_id, bot_name)) => ctx.json_status(
            202,
            json!({
                "ok": true,
                "queued": true,
                "id": msg_id,
                "todo_id": todo.id,
                "mode": mode,
                "bot_name": bot_name,
                "message": format!("已向 {bot_name} 派发任务「{safe_title}」（{mode_label}），请在 Slack 私信查看进展。"),
            }),
        ),
        Err(resp) => resp,
    }
}

/// `DELETE /api/v1/todos/:id`
pub fn handle_todos_delete(ctx: &WebContext, id: &str) -> WebResponse {
    if let Err(resp) = super::require_host_mode(ctx) {
        return resp;
    }
    let store = TodoStore::new(ctx.moss_home());
    match store.delete(id) {
        Ok(true) => ctx.json_ok(json!({ "deleted": true, "id": id })),
        Ok(false) => ctx.json_error(404, "not_found", &format!("todo `{id}` not found")),
        Err(e) => ctx.json_error(400, "todo_delete_failed", &format!("{e:#}")),
    }
}

// ---------------------------------------------------------------- Deliverables & Inbox & Media

struct DeliverableEntry {
    id: String,
    filename: String,
    rel_path: String,
    abs_path: Option<PathBuf>,
    kind: String,
    channel: String,
    summary: String,
    size_bytes: u64,
    created_at: String,
}

fn collect_deliverables(home: &Path, web_token: &str) -> Vec<DeliverableEntry> {
    let results: HashMap<String, OutboxResult> = read_outbox_results(home)
        .into_iter()
        .map(|r| (r.id.clone(), r))
        .collect();
    let mut items = Vec::new();
    let mut seen_paths = std::collections::HashSet::new();

    if let Some(manifest_text) =
        read_regular_text_no_follow(&outbox_manifest_path(home), 4 * 1024 * 1024)
    {
        for line in manifest_text.lines().rev() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let Ok(entry) = serde_json::from_str::<OutboxItem>(trimmed) else {
                continue;
            };
            let rel = entry
                .rel_path
                .strip_prefix("files/")
                .unwrap_or(&entry.rel_path)
                .to_string();
            seen_paths.insert(rel.clone());
            let abs_path = verify_outbox_file_path(home, &entry.rel_path).ok();
            let size_bytes = abs_path
                .as_deref()
                .and_then(|p| std::fs::metadata(p).ok())
                .map(|m| m.len())
                .unwrap_or(0);
            let res = results.get(&entry.id);
            let kind = infer_deliverable_kind(
                &entry.filename,
                res.and_then(|r| r.canvas_id.as_deref()).is_some(),
            );
            let channel = if entry.channel_id.starts_with('D') {
                "Owner DM".to_string()
            } else {
                entry.channel_id.clone()
            };
            let summary_raw = entry
                .teaser
                .as_deref()
                .or(entry.initial_comment.as_deref())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(&entry.title);
            items.push(DeliverableEntry {
                id: entry.id,
                filename: entry.filename,
                rel_path: rel,
                abs_path,
                kind,
                channel,
                summary: scrub_secrets(summary_raw, web_token),
                size_bytes,
                created_at: res
                    .map(|r| r.completed_at.clone())
                    .unwrap_or(entry.created_at),
            });
        }
    }

    // Also include direct non-symlink files inside outbox/files/ not already listed in manifest.
    let files_root = outbox_files_dir(home);
    let mut extra_files = Vec::new();
    walk_regular_files_no_follow(&files_root, &files_root, &mut extra_files);
    for (rel, path, size, mtime_ms) in extra_files {
        if seen_paths.contains(&rel) {
            continue;
        }
        let filename = path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| rel.clone());
        let kind = infer_deliverable_kind(&filename, false);
        items.push(DeliverableEntry {
            id: format!("file-{}", rel.replace('/', "_")),
            filename,
            rel_path: rel,
            abs_path: Some(path),
            kind,
            channel: "Outbox".to_string(),
            summary: "本地交付产物".to_string(),
            size_bytes: size,
            created_at: rfc3339(mtime_ms),
        });
    }

    items.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    items
}

fn infer_deliverable_kind(filename: &str, has_canvas: bool) -> String {
    if has_canvas {
        return "canvas".to_string();
    }
    let ext = Path::new(filename)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    match ext.as_deref() {
        Some("html" | "htm") => "html".to_string(),
        Some("md" | "markdown") => "md".to_string(),
        Some("png" | "jpg" | "jpeg" | "webp" | "gif") => "image".to_string(),
        _ => "file".to_string(),
    }
}

fn parse_pagination(query: &str, total: usize) -> (usize, usize, usize, bool) {
    let offset = url_query_param(query, "offset")
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(0);
    let requested_limit = url_query_param(query, "limit")
        .and_then(|s| s.parse::<usize>().ok())
        .map(|l| l.clamp(1, 500));
    let start = offset.min(total);
    let end = match requested_limit {
        Some(lim) => start.saturating_add(lim).min(total),
        None => total,
    };
    let effective_limit = requested_limit.unwrap_or(total);
    let has_more = end < total;
    (start, end, effective_limit, has_more)
}

const IMAGE_PROBE_MAX_BYTES: u64 = 64 * 1024;

/// Fast, header-only image dimension prober (reads at most 64 KiB via `O_NOFOLLOW`, zero
/// external image-decoding crates). Supports PNG, GIF, WebP (VP8/VP8L/VP8X), and JPEG (SOF).
pub(crate) fn probe_image_dimensions(path: &Path) -> Option<(u32, u32)> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
        .ok()?;
    let mut buf = Vec::with_capacity(4096);
    file.take(IMAGE_PROBE_MAX_BYTES)
        .read_to_end(&mut buf)
        .ok()?;
    parse_image_dimensions(&buf)
}

/// Pure header-only parser for PNG, GIF, WebP (VP8/VP8L/VP8X), and JPEG SOF dimensions.
pub(crate) fn parse_image_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    // 1. PNG: 8-byte signature + IHDR chunk (4 len + 4 "IHDR" + 4 width + 4 height)
    if bytes.len() >= 24 && &bytes[0..8] == b"\x89PNG\r\n\x1a\n" && &bytes[12..16] == b"IHDR" {
        let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
        let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
        return (w > 0 && h > 0).then_some((w, h));
    }

    // 2. GIF87a / GIF89a: 6-byte magic + 2-byte LE width + 2-byte LE height
    if bytes.len() >= 10 && (bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a")) {
        let w = u16::from_le_bytes([bytes[6], bytes[7]]) as u32;
        let h = u16::from_le_bytes([bytes[8], bytes[9]]) as u32;
        return (w > 0 && h > 0).then_some((w, h));
    }

    // 3. WebP (RIFF....WEBP + VP8 / VP8L / VP8X)
    if bytes.len() >= 25 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        match &bytes[12..16] {
            b"VP8 " if bytes.len() >= 30 => {
                if bytes[23..26] == [0x9D, 0x01, 0x2A] {
                    let w = (u16::from_le_bytes([bytes[26], bytes[27]]) & 0x3FFF) as u32;
                    let h = (u16::from_le_bytes([bytes[28], bytes[29]]) & 0x3FFF) as u32;
                    return (w > 0 && h > 0).then_some((w, h));
                }
            }
            b"VP8L" if bytes.len() >= 25 => {
                if bytes[20] == 0x2F {
                    let bits = u32::from_le_bytes([bytes[21], bytes[22], bytes[23], bytes[24]]);
                    let w = (bits & 0x3FFF) + 1;
                    let h = ((bits >> 14) & 0x3FFF) + 1;
                    return Some((w, h));
                }
            }
            b"VP8X" if bytes.len() >= 30 => {
                let w = 1
                    + ((bytes[24] as u32) | ((bytes[25] as u32) << 8) | ((bytes[26] as u32) << 16));
                let h = 1
                    + ((bytes[27] as u32) | ((bytes[28] as u32) << 8) | ((bytes[29] as u32) << 16));
                return Some((w, h));
            }
            _ => {}
        }
    }

    // 4. JPEG: scan markers starting after SOI (0xFF 0xD8) for SOF0..SOF15
    if bytes.len() >= 4 && bytes[0] == 0xFF && bytes[1] == 0xD8 {
        let mut i = 2usize;
        while i + 1 < bytes.len() {
            if bytes[i] != 0xFF {
                i += 1;
                continue;
            }
            while i < bytes.len() && bytes[i] == 0xFF {
                i += 1;
            }
            if i >= bytes.len() {
                break;
            }
            let marker = bytes[i];
            i += 1;
            // EOI / SOS end header scanning
            if marker == 0xD9 || marker == 0xDA {
                break;
            }
            // Standalone markers without length payload
            if marker == 0x01 || (0xD0..=0xD8).contains(&marker) {
                continue;
            }
            if i + 2 > bytes.len() {
                break;
            }
            let seg_len = u16::from_be_bytes([bytes[i], bytes[i + 1]]) as usize;
            if seg_len < 2 {
                break;
            }
            let is_sof = matches!(
                marker,
                0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF
            );
            if is_sof {
                if seg_len >= 7 && i + 7 <= bytes.len() {
                    let h = u16::from_be_bytes([bytes[i + 3], bytes[i + 4]]) as u32;
                    let w = u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]) as u32;
                    return (w > 0 && h > 0).then_some((w, h));
                }
                break;
            }
            match i.checked_add(seg_len) {
                Some(next) if next <= bytes.len() => i = next,
                _ => break,
            }
        }
    }

    None
}

/// `GET /api/v1/deliverables[?offset=&limit=]`
pub fn handle_deliverables(ctx: &WebContext, query: &str) -> WebResponse {
    let tok = ctx.current_token_snapshot();
    let entries = collect_deliverables(&ctx.moss_home(), &tok);
    let total = entries.len();
    let (start, end, limit, has_more) = parse_pagination(query, total);
    let items: Vec<Value> = entries
        .into_iter()
        .skip(start)
        .take(end.saturating_sub(start))
        .map(|d| {
            let dims = if d.kind == "image" {
                d.abs_path.as_deref().and_then(probe_image_dimensions)
            } else {
                None
            };
            let encoded = percent_encode_query(&d.rel_path);
            json!({
                "id": d.id,
                "filename": d.filename,
                "rel_path": d.rel_path,
                "kind": d.kind,
                "channel": d.channel,
                "summary": d.summary,
                "size_bytes": d.size_bytes,
                "width": dims.map(|(w, _)| w),
                "height": dims.map(|(_, h)| h),
                "created_at": d.created_at,
                "preview_url": format!("/api/v1/files/media?scope=outbox&path={encoded}"),
                "download_url": format!("/api/v1/files/media?scope=outbox&path={encoded}&download=1"),
            })
        })
        .collect();
    ctx.json_ok(json!({
        "total": total,
        "offset": start,
        "limit": limit,
        "has_more": has_more,
        "items": items,
    }))
}

/// `GET /api/v1/inbox[?offset=&limit=]`
pub fn handle_inbox(ctx: &WebContext, query: &str) -> WebResponse {
    let root = media_inbox_dir(&ctx.moss_home());
    let mut files = Vec::new();
    walk_regular_files_no_follow(&root, &root, &mut files);
    files.sort_by_key(|a| std::cmp::Reverse(a.3));

    let total = files.len();
    let used_bytes: u64 = files
        .iter()
        .fold(0u64, |acc, (_, _, size, _)| acc.saturating_add(*size));
    let (start, end, limit, has_more) = parse_pagination(query, total);

    let mut items = Vec::with_capacity(end.saturating_sub(start));
    for (idx, (rel, path, size, mtime_ms)) in files
        .into_iter()
        .enumerate()
        .skip(start)
        .take(end.saturating_sub(start))
    {
        let filename = path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| rel.clone());
        let mime = mime_for_media_path(&path);
        let dims = if mime.starts_with("image/") {
            probe_image_dimensions(&path)
        } else {
            None
        };
        let encoded = percent_encode_query(&rel);
        items.push(json!({
            "id": format!("in-{}", idx + 1),
            "filename": filename,
            "rel_path": rel,
            "mime": mime,
            "size_bytes": size,
            "width": dims.map(|(w, _)| w),
            "height": dims.map(|(_, h)| h),
            "received_at": rfc3339(mtime_ms),
            "scope": "owner",
            "preview_url": format!("/api/v1/files/media?scope=inbox&path={encoded}"),
        }));
    }

    ctx.json_ok(json!({
        "used_bytes": used_bytes,
        "quota_bytes": INBOUND_CACHE_MAX_BYTES,
        "total": total,
        "offset": start,
        "limit": limit,
        "has_more": has_more,
        "items": items,
    }))
}

#[derive(Debug, Deserialize)]
struct DispatchInboxActionBody {
    action: String,
    #[serde(default)]
    rel_path: Option<String>,
}

/// `POST /api/v1/inbox/dispatch-action`: enqueue a safe `"web-console"` inbox inspect or
/// cleanup request to `moss-kube`, strictly validating `rel_path` stays inside `media-inbox/`.
pub fn handle_inbox_dispatch_action(ctx: &WebContext, body: &[u8]) -> WebResponse {
    if let Err(resp) = super::require_host_mode(ctx) {
        return resp;
    }
    let input: DispatchInboxActionBody = match serde_json::from_slice(body) {
        Ok(v) => v,
        Err(e) => return ctx.json_error(400, "invalid_json", &format!("Invalid JSON: {e}")),
    };
    let action = input.action.trim();
    if !matches!(action, "inspect" | "cleanup") {
        return ctx.json_error(
            400,
            "invalid_action",
            "action 仅支持 `inspect` 或 `cleanup`",
        );
    }

    let home = ctx.moss_home();
    let clean_rel = input
        .rel_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let verified_path = match (action, clean_rel) {
        ("inspect", None) => {
            return ctx.json_error(400, "missing_rel_path", "inspect 操作必须指定 rel_path");
        }
        (_, Some(rel)) => match verify_inbox_file_path(&home, rel) {
            Ok(abs) => Some((rel.to_string(), abs)),
            Err(e) => {
                let msg = format!("{e:#}");
                let status = if msg.contains("No such file") || msg.contains("missing") {
                    404
                } else {
                    400
                };
                return ctx.json_error(status, "invalid_media_path", &msg);
            }
        },
        (_, None) => None,
    };

    let (dispatch_text, audit_args, summary_msg) = match (action, verified_path) {
        ("inspect", Some((rel, abs))) => (
            format!(
                "[控制台资料箱只读检视请求]\nOwner 从 Web 控制台请求检视入站资料箱文件：`media-inbox/{rel}`\n\
                 本地路径：`{}`\n\
                 请以只读方式阅读/识别该文件内容（图片/文档/日志），提炼核心要点并在 Slack 私信简洁回复（不执行任何修改操作）。",
                abs.display()
            ),
            vec!["inspect".to_string(), rel.clone()],
            format!("已派发资料箱只读检视：media-inbox/{rel}"),
        ),
        ("cleanup", Some((rel, _abs))) => (
            format!(
                "[控制台资料箱整理建议请求]\nOwner 从 Web 控制台关注入站资料箱文件：`media-inbox/{rel}`。\n\
                 请先确认该文件是否仍被活跃任务引用；如需清理或归档，请按安全规范在 Slack 私信说明并征求 Owner 确认后再处理。"
            ),
            vec!["cleanup".to_string(), rel.clone()],
            format!("已派发资料箱清理评估：media-inbox/{rel}"),
        ),
        _ => (
            "[控制台资料箱容量整理请求]\nOwner 从 Web 控制台发起了一次 `media-inbox/` 缓存整理检查。\n\
             请统计当前 `media-inbox/` 中占用较大的过期文件，列出建议清理清单，并在 Slack 私信简洁汇报（涉及删除前先向 Owner 确认）。"
                .to_string(),
            vec!["cleanup".to_string()],
            "已派发资料箱容量整理评估".to_string(),
        ),
    };

    match enqueue_web_console_dispatch(
        ctx,
        dispatch_text,
        "dispatch_inbox_action",
        &audit_args,
        &summary_msg,
    ) {
        Ok((id, bot_name)) => ctx.json_status(
            202,
            json!({
                "ok": true,
                "queued": true,
                "id": id,
                "action": action,
                "bot_name": bot_name,
                "message": format!("已向 {bot_name} 派发资料箱任务，请在 Slack 私信查看汇报。"),
            }),
        ),
        Err(resp) => resp,
    }
}

/// `GET /api/v1/files/media?scope=outbox|inbox&path=<rel>&download=1`
pub fn handle_files_media(ctx: &WebContext, query: &str) -> WebResponse {
    let Some(scope) = url_query_param(query, "scope") else {
        return ctx.json_error(400, "missing_scope", "Query parameter `scope` is required");
    };
    let Some(rel_path) = url_query_param(query, "path") else {
        return ctx.json_error(400, "missing_path", "Query parameter `path` is required");
    };
    let force_download = url_query_param(query, "download")
        .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));

    let home = ctx.moss_home();
    let resolved = match scope.as_str() {
        "outbox" => verify_outbox_file_path(&home, &rel_path),
        "inbox" => verify_inbox_file_path(&home, &rel_path),
        _ => return ctx.json_error(400, "invalid_scope", "scope must be `outbox` or `inbox`"),
    };
    let target = match resolved {
        Ok(p) => p,
        Err(e) => {
            let msg = format!("{e:#}");
            let code = if msg.contains("missing") || msg.contains("No such file") {
                404
            } else {
                400
            };
            return ctx.json_error(code, "invalid_media_path", &msg);
        }
    };

    let Ok(file) = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&target)
    else {
        return ctx.json_error(404, "not_found", "Media file not found");
    };
    let mut bytes = Vec::new();
    if file
        .take((OUTBOX_MAX_UPLOAD_BYTES as u64).saturating_add(1))
        .read_to_end(&mut bytes)
        .is_err()
        || bytes.len() > OUTBOX_MAX_UPLOAD_BYTES
    {
        return ctx.json_error(413, "file_too_large", "Media file exceeds size cap");
    }

    let mime = mime_for_media_path(&target);
    let raw_name = target
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "file.bin".to_string());
    let ascii_name = ascii_disposition_fallback(&raw_name);
    let rfc5987_name = encode_rfc5987_value(&raw_name);
    let is_inline_safe = matches!(
        mime,
        "image/png"
            | "image/jpeg"
            | "image/webp"
            | "image/gif"
            | "text/plain; charset=utf-8"
            | "text/html; charset=utf-8"
    );
    let disp_kind = if force_download || !is_inline_safe {
        "attachment"
    } else {
        "inline"
    };
    let disposition =
        format!("{disp_kind}; filename=\"{ascii_name}\"; filename*=UTF-8''{rfc5987_name}");

    let mut resp = WebResponse::bytes(200, mime, bytes);
    resp.add_header("Content-Disposition", disposition);
    resp.add_header("Cache-Control", "no-store");
    let csp = if mime.starts_with("text/html") {
        // Strict sandbox CSP prevents untrusted outbox HTML previews from accessing console cookies/APIs.
        "sandbox; default-src 'none'; style-src 'unsafe-inline'; img-src data:"
    } else if mime.starts_with("image/") {
        "default-src 'none'; img-src 'self'"
    } else {
        // Sandbox all other non-image media (PDFs, text, documents, binary downloads).
        "sandbox; default-src 'none'"
    };
    resp.add_header("Content-Security-Policy", csp);
    resp
}

const TEXT_CHUNK_MIN_BYTES: usize = 4 * 1024;
const TEXT_CHUNK_DEFAULT_BYTES: usize = 64 * 1024;
const TEXT_CHUNK_MAX_BYTES: usize = 256 * 1024;
const BINARY_SNIFF_BYTES: usize = 8 * 1024;

/// Return the number of trailing bytes (0..=3) that belong to an incomplete
/// UTF-8 multi-byte character split at the end of a bounded chunk read.
fn incomplete_utf8_tail_len(buf: &[u8]) -> usize {
    let len = buf.len();
    if len == 0 {
        return 0;
    }
    let scan_start = len.saturating_sub(4);
    let mut lead_idx = len;
    for i in (scan_start..len).rev() {
        if (buf[i] & 0xC0) != 0x80 {
            lead_idx = i;
            break;
        }
    }
    if lead_idx == len {
        // Last 4 bytes are all continuation bytes (not valid UTF-8 anyway).
        return 0;
    }
    let lead = buf[lead_idx];
    let expected = if lead & 0x80 == 0 {
        1
    } else if lead & 0xE0 == 0xC0 {
        2
    } else if lead & 0xF0 == 0xE0 {
        3
    } else if lead & 0xF8 == 0xF0 {
        4
    } else {
        return 0;
    };
    let tail_len = len - lead_idx;
    if tail_len < expected {
        tail_len
    } else {
        0
    }
}

/// `GET /api/v1/files/text-chunk?scope=outbox|inbox&path=<rel>&offset=0&max_bytes=65536`
///
/// Streams a bounded, UTF-8-boundary-safe text slice from a jailed Space file so
/// large logs, JSON dumps, Markdown docs, and source files load lazily in O(chunk)
/// memory without pulling multi-MB payloads into the browser.
pub fn handle_files_text_chunk(ctx: &WebContext, query: &str) -> WebResponse {
    let Some(scope) = url_query_param(query, "scope") else {
        return ctx.json_error(400, "missing_scope", "Query parameter `scope` is required");
    };
    let Some(rel_path) = url_query_param(query, "path") else {
        return ctx.json_error(400, "missing_path", "Query parameter `path` is required");
    };
    let offset = url_query_param(query, "offset")
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(0);
    let max_bytes = url_query_param(query, "max_bytes")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(TEXT_CHUNK_DEFAULT_BYTES)
        .clamp(TEXT_CHUNK_MIN_BYTES, TEXT_CHUNK_MAX_BYTES);

    let home = ctx.moss_home();
    let resolved = match scope.as_str() {
        "outbox" => verify_outbox_file_path(&home, &rel_path),
        "inbox" => verify_inbox_file_path(&home, &rel_path),
        _ => return ctx.json_error(400, "invalid_scope", "scope must be `outbox` or `inbox`"),
    };
    let target = match resolved {
        Ok(p) => p,
        Err(e) => {
            let msg = format!("{e:#}");
            let code = if msg.contains("missing") || msg.contains("No such file") {
                404
            } else {
                400
            };
            return ctx.json_error(code, "invalid_media_path", &msg);
        }
    };

    let Ok(mut file) = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&target)
    else {
        return ctx.json_error(404, "not_found", "File not found");
    };
    let Ok(meta) = file.metadata() else {
        return ctx.json_error(404, "not_found", "File metadata unavailable");
    };
    if !meta.file_type().is_file() {
        return ctx.json_error(400, "not_a_file", "Target path is not a regular file");
    }
    let total_bytes = meta.len();
    if offset >= total_bytes {
        return ctx.json_ok(json!({
            "content": "",
            "offset": offset.min(total_bytes),
            "bytes_read": 0,
            "next_offset": total_bytes,
            "total_bytes": total_bytes,
            "has_more": false,
            "is_binary": false,
        }));
    }

    if file.seek(SeekFrom::Start(offset)).is_err() {
        return ctx.json_error(500, "seek_failed", "Unable to seek to requested offset");
    }
    let mut raw = Vec::with_capacity(max_bytes.min((total_bytes - offset) as usize));
    if file
        .by_ref()
        .take(max_bytes as u64)
        .read_to_end(&mut raw)
        .is_err()
    {
        return ctx.json_error(500, "read_failed", "Unable to read file chunk");
    }

    let sniff_len = raw.len().min(BINARY_SNIFF_BYTES);
    if raw[..sniff_len].contains(&0) {
        return ctx.json_ok(json!({
            "content": "",
            "offset": offset,
            "bytes_read": 0,
            "next_offset": offset,
            "total_bytes": total_bytes,
            "has_more": false,
            "is_binary": true,
        }));
    }

    let mut valid_len = raw.len();
    let more_after_raw = offset.saturating_add(raw.len() as u64) < total_bytes;
    if more_after_raw {
        let trim = incomplete_utf8_tail_len(&raw);
        if trim > 0 && trim < raw.len() {
            valid_len -= trim;
        }
    }

    let text = String::from_utf8_lossy(&raw[..valid_len]);
    let tok = ctx.current_token_snapshot();
    let scrubbed = scrub_secrets(&text, &tok);
    let next_offset = offset.saturating_add(valid_len as u64);
    let has_more = next_offset < total_bytes;

    ctx.json_ok(json!({
        "content": scrubbed,
        "offset": offset,
        "bytes_read": valid_len,
        "next_offset": next_offset,
        "total_bytes": total_bytes,
        "has_more": has_more,
        "is_binary": false,
    }))
}

fn ascii_disposition_fallback(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii() && !c.is_ascii_control() && !matches!(c, '"' | '\\' | ';') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "file.bin".to_string()
    } else {
        trimmed.to_string()
    }
}

fn encode_rfc5987_value(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for b in raw.bytes() {
        if b.is_ascii_alphanumeric()
            || matches!(
                b,
                b'!' | b'#' | b'$' | b'&' | b'+' | b'-' | b'.' | b'^' | b'_' | b'`' | b'|' | b'~'
            )
        {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn verify_inbox_file_path(home: &Path, rel_path: &str) -> anyhow::Result<PathBuf> {
    if rel_path.is_empty()
        || rel_path.contains('\0')
        || rel_path.contains('\\')
        || rel_path.chars().any(char::is_control)
    {
        anyhow::bail!("invalid inbox file path");
    }
    if Path::new(rel_path).is_absolute() || rel_path.starts_with('/') {
        anyhow::bail!("inbox path must be relative");
    }
    let inbox_dir = media_inbox_dir(home);
    for dir in [home, inbox_dir.as_path()] {
        let meta = std::fs::symlink_metadata(dir)?;
        if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
            anyhow::bail!("refusing symlink or non-directory {}", dir.display());
        }
    }
    let mut cur = inbox_dir.clone();
    let mut count = 0usize;
    for comp in Path::new(rel_path).components() {
        match comp {
            Component::Normal(seg) => {
                let s = seg.to_string_lossy();
                if s.is_empty() || s == "." || s == ".." {
                    anyhow::bail!("traversal segment rejected");
                }
                cur.push(seg);
                let meta = std::fs::symlink_metadata(&cur)?;
                if meta.file_type().is_symlink() {
                    anyhow::bail!("refusing symlink in inbox path");
                }
                count += 1;
            }
            _ => anyhow::bail!("disallowed path component"),
        }
    }
    if count == 0 {
        anyhow::bail!("empty inbox path");
    }
    let meta = std::fs::symlink_metadata(&cur)?;
    if !meta.file_type().is_file() {
        anyhow::bail!("inbox target is not a regular file");
    }
    let canon_root = std::fs::canonicalize(&inbox_dir)?;
    let canon_file = std::fs::canonicalize(&cur)?;
    if !canon_file.starts_with(&canon_root) || canon_file == canon_root {
        anyhow::bail!("inbox path escapes media-inbox boundary");
    }
    Ok(canon_file)
}

const MAX_WALK_DEPTH: usize = 8;
const MAX_WALK_ENTRIES: usize = 2000;

fn walk_regular_files_no_follow(
    root: &Path,
    cur: &Path,
    out: &mut Vec<(String, PathBuf, u64, i64)>,
) {
    let mut visited = 0usize;
    walk_regular_files_no_follow_bounded(root, cur, 0, &mut visited, out);
}

fn walk_regular_files_no_follow_bounded(
    root: &Path,
    cur: &Path,
    depth: usize,
    visited: &mut usize,
    out: &mut Vec<(String, PathBuf, u64, i64)>,
) {
    if depth > MAX_WALK_DEPTH || *visited >= MAX_WALK_ENTRIES || out.len() >= MAX_WALK_ENTRIES {
        return;
    }
    let Ok(meta) = std::fs::symlink_metadata(cur) else {
        return;
    };
    if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
        return;
    }
    let Ok(rd) = std::fs::read_dir(cur) else {
        return;
    };
    for entry in rd.flatten() {
        if *visited >= MAX_WALK_ENTRIES || out.len() >= MAX_WALK_ENTRIES {
            break;
        }
        *visited += 1;
        let path = entry.path();
        let name = entry.file_name();
        if name.to_string_lossy().starts_with('.') {
            continue;
        }
        let Ok(m) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if m.file_type().is_symlink() {
            continue;
        }
        if m.file_type().is_dir() {
            if depth < MAX_WALK_DEPTH {
                walk_regular_files_no_follow_bounded(root, &path, depth + 1, visited, out);
            }
        } else if m.file_type().is_file() {
            if let Ok(rel) = path.strip_prefix(root) {
                let rel_str = rel.to_string_lossy().replace('\\', "/");
                let mtime_ms = m
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_millis() as i64)
                    .unwrap_or_else(now_ms);
                out.push((rel_str, path, m.len(), mtime_ms));
            }
        }
    }
}

fn mime_for_media_path(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    match ext.as_deref() {
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("gif") => "image/gif",
        Some("html" | "htm") => "text/html; charset=utf-8",
        Some(
            "md" | "markdown" | "txt" | "log" | "json" | "jsonl" | "csv" | "yaml" | "yml" | "toml",
        ) => "text/plain; charset=utf-8",
        Some("pdf") => "application/pdf",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use moss_core::moss::act::AuditEntry;

    #[test]
    fn disposition_helpers_stay_pure_ascii_for_unicode_filenames() {
        let fallback = ascii_disposition_fallback("报告\"bad;\\name.pdf");
        assert!(fallback.is_ascii(), "{fallback}");
        assert!(!fallback.contains('"') && !fallback.contains(';') && !fallback.contains('\\'));
        assert!(fallback.ends_with(".pdf"), "{fallback}");

        let encoded = encode_rfc5987_value("报告.pdf");
        assert!(encoded.is_ascii(), "{encoded}");
        assert_eq!(encoded, "%E6%8A%A5%E5%91%8A.pdf");
    }

    #[test]
    fn build_trend_7d_counts_channel_and_blocked_disjointly() {
        let now = now_ms();
        let today = rfc3339(now);
        let mk = |outcome: &str| AuditEntry {
            schema: 1,
            at: today.clone(),
            by: "moss".into(),
            action: Some("inspect".into()),
            args: vec![],
            outcome: outcome.into(),
            message: String::new(),
            id: None,
            mode: None,
            because: None,
            extra: serde_json::Map::new(),
        };
        let audits = vec![mk("done"), mk("allowed"), mk("denied"), mk("blocked")];
        let trend = build_trend_7d(now, &[], &audits);
        let latest = trend.last().unwrap();
        assert_eq!(latest["channel"], 2);
        assert_eq!(latest["blocked"], 2);
    }

    #[test]
    fn walk_regular_files_enforces_depth_cap() {
        let dir = tempfile::tempdir().unwrap();
        let mut cur = dir.path().to_path_buf();
        for level in 0..=10 {
            std::fs::write(cur.join(format!("f{level}.txt")), b"x").unwrap();
            cur = cur.join(format!("d{level}"));
            std::fs::create_dir_all(&cur).unwrap();
        }
        let mut found = Vec::new();
        walk_regular_files_no_follow(dir.path(), dir.path(), &mut found);
        assert!(found.iter().any(|(rel, _, _, _)| rel == "f0.txt"));
        assert!(
            !found.iter().any(|(rel, _, _, _)| rel.contains("f10.txt")),
            "depth > MAX_WALK_DEPTH must be pruned: {found:?}"
        );
    }

    #[test]
    fn parse_image_dimensions_supports_png_gif_jpeg_and_webp_variants() {
        // 1. PNG (640x480)
        let mut png = Vec::new();
        png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
        png.extend_from_slice(&13u32.to_be_bytes());
        png.extend_from_slice(b"IHDR");
        png.extend_from_slice(&640u32.to_be_bytes());
        png.extend_from_slice(&480u32.to_be_bytes());
        assert_eq!(parse_image_dimensions(&png), Some((640, 480)));

        // 2. GIF89a (320x200)
        let mut gif = Vec::new();
        gif.extend_from_slice(b"GIF89a");
        gif.extend_from_slice(&320u16.to_le_bytes());
        gif.extend_from_slice(&200u16.to_le_bytes());
        assert_eq!(parse_image_dimensions(&gif), Some((320, 200)));

        // 3. JPEG with APP0 segment followed by SOF0 (1280x720)
        let mut jpg = vec![0xFF, 0xD8];
        // APP0 marker + length 6 (2 len + 4 payload)
        jpg.extend_from_slice(&[0xFF, 0xE0, 0x00, 0x06, b'J', b'F', b'I', b'F']);
        // SOF0 marker (0xC0) + length 11 + precision 8 + height 720 + width 1280
        jpg.extend_from_slice(&[0xFF, 0xC0, 0x00, 0x0B, 0x08]);
        jpg.extend_from_slice(&720u16.to_be_bytes());
        jpg.extend_from_slice(&1280u16.to_be_bytes());
        jpg.extend_from_slice(&[0x03, 0x01, 0x11, 0x00]);
        assert_eq!(parse_image_dimensions(&jpg), Some((1280, 720)));

        // 4. WebP VP8 (lossy, 800x600)
        let mut vp8 = vec![0u8; 30];
        vp8[0..4].copy_from_slice(b"RIFF");
        vp8[8..12].copy_from_slice(b"WEBP");
        vp8[12..16].copy_from_slice(b"VP8 ");
        vp8[23..26].copy_from_slice(&[0x9D, 0x01, 0x2A]);
        vp8[26..28].copy_from_slice(&800u16.to_le_bytes());
        vp8[28..30].copy_from_slice(&600u16.to_le_bytes());
        assert_eq!(parse_image_dimensions(&vp8), Some((800, 600)));

        // 5. WebP VP8L (lossless, 1024x512 -> stored as (w-1) | ((h-1) << 14))
        let mut vp8l = vec![0u8; 25];
        vp8l[0..4].copy_from_slice(b"RIFF");
        vp8l[8..12].copy_from_slice(b"WEBP");
        vp8l[12..16].copy_from_slice(b"VP8L");
        vp8l[20] = 0x2F;
        let packed: u32 = (1024 - 1) | ((512 - 1) << 14);
        vp8l[21..25].copy_from_slice(&packed.to_le_bytes());
        assert_eq!(parse_image_dimensions(&vp8l), Some((1024, 512)));

        // 6. WebP VP8X (extended, 1920x1080 -> 24-bit LE minus 1)
        let mut vp8x = vec![0u8; 30];
        vp8x[0..4].copy_from_slice(b"RIFF");
        vp8x[8..12].copy_from_slice(b"WEBP");
        vp8x[12..16].copy_from_slice(b"VP8X");
        let w_m1: u32 = 1920 - 1;
        let h_m1: u32 = 1080 - 1;
        vp8x[24..27].copy_from_slice(&w_m1.to_le_bytes()[..3]);
        vp8x[27..30].copy_from_slice(&h_m1.to_le_bytes()[..3]);
        assert_eq!(parse_image_dimensions(&vp8x), Some((1920, 1080)));

        // 7. Truncated / invalid payloads return None safely
        assert_eq!(parse_image_dimensions(b""), None);
        assert_eq!(parse_image_dimensions(b"\x89PNG\r\n\x1a\n"), None);
        assert_eq!(
            parse_image_dimensions(&[0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x02]),
            None
        );
    }

    #[test]
    fn compute_index_coverage_pct_is_real_and_zero_when_empty() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(compute_index_coverage_pct(dir.path(), None), 0.0);

        let empty_status = BrainStatus {
            schema: 1,
            home: dir.path().display().to_string(),
            db_path: dir.path().join("brain.db").display().to_string(),
            db_size_bytes: 0,
            indexed_docs: 0,
            persona_count: 0,
            role_count: 0,
            decision_count: 0,
            journal_count: 0,
            thread_count: 0,
            memory_count: 0,
            kb_count: 0,
            contact_count: 0,
            channel_count: 0,
        };
        assert_eq!(
            compute_index_coverage_pct(dir.path(), Some(&empty_status)),
            0.0
        );

        let partial = BrainStatus {
            indexed_docs: 3,
            persona_count: 3,
            memory_count: 1,
            ..empty_status
        };
        assert_eq!(compute_index_coverage_pct(dir.path(), Some(&partial)), 75.0);
    }

    #[test]
    fn read_network_status_json_defaults_and_parses_phases() {
        let dir = tempfile::tempdir().unwrap();

        // Missing file -> online default
        let missing = read_network_status_json(dir.path(), "");
        assert_eq!(missing["phase"], "online");
        assert_eq!(missing["since_ms"], 0);
        assert_eq!(missing["updated_at_ms"], 0);
        assert!(missing["reason"].is_null());
        assert_eq!(missing["offline_count"], 0);
        assert!(missing["last_recovery_at_ms"].is_null());

        // Malformed JSON -> online default
        let daemon_dir = dir.path().join("daemon");
        std::fs::create_dir_all(&daemon_dir).unwrap();
        let status_file = daemon_dir.join("network-status.json");
        std::fs::write(&status_file, "{not-valid-json").unwrap();
        let invalid = read_network_status_json(dir.path(), "");
        assert_eq!(invalid["phase"], "online");

        // Valid offline_hibernating payload
        std::fs::write(
            &status_file,
            r#"{
                "schema": 1,
                "phase": "offline_hibernating",
                "since_ms": 1797476700000,
                "updated_at_ms": 1797476715000,
                "reason": "dns_probe_failed",
                "offline_count": 3,
                "last_recovery_at_ms": 1797476600000
            }"#,
        )
        .unwrap();
        let offline = read_network_status_json(dir.path(), "");
        assert_eq!(offline["schema"], 1);
        assert_eq!(offline["phase"], "offline_hibernating");
        assert_eq!(offline["since_ms"], 1797476700000i64);
        assert_eq!(offline["updated_at_ms"], 1797476715000i64);
        assert_eq!(offline["reason"], "dns_probe_failed");
        assert_eq!(offline["offline_count"], 3);
        assert_eq!(offline["last_recovery_at_ms"], 1797476600000i64);
    }

    #[test]
    fn incomplete_utf8_tail_len_protects_multibyte_cjk_and_emoji_boundaries() {
        assert_eq!(incomplete_utf8_tail_len(b""), 0);
        assert_eq!(incomplete_utf8_tail_len(b"hello world"), 0);

        // 3-byte CJK character '中' = [0xE4, 0xB8, 0xAD]
        let cjk = "abc中".as_bytes();
        assert_eq!(incomplete_utf8_tail_len(cjk), 0);
        assert_eq!(incomplete_utf8_tail_len(&cjk[..cjk.len() - 1]), 2);
        assert_eq!(incomplete_utf8_tail_len(&cjk[..cjk.len() - 2]), 1);

        // 4-byte emoji '🚀' = [0xF0, 0x9F, 0x9A, 0x80]
        let emoji = "x🚀".as_bytes();
        assert_eq!(incomplete_utf8_tail_len(emoji), 0);
        assert_eq!(incomplete_utf8_tail_len(&emoji[..emoji.len() - 1]), 3);
        assert_eq!(incomplete_utf8_tail_len(&emoji[..emoji.len() - 2]), 2);
        assert_eq!(incomplete_utf8_tail_len(&emoji[..emoji.len() - 3]), 1);
    }
}
