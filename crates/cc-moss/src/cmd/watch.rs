//! `cc-moss watch`: lightweight durable watchdog CLI primitive.
//!
//! Subcommands:
//! - `register <id>`: create or re-register a watchdog with fencing `epoch`
//! - `heartbeat <id>`: report probe verdict, enforce fencing token, run 3-strike
//!   circuit breaker & quiet-watchdog alert gate
//! - `status [<id>]`: inspect live watchdog status (`age_secs`, `deadline_secs`, `is_overdue`)
//! - `handoff <id> --to <slot>`: atomically transfer ownership & bump `epoch`
//! - `pause <id>` / `resume <id> [--reset-breaker]` / `complete <id>` / `remove <id>`

use std::path::Path;

use anyhow::{bail, Result};
use clap::ValueEnum;
use moss_core::debug::short_host_label;
use moss_core::event::SLOT_ID_ENV;
use moss_core::proc;
use moss_core::registry::Registry;
use moss_core::slot::{now_ms, Slot};
use moss_core::store_dir;
use moss_core::watchdog::{
    self, HeartbeatInput, RegisterInput, WatchdogMode, WatchdogRecord, WatchdogStatus,
    WatchdogVerdict, DEFAULT_COOLDOWN_SECS,
};
use serde::Serialize;
use serde_json::json;

pub const JSON_SCHEMA: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum WatchModeArg {
    Fleet,
    Supervisor,
    Audit,
}

impl From<WatchModeArg> for WatchdogMode {
    fn from(arg: WatchModeArg) -> Self {
        match arg {
            WatchModeArg::Fleet => WatchdogMode::Fleet,
            WatchModeArg::Supervisor => WatchdogMode::Supervisor,
            WatchModeArg::Audit => WatchdogMode::Audit,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum WatchVerdictArg {
    Ok,
    Warn,
    Fail,
    Recovered,
}

impl From<WatchVerdictArg> for WatchdogVerdict {
    fn from(arg: WatchVerdictArg) -> Self {
        match arg {
            WatchVerdictArg::Ok => WatchdogVerdict::Ok,
            WatchVerdictArg::Warn => WatchdogVerdict::Warn,
            WatchVerdictArg::Fail => WatchdogVerdict::Fail,
            WatchVerdictArg::Recovered => WatchdogVerdict::Recovered,
        }
    }
}

pub enum WatchAction {
    Register {
        id: String,
        mode: WatchModeArg,
        interval: String,
        grace: f64,
        max_strikes: u32,
        slot: Option<String>,
        probe: Option<String>,
        note: Option<String>,
        json: bool,
    },
    Heartbeat {
        id: String,
        verdict: WatchVerdictArg,
        summary: Option<String>,
        fingerprint: Option<String>,
        cooldown: Option<String>,
        epoch: Option<u64>,
        json: bool,
    },
    Status {
        id: Option<String>,
        slot: Option<String>,
        all: bool,
        json: bool,
    },
    Handoff {
        id: String,
        to: String,
        json: bool,
    },
    Pause {
        id: String,
        json: bool,
    },
    Resume {
        id: String,
        reset_breaker: bool,
        json: bool,
    },
    Complete {
        id: String,
        summary: Option<String>,
        json: bool,
    },
    Remove {
        id: String,
        json: bool,
    },
}

/// Live enriched view of a [`WatchdogRecord`] returned by `cc-moss watch status`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WatchdogStatusView {
    #[serde(flatten)]
    pub record: WatchdogRecord,
    pub age_secs: i64,
    pub deadline_secs: u64,
    pub is_overdue: bool,
}

impl WatchdogStatusView {
    pub fn from_record(record: WatchdogRecord, now_ms: i64) -> Self {
        let age_secs = record.age_secs(now_ms);
        let deadline_secs = record.deadline_secs();
        let is_overdue = record.is_overdue(now_ms);
        Self {
            record,
            age_secs,
            deadline_secs,
            is_overdue,
        }
    }
}

pub fn run(action: WatchAction) -> Result<()> {
    let state = store_dir::state_dir();
    match action {
        WatchAction::Register {
            id,
            mode,
            interval,
            grace,
            max_strikes,
            slot,
            probe,
            note,
            json,
        } => cmd_register(
            &state,
            id,
            mode.into(),
            &interval,
            grace,
            max_strikes,
            slot,
            probe,
            note,
            json,
        ),
        WatchAction::Heartbeat {
            id,
            verdict,
            summary,
            fingerprint,
            cooldown,
            epoch,
            json,
        } => cmd_heartbeat(
            &state,
            &id,
            verdict.into(),
            summary,
            fingerprint,
            cooldown.as_deref(),
            epoch,
            json,
        ),
        WatchAction::Status {
            id,
            slot,
            all,
            json,
        } => cmd_status(&state, id.as_deref(), slot.as_deref(), all, json),
        WatchAction::Handoff { id, to, json } => cmd_handoff(&state, &id, &to, json),
        WatchAction::Pause { id, json } => cmd_pause(&state, &id, json),
        WatchAction::Resume {
            id,
            reset_breaker,
            json,
        } => cmd_resume(&state, &id, reset_breaker, json),
        WatchAction::Complete { id, summary, json } => cmd_complete(&state, &id, summary, json),
        WatchAction::Remove { id, json } => cmd_remove(&state, &id, json),
    }
}

fn load_slots_best_effort(state_dir: &Path) -> Vec<Slot> {
    let db_path = state_dir.join("registry.db");
    if !db_path.exists() {
        return Vec::new();
    }
    Registry::open_read_only(&db_path)
        .and_then(|reg| reg.slots())
        .unwrap_or_default()
}

fn resolve_explicit_slot(slots: &[Slot], target: &str) -> (Option<String>, Option<String>) {
    let trimmed = target.trim();
    if trimmed.is_empty() {
        return (None, None);
    }
    if let Ok(slot) = super::resolve(slots, trimmed) {
        let name = slot
            .name
            .clone()
            .filter(|n| !n.is_empty())
            .or_else(|| Some(trimmed.to_string()));
        return (Some(slot.slot_id.clone()), name);
    }
    (None, Some(trimmed.to_string()))
}

fn detect_current_slot(slots: &[Slot]) -> (Option<String>, Option<String>) {
    if !slots.is_empty() {
        let probe = super::whoami::probe_current_process();
        if let Some((slot, _)) = super::whoami::resolve_self(slots, &probe, proc::is_alive) {
            let name = slot
                .name
                .clone()
                .filter(|n| !n.is_empty())
                .or_else(|| Some(slot.slot_id.clone()));
            return (Some(slot.slot_id.clone()), name);
        }
    }

    if let Some(env_id) = std::env::var(SLOT_ID_ENV)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
    {
        if let Some(slot) = slots.iter().find(|s| s.slot_id == env_id) {
            let name = slot
                .name
                .clone()
                .filter(|n| !n.is_empty())
                .or_else(|| Some(slot.slot_id.clone()));
            return (Some(slot.slot_id.clone()), name);
        }
        let env_name = std::env::var("CC_MOSS_SESSION_NAME")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        return (Some(env_id), env_name);
    }

    (None, None)
}

#[allow(clippy::too_many_arguments)]
fn cmd_register(
    state_dir: &Path,
    id: String,
    mode: WatchdogMode,
    interval: &str,
    grace: f64,
    max_strikes: u32,
    slot: Option<String>,
    probe: Option<String>,
    note: Option<String>,
    as_json: bool,
) -> Result<()> {
    let interval_secs = watchdog::parse_duration_secs(interval)?;
    let slots = load_slots_best_effort(state_dir);
    let (slot_id, slot_name) = match slot.as_deref() {
        Some(explicit) => resolve_explicit_slot(&slots, explicit),
        None => detect_current_slot(&slots),
    };
    let cwd = std::env::current_dir()
        .ok()
        .map(|p| p.to_string_lossy().into_owned());
    let holder_host = short_host_label();

    let rec = watchdog::register(
        state_dir,
        RegisterInput {
            id,
            mode,
            slot_id,
            slot_name,
            cwd,
            probe_cmd: probe,
            interval_secs,
            grace_multiplier: grace,
            max_strikes,
            holder_host,
            notes: note,
            now_ms: now_ms(),
        },
    )?;

    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "schema": JSON_SCHEMA,
                "watchdog": rec,
            }))?
        );
    } else {
        let slot_label = rec
            .slot_name
            .as_deref()
            .or(rec.slot_id.as_deref())
            .unwrap_or("-");
        println!(
            "{}",
            tr!(
                format!(
                    "Registered watchdog `{}` (mode={}, epoch={}, interval={}s, deadline={}s, max_strikes={}, slot={}).",
                    rec.id,
                    rec.mode,
                    rec.epoch,
                    rec.interval_secs,
                    rec.deadline_secs(),
                    rec.max_strikes,
                    slot_label
                ),
                format!(
                    "已登记看门狗 `{}`（模式={}，epoch={}，周期={}s，超时阈值={}s，熔断阈值={}，会话={}）。",
                    rec.id,
                    rec.mode,
                    rec.epoch,
                    rec.interval_secs,
                    rec.deadline_secs(),
                    rec.max_strikes,
                    slot_label
                )
            )
        );
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn cmd_heartbeat(
    state_dir: &Path,
    id: &str,
    verdict: WatchdogVerdict,
    summary: Option<String>,
    fingerprint: Option<String>,
    cooldown: Option<&str>,
    epoch: Option<u64>,
    as_json: bool,
) -> Result<()> {
    let cooldown_secs = cooldown
        .map(watchdog::parse_duration_secs)
        .transpose()?
        .unwrap_or(DEFAULT_COOLDOWN_SECS);
    let outcome = watchdog::heartbeat(
        state_dir,
        id,
        HeartbeatInput {
            verdict,
            summary,
            fingerprint,
            cooldown_secs,
            expected_epoch: epoch,
            now_ms: now_ms(),
        },
    )?;

    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "schema": JSON_SCHEMA,
                "watchdog": outcome.record,
                "should_alert": outcome.should_alert,
                "suppress_reason": outcome.suppress_reason,
                "circuit_tripped": outcome.circuit_tripped,
                "allow_self_heal": outcome.allow_self_heal,
            }))?
        );
    } else {
        let rec = &outcome.record;
        let alert_note = if outcome.circuit_tripped {
            tr!("ALERT (circuit tripped!)", "告警（已触发熔断！）").to_string()
        } else if outcome.should_alert {
            tr!("ALERT", "告警").to_string()
        } else {
            let reason = outcome.suppress_reason.as_deref().unwrap_or("suppressed");
            tr!(format!("silent ({reason})"), format!("静默（{reason}）"))
        };
        println!(
            "{}",
            tr!(
                format!(
                    "Heartbeat `{}`: verdict={} status={} epoch={} strikes={}/{} alert={} self_heal={}",
                    rec.id,
                    verdict,
                    rec.status,
                    rec.epoch,
                    rec.consecutive_failures,
                    rec.max_strikes,
                    alert_note,
                    outcome.allow_self_heal
                ),
                format!(
                    "心跳 `{}`：判定={} 状态={} epoch={} 连续失败={}/{} 通知={} 允许自愈={}",
                    rec.id,
                    verdict,
                    rec.status,
                    rec.epoch,
                    rec.consecutive_failures,
                    rec.max_strikes,
                    alert_note,
                    outcome.allow_self_heal
                )
            )
        );
    }
    Ok(())
}

fn filter_watchdogs(
    records: Vec<WatchdogRecord>,
    slot_filter: Option<(&str, Option<&str>)>,
    include_completed: bool,
) -> Vec<WatchdogRecord> {
    records
        .into_iter()
        .filter(|rec| include_completed || rec.status != WatchdogStatus::Completed)
        .filter(|rec| match slot_filter {
            None => true,
            Some((raw, resolved_id)) => {
                rec.slot_name.as_deref() == Some(raw)
                    || rec.slot_id.as_deref() == Some(raw)
                    || (resolved_id.is_some() && rec.slot_id.as_deref() == resolved_id)
            }
        })
        .collect()
}

fn cmd_status(
    state_dir: &Path,
    id: Option<&str>,
    slot: Option<&str>,
    all: bool,
    as_json: bool,
) -> Result<()> {
    let now = now_ms();
    if let Some(target_id) = id {
        let valid = watchdog::validate_id(target_id)?;
        let Some(rec) = watchdog::get(state_dir, valid)? else {
            bail!("watchdog `{valid}` not found");
        };
        let view = WatchdogStatusView::from_record(rec, now);
        if as_json {
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "schema": JSON_SCHEMA,
                    "count": 1,
                    "watchdog": view,
                    "watchdogs": [&view],
                }))?
            );
        } else {
            print_single_status(&view);
        }
        return Ok(());
    }

    let records = watchdog::list(state_dir)?;
    let slots = if slot.is_some() {
        load_slots_best_effort(state_dir)
    } else {
        Vec::new()
    };
    let resolved_filter_id = slot.and_then(|s| resolve_explicit_slot(&slots, s).0);
    let slot_filter = slot.map(|raw| (raw.trim(), resolved_filter_id.as_deref()));

    let views: Vec<WatchdogStatusView> = filter_watchdogs(records, slot_filter, all)
        .into_iter()
        .map(|rec| WatchdogStatusView::from_record(rec, now))
        .collect();

    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "schema": JSON_SCHEMA,
                "count": views.len(),
                "watchdogs": views,
            }))?
        );
    } else if views.is_empty() {
        println!(
            "{}",
            tr!(
                "No watchdogs registered (use `--all` to include completed ones).",
                "当前没有活跃的看门狗（加 `--all` 可查看已完成记录）。"
            )
        );
    } else {
        for v in &views {
            let rec = &v.record;
            let slot_label = rec
                .slot_name
                .as_deref()
                .or(rec.slot_id.as_deref())
                .unwrap_or("-");
            let verdict = rec.last_verdict.map(|x| x.as_str()).unwrap_or("-");
            let overdue = if v.is_overdue { " OVERDUE" } else { "" };
            println!(
                "{}  status={}{}  mode={}  epoch={}  age={}s/{}s  verdict={}  strikes={}/{}  slot={}",
                super::pad(&rec.id, 20),
                rec.status,
                overdue,
                rec.mode,
                rec.epoch,
                v.age_secs,
                v.deadline_secs,
                verdict,
                rec.consecutive_failures,
                rec.max_strikes,
                slot_label
            );
        }
    }
    Ok(())
}

fn print_single_status(v: &WatchdogStatusView) {
    let rec = &v.record;
    let slot_label = rec
        .slot_name
        .as_deref()
        .or(rec.slot_id.as_deref())
        .unwrap_or("-");
    println!("Watchdog: {}", rec.id);
    println!("  status:      {}", rec.status);
    println!("  mode:        {}", rec.mode);
    println!("  epoch:       {}", rec.epoch);
    println!("  slot:        {slot_label}");
    println!("  host:        {}", rec.holder_host);
    println!(
        "  heartbeat:   age={}s / deadline={}s (interval={}s, grace={:.1}x, overdue={})",
        v.age_secs, v.deadline_secs, rec.interval_secs, rec.grace_multiplier, v.is_overdue
    );
    println!(
        "  verdict:     {} (strikes {}/{})",
        rec.last_verdict.map(|x| x.as_str()).unwrap_or("-"),
        rec.consecutive_failures,
        rec.max_strikes
    );
    if let Some(summary) = &rec.last_summary {
        println!("  summary:     {summary}");
    }
    if let Some(probe) = &rec.probe_cmd {
        println!("  probe_cmd:   {probe}");
    }
    if let Some(notes) = &rec.notes {
        println!("  notes:       {notes}");
    }
}

fn cmd_handoff(state_dir: &Path, id: &str, to: &str, as_json: bool) -> Result<()> {
    let slots = load_slots_best_effort(state_dir);
    let (slot_id, resolved_name) = resolve_explicit_slot(&slots, to);
    let new_slot_name = resolved_name.unwrap_or_else(|| to.trim().to_string());
    let rec = watchdog::handoff(state_dir, id, new_slot_name, slot_id, now_ms())?;

    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "schema": JSON_SCHEMA,
                "watchdog": rec,
            }))?
        );
    } else {
        println!(
            "{}",
            tr!(
                format!(
                    "Handed off watchdog `{}` to `{}` (epoch={}).",
                    rec.id,
                    rec.slot_name.as_deref().unwrap_or("-"),
                    rec.epoch
                ),
                format!(
                    "已将看门狗 `{}` 交接给 `{}`（epoch={}）。",
                    rec.id,
                    rec.slot_name.as_deref().unwrap_or("-"),
                    rec.epoch
                )
            )
        );
    }
    Ok(())
}

fn cmd_pause(state_dir: &Path, id: &str, as_json: bool) -> Result<()> {
    let rec = watchdog::pause(state_dir, id, now_ms())?;
    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "schema": JSON_SCHEMA,
                "watchdog": rec,
            }))?
        );
    } else {
        println!(
            "{}",
            tr!(
                format!("Paused watchdog `{}` (epoch={}).", rec.id, rec.epoch),
                format!("已暂停看门狗 `{}`（epoch={}）。", rec.id, rec.epoch)
            )
        );
    }
    Ok(())
}

fn cmd_resume(state_dir: &Path, id: &str, reset_breaker: bool, as_json: bool) -> Result<()> {
    let rec = watchdog::resume(state_dir, id, reset_breaker, now_ms())?;
    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "schema": JSON_SCHEMA,
                "watchdog": rec,
            }))?
        );
    } else {
        println!(
            "{}",
            tr!(
                format!(
                    "Resumed watchdog `{}` (status={}, epoch={}).",
                    rec.id, rec.status, rec.epoch
                ),
                format!(
                    "已恢复看门狗 `{}`（状态={}，epoch={}）。",
                    rec.id, rec.status, rec.epoch
                )
            )
        );
    }
    Ok(())
}

fn cmd_complete(state_dir: &Path, id: &str, summary: Option<String>, as_json: bool) -> Result<()> {
    let rec = watchdog::complete(state_dir, id, summary, now_ms())?;
    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "schema": JSON_SCHEMA,
                "watchdog": rec,
            }))?
        );
    } else {
        println!(
            "{}",
            tr!(
                format!("Completed watchdog `{}`.", rec.id),
                format!("已将看门狗 `{}` 标记为完成。", rec.id)
            )
        );
    }
    Ok(())
}

fn cmd_remove(state_dir: &Path, id: &str, as_json: bool) -> Result<()> {
    let removed = watchdog::remove(state_dir, id)?;
    if !removed {
        bail!("watchdog `{id}` not found");
    }
    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "schema": JSON_SCHEMA,
                "id": id,
                "removed": true,
            }))?
        );
    } else {
        println!(
            "{}",
            tr!(
                format!("Removed watchdog `{id}`."),
                format!("已移除看门狗 `{id}`。")
            )
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_record(id: &str, slot: Option<&str>, status: WatchdogStatus) -> WatchdogRecord {
        WatchdogRecord {
            id: id.into(),
            mode: WatchdogMode::Fleet,
            slot_id: slot.map(|s| format!("id-{s}")),
            slot_name: slot.map(String::from),
            cwd: Some("/tmp/demo".into()),
            probe_cmd: None,
            interval_secs: 60,
            grace_multiplier: 2.5,
            max_strikes: 3,
            status,
            epoch: 1,
            holder_host: "demo-host".into(),
            last_heartbeat_ms: Some(1_700_000_000_000),
            last_verdict: Some(WatchdogVerdict::Ok),
            last_summary: None,
            consecutive_failures: 0,
            last_alert_fingerprint: None,
            last_alert_ms: None,
            deadman_alerted_at_ms: None,
            created_at_ms: 1_700_000_000_000,
            updated_at_ms: 1_700_000_000_000,
            notes: None,
        }
    }

    #[test]
    fn status_view_computes_live_age_deadline_and_overdue() {
        let active = sample_record("fleet-soak", Some("demo-slot"), WatchdogStatus::Active);
        let fresh = WatchdogStatusView::from_record(active.clone(), 1_700_000_100_000);
        assert_eq!(fresh.age_secs, 100);
        assert_eq!(fresh.deadline_secs, 150);
        assert!(!fresh.is_overdue);

        let overdue = WatchdogStatusView::from_record(active, 1_700_000_200_000);
        assert_eq!(overdue.age_secs, 200);
        assert_eq!(overdue.deadline_secs, 150);
        assert!(overdue.is_overdue);

        let paused = sample_record("paused-watch", Some("demo-slot"), WatchdogStatus::Paused);
        let paused_view = WatchdogStatusView::from_record(paused, 1_700_000_900_000);
        assert!(!paused_view.is_overdue);
    }

    #[test]
    fn filter_watchdogs_hides_completed_by_default_and_matches_slot() {
        let recs = vec![
            sample_record("w-active", Some("slot-a"), WatchdogStatus::Active),
            sample_record("w-done", Some("slot-a"), WatchdogStatus::Completed),
            sample_record("w-other", Some("slot-b"), WatchdogStatus::Stale),
        ];

        let default_list = filter_watchdogs(recs.clone(), None, false);
        assert_eq!(default_list.len(), 2);
        assert!(default_list.iter().all(|r| r.id != "w-done"));

        let all_list = filter_watchdogs(recs.clone(), None, true);
        assert_eq!(all_list.len(), 3);

        let slot_a = filter_watchdogs(recs.clone(), Some(("slot-a", None)), false);
        assert_eq!(slot_a.len(), 1);
        assert_eq!(slot_a[0].id, "w-active");

        let slot_a_all = filter_watchdogs(recs, Some(("id-slot-a", None)), true);
        assert_eq!(slot_a_all.len(), 2);
    }
}
