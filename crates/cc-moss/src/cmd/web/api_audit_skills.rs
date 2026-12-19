//! Page 05 (Strictly Read-Only Audit Log, Board & Sanitized Export) and
//! Page 06 (Unified Machine-Wide Skills Scanner & Built-in Sync — ZERO approval writes).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, UNIX_EPOCH};

use moss_core::brain::scope::parse_frontmatter;
use moss_core::moss::act::{
    append_audit, audit_path, read_audit_entries, rotated_audit_path, AuditEntry,
};
use moss_core::moss::evolution;
use moss_core::moss::{chat, inbox};
use moss_core::skills_user::{
    self, lint_skill, list_pending_proposals, list_skills, quarantine_dir, read_skill, scan_skill,
    scan_skill_with_mode, snapshots_dir, GuardVerdict, ScanMode, SkillProposal, SKILL_MAX_BYTES,
};
use moss_core::slack::step_up::StepUpStore;
use moss_core::slot::{now_ms, rfc3339};
use moss_core::store_dir;
use moss_core::todos::TodoStore;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::cmd::setup::SetupAgent;
use crate::cmd::skills::{self as global_skills, SkillState};

use super::api_overview_todos::{enqueue_web_console_dispatch, resolve_bot_display_name};
use super::auth::{scrub_json_value, scrub_secrets};
use super::{read_regular_text_no_follow, url_query_param, WebContext, WebResponse};

// ---------------------------------------------------------------- 05 Audit (Read-Only)

struct NormalizedAuditRow {
    id: String,
    at: String,
    at_ms: i64,
    actor: String,
    actor_type: String,
    plane: String,
    severity: String,
    category: String,
    category_label: String,
    action: String,
    target: String,
    result: String,
    result_label: String,
    step_up_remaining_sec: Option<i64>,
    channel: String,
    slot: String,
    explanation: String,
    kv: Vec<(String, String)>,
    raw: Value,
}

impl NormalizedAuditRow {
    fn to_json(&self) -> Value {
        let kv: Vec<Value> = self
            .kv
            .iter()
            .map(|(k, v)| json!({ "k": k, "v": v }))
            .collect();
        json!({
            "id": self.id,
            "at": self.at,
            "actor": self.actor,
            "actor_type": self.actor_type,
            "plane": self.plane,
            "severity": self.severity,
            "category": self.category,
            "category_label": self.category_label,
            "action": self.action,
            "target": self.target,
            "result": self.result,
            "result_label": self.result_label,
            "step_up_remaining_sec": self.step_up_remaining_sec,
            "channel": self.channel,
            "slot": self.slot,
            "explanation": self.explanation,
            "kv": kv,
            "raw": self.raw,
        })
    }
}

/// Shared canonical row ID builders keeping `/api/v1/overview` `recent_audit`
/// and `/api/v1/audit` strictly aligned.
pub(crate) fn step_up_audit_row_id(req_id: &str) -> String {
    format!("stepup-{req_id}")
}

pub(crate) fn proposal_audit_row_id(prop_id: &str) -> String {
    format!("proposal-{prop_id}")
}

pub(crate) fn audit_entry_row_id(entry_id: Option<&str>, idx: usize) -> String {
    entry_id
        .map(str::to_string)
        .unwrap_or_else(|| format!("aud-{}", idx + 1))
}

fn collect_audit_rows(ctx: &WebContext) -> (Vec<NormalizedAuditRow>, usize) {
    let now = now_ms();
    let home = ctx.moss_home();
    let tok = ctx.current_token_snapshot();
    let bot_name = resolve_bot_display_name(&ctx.state_dir, &home, None);
    let brain_actor = bot_name;
    let mut rows = Vec::new();

    // 1. Live pending Step-Up requests (read-only view — zero web approval actions).
    let pending_step_ups = StepUpStore::list_pending(&ctx.state_dir, now).unwrap_or_default();
    let step_up_pending_count = pending_step_ups.len();
    for req in pending_step_ups {
        let rem = (req.expires_at_ms - now).max(0) / 1000;
        let summary = scrub_secrets(&req.action_summary, &tok);
        let mut raw = serde_json::to_value(&req).unwrap_or_else(|_| json!({}));
        scrub_json_value(&mut raw, &tok);
        rows.push(NormalizedAuditRow {
            id: step_up_audit_row_id(&req.id),
            at: format_audit_ts(&rfc3339(req.created_at_ms)),
            at_ms: req.created_at_ms,
            actor: brain_actor.clone(),
            actor_type: "主对话".to_string(),
            plane: "Plane A".to_string(),
            severity: "high".to_string(),
            category: "security".to_string(),
            category_label: "Step-Up 拦截".to_string(),
            action: summary.clone(),
            target: req.action_kind.as_str().to_string(),
            result: "slack_pending".to_string(),
            result_label: "Slack 待批".to_string(),
            step_up_remaining_sec: Some(rem),
            channel: req
                .origin_channel
                .clone()
                .unwrap_or_else(|| "Owner DM".to_string()),
            slot: "main".to_string(),
            explanation: format!(
                "{} 已转推 Slack Owner 进行 Step-Up 批复（仅在 Slack 审批，剩余 {rem} 秒）。",
                req.action_kind.label_zh()
            ),
            kv: vec![
                (
                    "动作类型".to_string(),
                    req.action_kind.label_zh().to_string(),
                ),
                ("剩余时间".to_string(), format!("{rem}s")),
                ("审批通道".to_string(), "Slack Owner DM".to_string()),
            ],
            raw,
        });
    }

    // 2. Live pending skill proposals (read-only view).
    let pending_proposals = list_pending_proposals(&home).unwrap_or_default();
    for prop in pending_proposals {
        let mut raw = json!({
            "schema": prop.schema,
            "id": prop.id,
            "skill_name": prop.skill_name,
            "status": "pending",
            "created_at": prop.created_at,
        });
        scrub_json_value(&mut raw, &tok);
        rows.push(NormalizedAuditRow {
            id: proposal_audit_row_id(&prop.id),
            at: format_audit_ts(&prop.created_at),
            at_ms: parse_iso_ms(&prop.created_at).unwrap_or(now),
            actor: brain_actor.clone(),
            actor_type: "主对话".to_string(),
            plane: "Plane A".to_string(),
            severity: "warn".to_string(),
            category: "security".to_string(),
            category_label: "技能提案".to_string(),
            action: format!("自学习技能提案待审批：{}", prop.skill_name),
            target: format!("skills-user/.proposals/{}", prop.id),
            result: "slack_pending".to_string(),
            result_label: "Slack 待批".to_string(),
            step_up_remaining_sec: None,
            channel: "Owner DM".to_string(),
            slot: "main".to_string(),
            explanation: "新技能提案需由 Owner 在 Slack 中批复后才会写入生效目录。".to_string(),
            kv: vec![
                ("技能名".to_string(), prop.skill_name.clone()),
                ("摘要".to_string(), scrub_secrets(&prop.summary, &tok)),
            ],
            raw,
        });
    }

    // 3. Structured entries from `<state>/audit.jsonl` (+ `.1`).
    let entries = read_audit_entries(&ctx.state_dir, 500);
    for (idx, entry) in entries.into_iter().enumerate() {
        rows.push(normalize_audit_entry(idx, &entry, &tok, now, &brain_actor));
    }

    (rows, step_up_pending_count)
}

fn normalize_audit_entry(
    idx: usize,
    entry: &AuditEntry,
    web_token: &str,
    fallback_ms: i64,
    brain_actor: &str,
) -> NormalizedAuditRow {
    let act = entry.action.as_deref().unwrap_or("event");
    let act_lower = act.to_ascii_lowercase();
    let msg_clean = scrub_secrets(&entry.message, web_token);
    let args_joined = scrub_secrets(&entry.args.join(" "), web_token);

    let (plane, actor, actor_type) = if entry.by.contains("worker") || entry.by.contains("channel")
    {
        ("Plane B", "群聊会话", "群聊")
    } else if entry.by.contains("patrol")
        || entry.by.contains("daemon")
        || entry.by.contains("cron")
    {
        ("Daemon", "定时巡检", "守护进程")
    } else if entry.by == "web-console" {
        ("Daemon", "Web 控制台", "控制台")
    } else if matches!(
        act_lower.as_str(),
        "new" | "send" | "restore" | "restart" | "end"
    ) {
        ("Plane C", "工作会话", "会话")
    } else {
        ("Plane A", brain_actor, "主对话")
    };

    let result = match entry.outcome.to_ascii_lowercase().as_str() {
        "refused" | "denied" | "blocked" | "failed" => "denied",
        "pending" | "slack_pending" => "slack_pending",
        _ => "allowed",
    };
    let result_label = match result {
        "denied" => "已拦截",
        "slack_pending" => "Slack 待批",
        _ => "已放行",
    };

    let (category, category_label) = if act_lower.contains("isolat")
        || act_lower.contains("scope")
        || msg_clean.contains("隔离")
        || plane == "Plane B" && result == "denied"
    {
        ("isolation", "越界阻断")
    } else if act_lower.contains("patrol")
        || act_lower.contains("archive")
        || act_lower.contains("cron")
    {
        ("patrol", "后台巡检")
    } else if act_lower.contains("deliver")
        || act_lower.contains("outbox")
        || act_lower.contains("upload")
    {
        ("delivery", "成品投递")
    } else if act_lower.contains("reveal")
        || act_lower.contains("rotate")
        || act_lower.contains("step_up")
        || act_lower.contains("guard")
        || act_lower.contains("grant")
        || result == "denied"
    {
        ("security", "安全审计")
    } else {
        ("delivery", "控制面记录")
    };

    let severity =
        if result == "denied" || act_lower.contains("rotate") || act_lower.contains("reveal") {
            "high"
        } else if result == "slack_pending" {
            "warn"
        } else {
            "info"
        };

    let action_title = if !msg_clean.is_empty() {
        msg_clean.clone()
    } else {
        scrub_secrets(act, web_token)
    };
    let target = if !args_joined.is_empty() {
        args_joined
    } else {
        scrub_secrets(act, web_token)
    };

    let mut raw = serde_json::to_value(entry).unwrap_or_else(|_| json!({}));
    scrub_json_value(&mut raw, web_token);

    let mut kv = vec![
        ("动作".to_string(), scrub_secrets(act, web_token)),
        ("结果".to_string(), scrub_secrets(&entry.outcome, web_token)),
    ];
    if let Some(ref mode) = entry.mode {
        kv.push(("模式".to_string(), scrub_secrets(mode, web_token)));
    }
    if let Some(ref because) = entry.because {
        kv.push(("依据".to_string(), scrub_secrets(because, web_token)));
    }

    NormalizedAuditRow {
        id: audit_entry_row_id(entry.id.as_deref(), idx),
        at: format_audit_ts(&entry.at),
        at_ms: parse_iso_ms(&entry.at).unwrap_or(fallback_ms),
        actor: actor.to_string(),
        actor_type: actor_type.to_string(),
        plane: plane.to_string(),
        severity: severity.to_string(),
        category: category.to_string(),
        category_label: category_label.to_string(),
        action: action_title,
        target,
        result: result.to_string(),
        result_label: result_label.to_string(),
        step_up_remaining_sec: None,
        channel: entry
            .extra
            .get("channel")
            .and_then(Value::as_str)
            .map(|s| scrub_secrets(s, web_token))
            .unwrap_or_else(|| "Local".to_string()),
        slot: entry
            .args
            .first()
            .map(|s| scrub_secrets(s, web_token))
            .unwrap_or_else(|| "main".to_string()),
        explanation: if !msg_clean.is_empty() {
            msg_clean
        } else {
            format!("控制面执行了 `{}`，结果：{}。", act, entry.outcome)
        },
        kv,
        raw,
    }
}

/// `GET /api/v1/audit?view=...&plane=...&result=...&scope=...&q=...&page=...&page_size=...`
pub fn handle_audit(ctx: &WebContext, query: &str) -> WebResponse {
    let view = url_query_param(query, "view").unwrap_or_else(|| "all".to_string());
    let plane =
        url_query_param(query, "plane").filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("ALL"));
    let result = url_query_param(query, "result")
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("ALL"));
    let scope = url_query_param(query, "scope").unwrap_or_else(|| "action".to_string());
    let q = url_query_param(query, "q")
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty());
    let page: usize = url_query_param(query, "page")
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let page_size: usize = url_query_param(query, "page_size")
        .and_then(|s| s.parse().ok())
        .unwrap_or(20)
        .clamp(1, 100);

    let (all_rows, _) = collect_audit_rows(ctx);

    let counts = json!({
        "all": all_rows.len(),
        "security": all_rows.iter().filter(|r| r.category == "security").count(),
        "slack_pending": all_rows.iter().filter(|r| r.result == "slack_pending").count(),
        "isolation": all_rows.iter().filter(|r| r.category == "isolation").count(),
        "patrol": all_rows.iter().filter(|r| r.category == "patrol").count(),
        "delivery": all_rows.iter().filter(|r| r.category == "delivery").count(),
    });

    let filtered: Vec<&NormalizedAuditRow> = all_rows
        .iter()
        .filter(|r| {
            match view.as_str() {
                "all" | "" => {}
                "slack_pending" => {
                    if r.result != "slack_pending" {
                        return false;
                    }
                }
                other => {
                    if r.category != other {
                        return false;
                    }
                }
            }
            if let Some(ref p) = plane {
                if !r.plane.eq_ignore_ascii_case(p) {
                    return false;
                }
            }
            if let Some(ref res) = result {
                if !r.result.eq_ignore_ascii_case(res) {
                    return false;
                }
            }
            if let Some(ref needle) = q {
                let hay = match scope.as_str() {
                    "actor" => r.actor.to_ascii_lowercase(),
                    "target" => r.target.to_ascii_lowercase(),
                    _ => format!(
                        "{} {} {}",
                        r.action.to_ascii_lowercase(),
                        r.explanation.to_ascii_lowercase(),
                        r.target.to_ascii_lowercase()
                    ),
                };
                if !hay.contains(needle) {
                    return false;
                }
            }
            true
        })
        .collect();

    let total = filtered.len();
    let start = page.saturating_mul(page_size);
    let page_rows: Vec<Value> = filtered
        .into_iter()
        .skip(start)
        .take(page_size)
        .map(NormalizedAuditRow::to_json)
        .collect();

    ctx.json_ok(json!({
        "counts": counts,
        "total": total,
        "page": page,
        "page_size": page_size,
        "rows": page_rows,
    }))
}

/// `GET /api/v1/audit/:id` — fetch a single sanitized audit row by ID for in-place detail drawers.
pub fn handle_audit_detail(ctx: &WebContext, id: &str) -> WebResponse {
    let event_id = id.trim();
    if event_id.is_empty() || event_id.len() > 128 || event_id.chars().any(char::is_control) {
        return ctx.json_error(400, "invalid_event_id", "审计事件 ID 无效");
    }
    let (rows, _) = collect_audit_rows(ctx);
    match rows.into_iter().find(|r| r.id == event_id) {
        Some(row) => ctx.json_ok(row.to_json()),
        None => ctx.json_error(404, "not_found", &format!("未找到审计事件 `{event_id}`")),
    }
}

/// `GET /api/v1/audit/board?range=24h|7d|30d`
pub fn handle_audit_board(ctx: &WebContext, query: &str) -> WebResponse {
    let range = match url_query_param(query, "range").as_deref() {
        Some("7d") => "7d",
        Some("30d") => "30d",
        _ => "24h",
    };
    let now = now_ms();
    let window_ms: i64 = match range {
        "7d" => 7 * 86_400_000,
        "30d" => 30 * 86_400_000,
        _ => 86_400_000,
    };
    let cutoff = now - window_ms;

    let (all_rows, step_up_pending) = collect_audit_rows(ctx);
    let in_window: Vec<&NormalizedAuditRow> = all_rows
        .iter()
        .filter(|r| r.at_ms >= cutoff || r.result == "slack_pending")
        .collect();

    let all_count = in_window.len();
    let isolation_count = in_window
        .iter()
        .filter(|r| r.category == "isolation")
        .count();
    let security_count = in_window
        .iter()
        .filter(|r| r.category == "security")
        .count();
    let slack_pending_count = in_window
        .iter()
        .filter(|r| r.result == "slack_pending")
        .count();
    let patrol_count = in_window.iter().filter(|r| r.category == "patrol").count();
    let allowed_count = in_window.iter().filter(|r| r.result == "allowed").count();
    let denied_count = in_window.iter().filter(|r| r.result == "denied").count();
    let pass_rate_pct: f64 = if all_count == 0 {
        100.0
    } else {
        (((allowed_count as f64) * 1000.0) / (all_count as f64)).round() / 10.0
    };

    // Real share percentage per actor (sums to ~100%, never count/max_actor).
    let mut actor_counts: HashMap<(&str, &str), usize> = HashMap::new();
    for r in &in_window {
        *actor_counts
            .entry((r.actor.as_str(), r.plane.as_str()))
            .or_insert(0) += 1;
    }
    let mut actor_totals: HashMap<&str, (usize, &str)> = HashMap::new();
    for ((actor, plane), count) in actor_counts {
        let entry = actor_totals.entry(actor).or_insert((0, plane));
        if count > entry.0 {
            entry.1 = plane;
        }
        entry.0 += count;
    }
    let mut top_vec: Vec<(&str, usize, &str)> = actor_totals
        .into_iter()
        .map(|(a, (c, p))| (a, c, p))
        .collect();
    top_vec.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    let denom = all_count.max(1);
    let top_actors: Vec<Value> = top_vec
        .into_iter()
        .take(5)
        .map(|(actor, count, plane)| {
            json!({
                "actor": actor,
                "plane": plane,
                "count": count,
                "pct": (((count * 100) + denom / 2) / denom) as u32,
            })
        })
        .collect();

    // C-end execution source breakdown (Plane A/B/C/Daemon)
    let plane_defs = [
        ("Plane A", "主对话"),
        ("Plane B", "群聊隔离"),
        ("Plane C", "工作会话"),
        ("Daemon", "后台服务"),
    ];
    let planes: Vec<Value> = plane_defs
        .into_iter()
        .map(|(plane_id, label)| {
            let count = in_window.iter().filter(|r| r.plane == plane_id).count();
            json!({
                "plane": plane_id,
                "label": label,
                "count": count,
                "pct": if all_count == 0 { 0 } else { (((count * 100) + denom / 2) / denom) as u32 },
            })
        })
        .collect();

    // Recent alerts / high-signal rows (prioritize pending & denied, then latest in window)
    let mut alert_candidates: Vec<&NormalizedAuditRow> = in_window
        .iter()
        .copied()
        .filter(|r| {
            r.result == "slack_pending"
                || r.result == "denied"
                || r.severity == "high"
                || r.category == "security"
                || r.category == "isolation"
        })
        .collect();
    alert_candidates.sort_by_key(|a| std::cmp::Reverse(a.at_ms));
    let mut recent_rows: Vec<&NormalizedAuditRow> = alert_candidates.into_iter().take(6).collect();
    if recent_rows.len() < 5 {
        let mut fallback: Vec<&NormalizedAuditRow> = in_window.clone();
        fallback.sort_by_key(|a| std::cmp::Reverse(a.at_ms));
        for row in fallback {
            if recent_rows.len() >= 5 {
                break;
            }
            if !recent_rows.iter().any(|existing| existing.id == row.id) {
                recent_rows.push(row);
            }
        }
    }
    let recent_alerts: Vec<Value> = recent_rows
        .into_iter()
        .map(NormalizedAuditRow::to_json)
        .collect();

    let audit_bytes = std::fs::symlink_metadata(audit_path(&ctx.state_dir))
        .ok()
        .filter(|m| m.file_type().is_file())
        .map(|m| m.len())
        .unwrap_or(0);
    let rotated_files = usize::from(
        std::fs::symlink_metadata(rotated_audit_path(&ctx.state_dir))
            .is_ok_and(|m| m.file_type().is_file()),
    );
    let daemon_uptime_sec =
        moss_core::daemon::status::read(&moss_core::daemon::Paths::new(&ctx.state_dir).status)
            .map(|s| ((now - s.started_ms).max(0) / 1000) as u64)
            .unwrap_or(0);

    let todos = TodoStore::new(ctx.moss_home())
        .list(None)
        .unwrap_or_default();
    let raw_audits = read_audit_entries(&ctx.state_dir, 2000);
    let trend = build_audit_trend(range, now, &todos, &raw_audits);

    let verdict = if slack_pending_count > 0 {
        format!("只读审计完整无断档 · {slack_pending_count} 项动作等待 Slack Owner 批复")
    } else {
        "只读审计完整无断档 · 全部控制面记录清晰可溯".to_string()
    };

    ctx.json_ok(json!({
        "range": range,
        "verdict": verdict,
        "kpis": [
            { "id": "all", "label": "全部事件", "value": all_count, "tone": "neutral", "drill_view": "all" },
            { "id": "security", "label": "安全拦截", "value": security_count, "tone": "crimson", "drill_view": "security" },
            { "id": "slack_pending", "label": "Slack 待批", "value": slack_pending_count, "tone": "amber", "drill_view": "slack_pending" },
            { "id": "isolation", "label": "群聊隔离", "value": isolation_count, "tone": "moss", "drill_view": "isolation" },
            { "id": "patrol", "label": "巡检归档", "value": patrol_count, "tone": "primary", "drill_view": "patrol" },
        ],
        "outcomes": {
            "allowed": allowed_count,
            "denied": denied_count,
            "slack_pending": slack_pending_count,
            "pass_rate_pct": pass_rate_pct,
        },
        "planes": planes,
        "trend": trend,
        "top_actors": top_actors,
        "recent_alerts": recent_alerts,
        "health": {
            "audit_bytes": audit_bytes,
            "rotated_files": rotated_files,
            "daemon_uptime_sec": daemon_uptime_sec,
            "step_up_pending": step_up_pending,
        },
    }))
}

/// Build range-aligned audit trend buckets:
/// - `24h`: 24 hourly buckets (`"HH:00"`)
/// - `7d`: 7 daily buckets (`"MM-DD"`)
/// - `30d`: 30 daily buckets (`"MM-DD"`)
pub(crate) fn build_audit_trend(
    range: &str,
    now: i64,
    todos: &[moss_core::todos::TodoItem],
    audits: &[AuditEntry],
) -> Vec<Value> {
    let is_blocked = |outcome: &str| {
        matches!(
            outcome.to_ascii_lowercase().as_str(),
            "refused" | "denied" | "blocked" | "failed"
        )
    };

    if range == "24h" {
        let hour_ms: i64 = 3_600_000;
        let mut out = Vec::with_capacity(24);
        for offset in (0..24).rev() {
            let ts = now - offset * hour_ms;
            let iso = rfc3339(ts);
            let hour_key = iso.get(..13).unwrap_or("");
            let label = iso
                .get(11..13)
                .map(|hh| format!("{hh}:00"))
                .unwrap_or_else(|| "00:00".to_string());
            let done = todos
                .iter()
                .filter(|t| {
                    t.completed_at
                        .as_deref()
                        .is_some_and(|c| c.starts_with(hour_key))
                })
                .count();
            let blocked = audits
                .iter()
                .filter(|a| a.at.starts_with(hour_key) && is_blocked(&a.outcome))
                .count();
            let channel = audits
                .iter()
                .filter(|a| a.at.starts_with(hour_key) && !is_blocked(&a.outcome))
                .count();
            out.push(json!({
                "day": label,
                "done": done,
                "channel": channel,
                "blocked": blocked,
            }));
        }
        return out;
    }

    let days: i64 = if range == "30d" { 30 } else { 7 };
    let day_ms: i64 = 86_400_000;
    let mut out = Vec::with_capacity(days as usize);
    for offset in (0..days).rev() {
        let ts = now - offset * day_ms;
        let iso = rfc3339(ts);
        let date_key = iso.get(..10).unwrap_or("");
        let label = iso.get(5..10).unwrap_or(date_key).to_string();
        let done = todos
            .iter()
            .filter(|t| {
                t.completed_at
                    .as_deref()
                    .is_some_and(|c| c.starts_with(date_key))
            })
            .count();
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

#[derive(Debug, Deserialize)]
struct DispatchAuditTriageBody {
    id: String,
}

/// `POST /api/v1/audit/dispatch-triage`: look up a sanitized audit event server-side by `id`
/// (clients can NEVER pass free-form prompt text) and enqueue a read-only triage request to
/// `moss-kube` with `from: "web-console"`.
pub fn handle_audit_dispatch_triage(ctx: &WebContext, body: &[u8]) -> WebResponse {
    let input: DispatchAuditTriageBody = match serde_json::from_slice(body) {
        Ok(v) => v,
        Err(e) => return ctx.json_error(400, "invalid_json", &format!("Invalid JSON: {e}")),
    };
    let event_id = input.id.trim();
    if event_id.is_empty() || event_id.len() > 128 || event_id.chars().any(char::is_control) {
        return ctx.json_error(400, "invalid_event_id", "审计事件 ID 无效");
    }

    let (rows, _) = collect_audit_rows(ctx);
    let Some(row) = rows.into_iter().find(|r| r.id == event_id) else {
        return ctx.json_error(404, "not_found", &format!("未找到审计事件 `{event_id}`"));
    };

    let dispatch_text = format!(
        "[控制台审计事件只读研判请求]\n\
         Owner 从 Web 控制台请求对以下审计记录做只读根因研判（切勿执行任何修改、放行或审批操作）：\n\
         - 事件 ID：`{}`\n\
         - 时间：{}\n\
         - 平面 / 执行者：{} · {}\n\
         - 分类 / 结果：{} · {}\n\
         - 动作摘要：{}\n\
         - 目标：{}\n\
         - 详情说明：{}\n\n\
         请核查相关上下文并在 Slack 私信给出 3 行以内的研判结论：是否符合预期、潜在风险与建议处置。",
        row.id,
        row.at,
        row.plane,
        row.actor,
        row.category_label,
        row.result_label,
        row.action,
        row.target,
        row.explanation
    );
    let summary_msg = format!("已派发审计事件只读研判：{}", row.id);

    match enqueue_web_console_dispatch(
        ctx,
        dispatch_text,
        "dispatch_audit_triage",
        std::slice::from_ref(&row.id),
        &summary_msg,
    ) {
        Ok((msg_id, bot_name)) => ctx.json_status(
            202,
            json!({
                "ok": true,
                "queued": true,
                "id": msg_id,
                "event_id": row.id,
                "bot_name": bot_name,
                "message": format!("已向 {bot_name} 派发事件 `{}` 的只读研判任务，请在 Slack 私信查看结论。", row.id),
            }),
        ),
        Err(resp) => resp,
    }
}

/// `GET /api/v1/audit/export` — sanitized JSONL export (zero tokens/secrets).
pub fn handle_audit_export(ctx: &WebContext) -> WebResponse {
    let tok = ctx.current_token_snapshot();
    let mut lines = Vec::new();
    for path in [
        rotated_audit_path(&ctx.state_dir),
        audit_path(&ctx.state_dir),
    ] {
        if let Some(text) = read_regular_text_no_follow(&path, 4 * 1024 * 1024) {
            for line in text.lines() {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                lines.push(scrub_secrets(trimmed, &tok));
            }
        }
    }
    let mut payload = lines.join("\n");
    if !payload.is_empty() {
        payload.push('\n');
    }
    let mut resp = WebResponse::bytes(200, "text/plain; charset=utf-8", payload.into_bytes());
    resp.add_header(
        "Content-Disposition",
        "attachment; filename=\"moss-audit.jsonl\"",
    );
    resp.add_header("Cache-Control", "no-store");
    resp
}

fn format_audit_ts(iso: &str) -> String {
    iso.replace('T', " ").trim_end_matches('Z').to_string()
}

fn parse_iso_ms(raw: &str) -> Option<i64> {
    moss_core::ask::parse_time(raw)
}

// ---------------------------------------------------------------- 06 Skills (Global + User + Built-in)

struct ScannedSkill {
    id: String,
    name: String,
    track: String,
    track_label: String,
    target: String,
    version: String,
    status: String,
    status_label: String,
    linter: String,
    guard: String,
    guard_label: String,
    description: String,
    path: String,
    updated_label: String,
    snapshot_count: usize,
    body_markdown: String,
    linter_findings: Vec<String>,
    guard_findings: Vec<String>,
    snapshots: Vec<(String, String)>,
    pending_proposal: Option<SkillProposal>,
    agent: Option<String>,
    installed_version: Option<String>,
    expected_version: Option<String>,
    source_repo: Option<String>,
    source_url: Option<String>,
    installed_commit: Option<String>,
    latest_commit: Option<String>,
    update_available: bool,
    consistency_status: Option<String>,
    consistency_detail: Option<String>,
    override_active: bool,
    override_content: Option<String>,
    override_updated_at: Option<String>,
}

impl ScannedSkill {
    fn to_item_json(&self) -> Value {
        let mut obj = json!({
            "id": self.id,
            "name": self.name,
            "track": self.track,
            "track_label": self.track_label,
            "target": self.target,
            "version": self.version,
            "status": self.status,
            "status_label": self.status_label,
            "linter": self.linter,
            "guard": self.guard,
            "guard_label": self.guard_label,
            "description": self.description,
            "path": self.path,
            "updated_label": self.updated_label,
            "snapshot_count": self.snapshot_count,
            "update_available": self.update_available,
        });
        if let Some(ref agent) = self.agent {
            obj["agent"] = json!(agent);
            obj["installed_version"] = json!(self.installed_version);
            obj["expected_version"] = json!(self.expected_version);
        }
        if let Some(ref repo) = self.source_repo {
            obj["source_repo"] = json!(repo);
        }
        if let Some(ref url) = self.source_url {
            obj["source_url"] = json!(url);
        }
        if let Some(ref commit) = self.installed_commit {
            obj["installed_commit"] = json!(commit);
        }
        if let Some(ref latest) = self.latest_commit {
            obj["latest_commit"] = json!(latest);
        }
        if let Some(ref cs) = self.consistency_status {
            obj["consistency_status"] = json!(cs);
        }
        if let Some(ref detail) = self.consistency_detail {
            obj["consistency_detail"] = json!(detail);
        }
        if self.track == "builtin" {
            obj["override_active"] = json!(self.override_active);
            if let Some(ref content) = self.override_content {
                obj["override_content"] = json!(content);
            }
            if let Some(ref updated_at) = self.override_updated_at {
                obj["override_updated_at"] = json!(updated_at);
            }
        }
        obj
    }

    fn to_detail_json(&self, web_token: &str) -> Value {
        let snapshots: Vec<Value> = self
            .snapshots
            .iter()
            .map(|(id, created_at)| json!({ "id": id, "created_at": created_at }))
            .collect();
        let mut obj = json!({
            "item": self.to_item_json(),
            "body_markdown": scrub_secrets(&self.body_markdown, web_token),
            "linter_findings": self.linter_findings,
            "guard_findings": self.guard_findings,
            "snapshots": snapshots,
        });
        if let Some(ref prop) = self.pending_proposal {
            obj["pending_proposal"] = json!({
                "id": prop.id,
                "summary": scrub_secrets(&prop.summary, web_token),
                "diff_preview": scrub_secrets(&prop.diff_preview, web_token),
                "status": "pending_in_slack",
            });
        }
        obj
    }
}

#[derive(Clone, Debug)]
struct LockSkillEntry {
    source_repo: String,
    source_url: Option<String>,
    git_url: Option<String>,
    commit_full: Option<String>,
    commit_short: Option<String>,
}

#[derive(Clone, Debug, Default)]
struct SkillUpdatesCache {
    checked_at: Option<String>,
    repos: HashMap<String, String>,
}

fn short_sha(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.len() >= 7 && trimmed.chars().all(|c| c.is_ascii_hexdigit()) {
        Some(trimmed[..7].to_ascii_lowercase())
    } else {
        None
    }
}

/// Strictly validate `https://github.com/<owner>/<repo>[.git]` URLs so
/// `git ls-remote` only talks to public GitHub repos with safe path segments.
fn validate_github_urls(raw: &str) -> Option<(String, String)> {
    let trimmed = raw.trim();
    let rest = trimmed.strip_prefix("https://github.com/")?;
    let clean = rest
        .strip_suffix(".git")
        .unwrap_or(rest)
        .trim_end_matches('/');
    let mut parts = clean.split('/');
    let owner = parts.next()?;
    let repo = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    let valid_seg = |s: &str| {
        !s.is_empty()
            && !s.starts_with('-')
            && !s.contains("..")
            && s.len() <= 100
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    };
    if !valid_seg(owner) || !valid_seg(repo) {
        return None;
    }
    let web_url = format!("https://github.com/{owner}/{repo}");
    let git_url = format!("{web_url}.git");
    Some((web_url, git_url))
}

fn read_skill_lockfile(user_home: &Path) -> HashMap<String, LockSkillEntry> {
    const MAX_LOCK_BYTES: usize = 512 * 1024;
    let lock_path = user_home.join(".agents").join(".skill-lock.json");
    let Some(raw) = read_regular_text_no_follow(&lock_path, MAX_LOCK_BYTES) else {
        return HashMap::new();
    };
    let Ok(val) = serde_json::from_str::<Value>(&raw) else {
        return HashMap::new();
    };
    let Some(skills) = val.get("skills").and_then(|v| v.as_object()) else {
        return HashMap::new();
    };
    let mut map = HashMap::new();
    for (name, entry) in skills {
        let source = entry
            .get("source")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let source_type = entry
            .get("sourceType")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("github");
        let Some(source) = source else {
            continue;
        };
        let source_repo = format!("{source_type}:{source}");
        let raw_url = entry
            .get("sourceUrl")
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .or_else(|| {
                if source_type == "github" {
                    Some(format!("https://github.com/{source}.git"))
                } else {
                    None
                }
            });
        let (source_url, git_url) = raw_url
            .as_deref()
            .and_then(validate_github_urls)
            .map(|(w, g)| (Some(w), Some(g)))
            .unwrap_or((None, None));
        let commit_full = entry
            .get("commit")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| s.len() >= 7 && s.chars().all(|c| c.is_ascii_hexdigit()))
            .map(|s| s.to_ascii_lowercase());
        let commit_short = commit_full.as_deref().and_then(short_sha);
        map.insert(
            name.clone(),
            LockSkillEntry {
                source_repo,
                source_url,
                git_url,
                commit_full,
                commit_short,
            },
        );
    }
    map
}

fn skill_updates_cache_path(state_dir: &Path) -> PathBuf {
    state_dir.join("daemon").join("skill-updates-cache.json")
}

fn read_skill_updates_cache(state_dir: &Path) -> SkillUpdatesCache {
    const MAX_CACHE_BYTES: usize = 256 * 1024;
    let path = skill_updates_cache_path(state_dir);
    let Some(raw) = read_regular_text_no_follow(&path, MAX_CACHE_BYTES) else {
        return SkillUpdatesCache::default();
    };
    let Ok(val) = serde_json::from_str::<Value>(&raw) else {
        return SkillUpdatesCache::default();
    };
    let checked_at = val
        .get("checked_at")
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let mut repos = HashMap::new();
    if let Some(obj) = val.get("repos").and_then(|v| v.as_object()) {
        for (repo, info) in obj {
            let head = info
                .get("head_commit")
                .and_then(|v| v.as_str())
                .or_else(|| info.as_str())
                .map(str::trim)
                .filter(|s| s.len() >= 7 && s.chars().all(|c| c.is_ascii_hexdigit()))
                .map(|s| s.to_ascii_lowercase());
            if let Some(h) = head {
                repos.insert(repo.clone(), h);
            }
        }
    }
    SkillUpdatesCache { checked_at, repos }
}

fn scan_all_skills(ctx: &WebContext) -> Vec<ScannedSkill> {
    let home = ctx.moss_home();
    let tok = ctx.current_token_snapshot();
    let updates_cache = read_skill_updates_cache(&ctx.state_dir);
    let mut out = Vec::new();

    // 1. Global Agent skills (`CLAUDE_CONFIG_DIR`/`HOME/.claude/skills` + AGY configured/legacy roots).
    if let Ok(user_home) = global_skills::home_dir() {
        let claude_skills = global_skills::claude_root(&user_home).join("skills");
        let canon_claude_skills = std::fs::canonicalize(&claude_skills).ok();
        let gemini_skills = global_skills::gemini_skills_dir(&user_home);
        let lockfile = read_skill_lockfile(&user_home);

        // 1a. Per-agent five-state truth for bundled `cc-moss-toolkit` (filtering out Unsupported).
        if let Ok(toolkit_targets) = global_skills::status_for(SetupAgent::All) {
            for t in toolkit_targets {
                if t.state == SkillState::Unsupported {
                    continue;
                }
                let shared_claude_root = t.agent == "agy"
                    && canon_claude_skills.as_ref().is_some_and(|cc| {
                        t.path
                            .parent()
                            .and_then(Path::parent)
                            .and_then(|r| std::fs::canonicalize(r).ok())
                            .is_some_and(|cr| cr == *cc)
                    });
                let target_label = if t.agent == "claude" {
                    "~/.claude"
                } else if shared_claude_root {
                    "~/.gemini (共享 ~/.claude)"
                } else {
                    "~/.gemini"
                };
                let (status, status_label) = match t.state {
                    SkillState::Current => ("current", "已同步"),
                    SkillState::Outdated => ("outdated", "待更新"),
                    SkillState::Missing => ("missing", "未安装"),
                    SkillState::Foreign => ("foreign", "自定义（保留）"),
                    SkillState::Unsupported => continue,
                };
                if t.state == SkillState::Missing {
                    let body = format!(
                        "# {}（{} 未安装）\n\n\
                         当前代理目录尚未安装托管技能 `{}`。\n\n\
                         - 可点击本页「同步内置托管技能」按钮一键安装；\n\
                         - 或在终端运行 `cc-moss skill setup --yes`。\n",
                        global_skills::SKILL_NAME,
                        target_label,
                        global_skills::SKILL_NAME
                    );
                    out.push(ScannedSkill {
                        id: format!("global:{}:{}", global_skills::SKILL_NAME, t.agent),
                        name: global_skills::SKILL_NAME.to_string(),
                        track: "global".to_string(),
                        track_label: "全局 Agent 技能".to_string(),
                        target: target_label.to_string(),
                        version: "未安装".to_string(),
                        status: status.to_string(),
                        status_label: status_label.to_string(),
                        linter: "未安装".to_string(),
                        guard: "safe".to_string(),
                        guard_label: "Safe".to_string(),
                        description:
                            "当前代理尚未安装 cc-moss-toolkit，可通过同步按钮或 `cc-moss skill setup --yes` 安装。"
                                .to_string(),
                        path: display_path(&t.path, &user_home),
                        updated_label: "未安装".to_string(),
                        snapshot_count: 0,
                        body_markdown: body,
                        linter_findings: Vec::new(),
                        guard_findings: Vec::new(),
                        snapshots: Vec::new(),
                        pending_proposal: None,
                        agent: Some(t.agent.to_string()),
                        installed_version: t.installed_version,
                        expected_version: Some(t.expected_version),
                        source_repo: None,
                        source_url: None,
                        installed_commit: None,
                        latest_commit: None,
                        update_available: true,
                        consistency_status: Some("update_available".to_string()),
                        consistency_detail: Some("当前代理未安装托管技能，建议同步安装。".to_string()),
                        override_active: false,
                        override_content: None,
                        override_updated_at: None,
                    });
                } else {
                    let resolved_root = t
                        .path
                        .parent()
                        .and_then(Path::parent)
                        .map(Path::to_path_buf)
                        .unwrap_or_else(|| {
                            if t.agent == "claude" {
                                claude_skills.clone()
                            } else {
                                gemini_skills.clone()
                            }
                        });
                    let safe_body = global_skills::read_safe_skill_file(
                        &resolved_root,
                        global_skills::SKILL_NAME,
                        SKILL_MAX_BYTES,
                    );
                    if let Some(body) = safe_body {
                        let (fm, _) = parse_frontmatter(&body);
                        let desc = fm
                            .get("description")
                            .map(str::to_string)
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or_else(|| first_body_summary(&body));
                        let lint_w = lint_skill(global_skills::SKILL_NAME, &body, 0, 0);
                        let guard_rep = scan_skill_with_mode(
                            global_skills::SKILL_NAME,
                            &body,
                            ScanMode::GlobalAudit,
                        );
                        let (guard, guard_label) = format_guard_verdict(guard_rep.verdict);
                        let version = match t.state {
                            SkillState::Foreign => {
                                extract_skill_version(&body).unwrap_or_else(|| "custom".to_string())
                            }
                            SkillState::Outdated => t
                                .installed_version
                                .as_deref()
                                .map(|v| format!("v{v}"))
                                .or_else(|| extract_skill_version(&body))
                                .unwrap_or_else(|| "outdated".to_string()),
                            _ => t
                                .installed_version
                                .as_deref()
                                .map(|v| format!("v{v}"))
                                .or_else(|| extract_skill_version(&body))
                                .unwrap_or_else(|| format!("v{}", t.expected_version)),
                        };
                        let is_outdated = t.state == SkillState::Outdated;
                        let consistency_status = if is_outdated {
                            Some("update_available".to_string())
                        } else if t.state == SkillState::Current {
                            Some("consistent".to_string())
                        } else {
                            None
                        };
                        let consistency_detail = if is_outdated {
                            Some(format!(
                                "当前已安装 {}，可同步升级至内置版本 v{}",
                                version, t.expected_version
                            ))
                        } else if shared_claude_root {
                            Some(
                                "已通过 ~/.gemini/config/skills.json 与 ~/.claude 单源共享"
                                    .to_string(),
                            )
                        } else {
                            None
                        };
                        out.push(ScannedSkill {
                            id: format!("global:{}:{}", global_skills::SKILL_NAME, t.agent),
                            name: global_skills::SKILL_NAME.to_string(),
                            track: "global".to_string(),
                            track_label: "全局 Agent 技能".to_string(),
                            target: target_label.to_string(),
                            version,
                            status: status.to_string(),
                            status_label: status_label.to_string(),
                            linter: format_linter_summary(&lint_w),
                            guard: guard.to_string(),
                            guard_label: guard_label.to_string(),
                            description: scrub_secrets(&desc, &tok),
                            path: display_path(&t.path, &user_home),
                            updated_label: file_age_label(&t.path),
                            snapshot_count: 0,
                            body_markdown: body,
                            linter_findings: lint_w.into_iter().map(|w| w.message).collect(),
                            guard_findings: guard_rep
                                .findings
                                .into_iter()
                                .map(|f| format!("[{}] {}", f.rule, f.detail))
                                .collect(),
                            snapshots: Vec::new(),
                            pending_proposal: None,
                            agent: Some(t.agent.to_string()),
                            installed_version: t.installed_version,
                            expected_version: Some(t.expected_version),
                            source_repo: None,
                            source_url: None,
                            installed_commit: None,
                            latest_commit: None,
                            update_available: is_outdated,
                            consistency_status,
                            consistency_detail,
                            override_active: false,
                            override_content: None,
                            override_updated_at: None,
                        });
                    } else {
                        let body = format!(
                            "# {}（{} 自定义保留）\n\n\
                             检测到该技能路径为符号链接、悬空链接或超出 `{}` 目录边界，已按自定义技能只读保留，不会读取或修改外部目标。\n",
                            global_skills::SKILL_NAME,
                            target_label,
                            target_label
                        );
                        out.push(ScannedSkill {
                            id: format!("global:{}:{}", global_skills::SKILL_NAME, t.agent),
                            name: global_skills::SKILL_NAME.to_string(),
                            track: "global".to_string(),
                            track_label: "全局 Agent 技能".to_string(),
                            target: target_label.to_string(),
                            version: "custom".to_string(),
                            status: "foreign".to_string(),
                            status_label: "自定义（保留）".to_string(),
                            linter: "只读保留".to_string(),
                            guard: "safe".to_string(),
                            guard_label: "Safe".to_string(),
                            description:
                                "检测到软链接或目录越界，已按自定义技能只读保留（不读取外部目标）。"
                                    .to_string(),
                            path: display_path(&t.path, &user_home),
                            updated_label: file_age_label(&t.path),
                            snapshot_count: 0,
                            body_markdown: body,
                            linter_findings: Vec::new(),
                            guard_findings: Vec::new(),
                            snapshots: Vec::new(),
                            pending_proposal: None,
                            agent: Some(t.agent.to_string()),
                            installed_version: None,
                            expected_version: Some(t.expected_version),
                            source_repo: None,
                            source_url: None,
                            installed_commit: None,
                            latest_commit: None,
                            update_available: false,
                            consistency_status: None,
                            consistency_detail: None,
                            override_active: false,
                            override_content: None,
                            override_updated_at: None,
                        });
                    }
                }
            }
        }

        // 1b. Other global agent skills (skip `cc-moss-toolkit` already emitted above).
        // Scan `~/.claude/skills` plus all AGY roots (configured via `skills.json` + legacy `~/.gemini/skills`),
        // deduplicating shared canonical paths while detecting cross-agent file drift.
        struct MergedGlobalSkill {
            targets: Vec<&'static str>,
            primary_path: PathBuf,
            canon_paths: Vec<PathBuf>,
            body: String,
            diverged_copies: Vec<String>,
        }
        let mut scan_roots: Vec<(&'static str, PathBuf)> = vec![("~/.claude", claude_skills)];
        for agy_root in global_skills::agy_all_skills_roots(&user_home) {
            scan_roots.push(("~/.gemini", agy_root));
        }

        let mut merged: BTreeMap<String, MergedGlobalSkill> = BTreeMap::new();
        for (label, dir) in scan_roots {
            if !dir.is_dir() {
                continue;
            }
            let Ok(rd) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in rd.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.starts_with('.') || name == global_skills::SKILL_NAME {
                    continue;
                }
                let Some(body) = global_skills::read_safe_skill_file(&dir, &name, SKILL_MAX_BYTES)
                else {
                    continue;
                };
                let skill_md = entry.path().join("SKILL.md");
                let canon = std::fs::canonicalize(&skill_md).unwrap_or_else(|_| skill_md.clone());
                merged
                    .entry(name)
                    .and_modify(|m| {
                        if !m.targets.contains(&label) {
                            m.targets.push(label);
                        }
                        if !m.canon_paths.contains(&canon) {
                            m.canon_paths.push(canon.clone());
                            if body != m.body {
                                let p = display_path(&skill_md, &user_home);
                                if !m.diverged_copies.contains(&p) {
                                    m.diverged_copies.push(p);
                                }
                            }
                        }
                    })
                    .or_insert_with(|| MergedGlobalSkill {
                        targets: vec![label],
                        primary_path: skill_md,
                        canon_paths: vec![canon],
                        body,
                        diverged_copies: Vec::new(),
                    });
            }
        }

        // Precompute distinct pinned commits per third-party repo across locally installed skills
        // to flag sibling version drift within the same upstream repository.
        let mut repo_commits: HashMap<String, HashSet<String>> = HashMap::new();
        for name in merged.keys() {
            if let Some(lock) = lockfile.get(name) {
                if let Some(ref short) = lock.commit_short {
                    repo_commits
                        .entry(lock.source_repo.clone())
                        .or_default()
                        .insert(short.clone());
                }
            }
        }

        for (name, item) in merged {
            let MergedGlobalSkill {
                targets,
                primary_path: path,
                body,
                diverged_copies,
                ..
            } = item;
            let (fm, _) = parse_frontmatter(&body);
            let desc = fm
                .get("description")
                .map(str::to_string)
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| first_body_summary(&body));
            let lint_w = lint_skill(&name, &body, 0, 0);
            let guard_rep = scan_skill_with_mode(&name, &body, ScanMode::GlobalAudit);
            let (guard, guard_label) = format_guard_verdict(guard_rep.verdict);

            let lock = lockfile.get(&name);
            let source_repo = lock.map(|l| l.source_repo.clone());
            let source_url = lock.and_then(|l| l.source_url.clone());
            let installed_commit = lock.and_then(|l| l.commit_short.clone());
            let cached_head_full = source_repo
                .as_deref()
                .and_then(|repo| updates_cache.repos.get(repo))
                .cloned();
            let latest_commit = cached_head_full.as_deref().and_then(short_sha);

            let upstream_update = match (
                lock.and_then(|l| l.commit_full.as_deref()),
                cached_head_full.as_deref(),
            ) {
                (Some(inst), Some(head)) => inst != head,
                _ => false,
            };

            let sibling_drift = source_repo
                .as_deref()
                .and_then(|r| repo_commits.get(r))
                .is_some_and(|set| set.len() > 1);

            let mut consistency_reasons: Vec<String> = Vec::new();
            if !diverged_copies.is_empty() {
                consistency_reasons.push(format!(
                    "检测到多端物理副本内容不一致（另见 {}）",
                    diverged_copies.join("、")
                ));
            }
            if sibling_drift {
                if let Some(ref repo) = source_repo {
                    let mut commits: Vec<&String> = repo_commits
                        .get(repo)
                        .map(|s| s.iter().collect())
                        .unwrap_or_default();
                    commits.sort();
                    let list = commits
                        .into_iter()
                        .map(|s| format!("@{s}"))
                        .collect::<Vec<_>>()
                        .join(" / ");
                    consistency_reasons.push(format!(
                        "同源仓库 {repo} 下本地技能锁定了多个不同版本（{list}）"
                    ));
                }
            }

            let (consistency_status, consistency_detail) = if !consistency_reasons.is_empty() {
                (
                    Some("version_drift".to_string()),
                    Some(consistency_reasons.join("；")),
                )
            } else if upstream_update {
                let detail = format!(
                    "上游 {} 已有新提交（@{} → @{}）",
                    source_repo.as_deref().unwrap_or("仓库"),
                    installed_commit.as_deref().unwrap_or("?"),
                    latest_commit.as_deref().unwrap_or("?")
                );
                (Some("update_available".to_string()), Some(detail))
            } else if lock.is_some() && installed_commit.is_none() {
                (
                    Some("unpinned".to_string()),
                    Some(format!(
                        "来自 {}，但锁文件缺少 commit 指纹（建议执行升级以锁定版本）",
                        source_repo.as_deref().unwrap_or("第三方仓库")
                    )),
                )
            } else if lock.is_some() {
                let detail = latest_commit.as_deref().map(|head| {
                    format!(
                        "已与上游 {} 对齐（@{}）",
                        source_repo.as_deref().unwrap_or("仓库"),
                        head
                    )
                });
                (Some("consistent".to_string()), detail)
            } else {
                (None, None)
            };

            let version = extract_skill_version(&body)
                .or_else(|| installed_commit.as_deref().map(|c| format!("@{c}")))
                .unwrap_or_else(|| "v1.0".to_string());

            let (status, status_label) = if !diverged_copies.is_empty() || sibling_drift {
                ("outdated", "版本不一致")
            } else if upstream_update {
                ("outdated", "有新版本")
            } else {
                ("active", "已安装")
            };

            out.push(ScannedSkill {
                id: format!("global:{name}"),
                name: name.clone(),
                track: "global".to_string(),
                track_label: "全局 Agent 技能".to_string(),
                target: targets.join(" & "),
                version,
                status: status.to_string(),
                status_label: status_label.to_string(),
                linter: format_linter_summary(&lint_w),
                guard: guard.to_string(),
                guard_label: guard_label.to_string(),
                description: scrub_secrets(&desc, &tok),
                path: display_path(&path, &user_home),
                updated_label: file_age_label(&path),
                snapshot_count: 0,
                body_markdown: body,
                linter_findings: lint_w.into_iter().map(|w| w.message).collect(),
                guard_findings: guard_rep
                    .findings
                    .into_iter()
                    .map(|f| format!("[{}] {}", f.rule, f.detail))
                    .collect(),
                snapshots: Vec::new(),
                pending_proposal: None,
                agent: None,
                installed_version: None,
                expected_version: None,
                source_repo,
                source_url,
                installed_commit,
                latest_commit,
                update_available: upstream_update,
                consistency_status,
                consistency_detail,
                override_active: false,
                override_content: None,
                override_updated_at: None,
            });
        }
    }

    // 2. Live user skills (`<home>/skills-user/<name>/SKILL.md`).
    let pending_props = list_pending_proposals(&home).unwrap_or_default();
    let mut pending_by_name: HashMap<String, SkillProposal> = HashMap::new();
    for p in pending_props {
        pending_by_name.entry(p.skill_name.clone()).or_insert(p);
    }

    if let Ok(live_skills) = list_skills(&home) {
        for meta in live_skills {
            let body = read_skill(&home, &meta.name)
                .ok()
                .flatten()
                .unwrap_or_default();
            let lint_w = lint_skill(&meta.name, &body, 0, 0);
            let guard_rep = scan_skill(&meta.name, &body);
            let snaps = list_skill_snapshots(&home, &meta.name);
            let (guard, guard_label) = format_guard_verdict(guard_rep.verdict);
            let path = home
                .join(skills_user::SKILLS_USER_DIR)
                .join(&meta.name)
                .join(skills_user::SKILL_FILENAME);
            let attached_prop = pending_by_name.remove(&meta.name);
            let (status, status_label) = if attached_prop.is_some() {
                ("pending", "有更新待批")
            } else {
                ("active", "已生效")
            };
            out.push(ScannedSkill {
                id: format!("user:{}", meta.name),
                name: meta.name.clone(),
                track: "user".to_string(),
                track_label: "自学习 · skills-user/".to_string(),
                target: "Moss 专属".to_string(),
                version: extract_skill_version(&body).unwrap_or_else(|| "v1.0".to_string()),
                status: status.to_string(),
                status_label: status_label.to_string(),
                linter: format_linter_summary(&lint_w),
                guard: guard.to_string(),
                guard_label: guard_label.to_string(),
                description: scrub_secrets(&meta.description, &tok),
                path: path.display().to_string(),
                updated_label: file_age_label(&path),
                snapshot_count: snaps.len(),
                body_markdown: body,
                linter_findings: lint_w.into_iter().map(|w| w.message).collect(),
                guard_findings: guard_rep
                    .findings
                    .into_iter()
                    .map(|f| format!("[{}] {}", f.rule, f.detail))
                    .collect(),
                snapshots: snaps,
                pending_proposal: attached_prop,
                agent: None,
                installed_version: None,
                expected_version: None,
                source_repo: None,
                source_url: None,
                installed_commit: None,
                latest_commit: None,
                update_available: false,
                consistency_status: None,
                consistency_detail: None,
                override_active: false,
                override_content: None,
                override_updated_at: None,
            });
        }
    }

    // 3. Remaining pending proposals that do not yet have a live skill.
    let mut remaining_props: Vec<SkillProposal> = pending_by_name.into_values().collect();
    remaining_props.sort_by(|a, b| a.skill_name.cmp(&b.skill_name));
    for prop in remaining_props {
        let (guard, guard_label) = format_guard_verdict(prop.guard.verdict);
        let linter = format_linter_summary(&prop.lint_warnings);
        let linter_findings = prop
            .lint_warnings
            .iter()
            .map(|w| w.message.clone())
            .collect();
        let guard_findings = prop
            .guard
            .findings
            .iter()
            .map(|f| format!("[{}] {}", f.rule, f.detail))
            .collect();
        let path = skills_user::proposals_dir(&home).join(format!("{}.json", prop.id));
        out.push(ScannedSkill {
            id: format!("user:{}", prop.skill_name),
            name: prop.skill_name.clone(),
            track: "user".to_string(),
            track_label: "自学习 · .proposals/".to_string(),
            target: "Slack 待批".to_string(),
            version: "draft".to_string(),
            status: "pending".to_string(),
            status_label: "Slack 待批".to_string(),
            linter,
            guard: guard.to_string(),
            guard_label: guard_label.to_string(),
            description: scrub_secrets(&prop.summary, &tok),
            path: path.display().to_string(),
            updated_label: "待审批".to_string(),
            snapshot_count: 0,
            body_markdown: prop.content.clone(),
            linter_findings,
            guard_findings,
            snapshots: Vec::new(),
            pending_proposal: Some(prop),
            agent: None,
            installed_version: None,
            expected_version: None,
            source_repo: None,
            source_url: None,
            installed_commit: None,
            latest_commit: None,
            update_available: false,
            consistency_status: None,
            consistency_detail: None,
            override_active: false,
            override_content: None,
            override_updated_at: None,
        });
    }

    // 4. Quarantined skills (`<home>/skills-user/.quarantine/*.md`).
    let q_dir = quarantine_dir(&home);
    if std::fs::symlink_metadata(&q_dir).is_ok_and(|m| m.file_type().is_dir()) {
        if let Ok(rd) = std::fs::read_dir(&q_dir) {
            let mut q_files: Vec<(String, PathBuf)> = rd
                .flatten()
                .filter_map(|e| {
                    let fname = e.file_name().to_string_lossy().into_owned();
                    if fname.ends_with(".md") && !fname.starts_with('.') {
                        let p = e.path();
                        if std::fs::symlink_metadata(&p).is_ok_and(|m| m.file_type().is_file()) {
                            return Some((fname, p));
                        }
                    }
                    None
                })
                .collect();
            q_files.sort_by(|a, b| a.0.cmp(&b.0));
            for (fname, path) in q_files {
                let Some(body) = read_regular_text_no_follow(&path, SKILL_MAX_BYTES * 2) else {
                    continue;
                };
                let stem = fname.trim_end_matches(".md").to_string();
                let guard_rep = scan_skill(&stem, &body);
                out.push(ScannedSkill {
                    id: format!("quarantine:{stem}"),
                    name: stem,
                    track: "quarantine".to_string(),
                    track_label: "安全隔离区 · .quarantine/".to_string(),
                    target: "已阻断".to_string(),
                    version: "blocked".to_string(),
                    status: "quarantine".to_string(),
                    status_label: "已隔离".to_string(),
                    linter: "安全阻断".to_string(),
                    guard: "dangerous".to_string(),
                    guard_label: "Dangerous".to_string(),
                    description: "触发静态安全扫描规则，已被自动隔离。".to_string(),
                    path: path.display().to_string(),
                    updated_label: file_age_label(&path),
                    snapshot_count: 0,
                    body_markdown: body,
                    linter_findings: Vec::new(),
                    guard_findings: guard_rep
                        .findings
                        .into_iter()
                        .map(|f| format!("[{}] {}", f.rule, f.detail))
                        .collect(),
                    snapshots: Vec::new(),
                    pending_proposal: None,
                    agent: None,
                    installed_version: None,
                    expected_version: None,
                    source_repo: None,
                    source_url: None,
                    installed_commit: None,
                    latest_commit: None,
                    update_available: false,
                    consistency_status: None,
                    consistency_detail: None,
                    override_active: false,
                    override_content: None,
                    override_updated_at: None,
                });
            }
        }
    }

    // 5. Built-in managed Moss skills (`moss-voice`, `moss-brain`, `moss-profile`, `moss-sessions`, `moss-doctor`, `moss-evolve`, `moss-slack-chat`).
    let builtin_defs = [
        ("moss-voice", crate::cmd::moss::VOICE_SKILL),
        ("moss-brain", crate::cmd::moss::BRAIN_SKILL),
        ("moss-profile", crate::cmd::moss::PROFILE_SKILL),
        ("moss-sessions", crate::cmd::moss::SESSIONS_SKILL),
        ("moss-doctor", crate::cmd::moss::DOCTOR_SKILL),
        ("moss-evolve", crate::cmd::moss::EVOLVE_SKILL),
        ("moss-slack-chat", crate::cmd::moss::SLACK_CHAT_SKILL),
    ];
    for (name, template) in builtin_defs {
        let on_disk = [home.join(".claude/skills"), home.join(".agents/skills")]
            .into_iter()
            .find_map(|root| {
                let body = global_skills::read_safe_skill_file(&root, name, SKILL_MAX_BYTES)?;
                Some((body, root.join(name).join("SKILL.md").display().to_string()))
            });
        let (body, path_display) = match on_disk {
            Some(pair) => pair,
            None => (template.to_string(), format!("<builtin>/{name}/SKILL.md")),
        };
        let (fm, _) = parse_frontmatter(&body);
        let desc = fm
            .get("description")
            .map(str::to_string)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| first_body_summary(&body));
        let is_unmodified_builtin = body == template;
        let (linter, guard, guard_label, linter_findings, guard_findings) = if is_unmodified_builtin
        {
            (
                "只读骨架".to_string(),
                "safe".to_string(),
                "Safe".to_string(),
                Vec::new(),
                Vec::new(),
            )
        } else {
            let lint_w = lint_skill(name, &body, 0, 0);
            let guard_rep = scan_skill(name, &body);
            let (g, gl) = format_guard_verdict(guard_rep.verdict);
            (
                format_linter_summary(&lint_w),
                g.to_string(),
                gl.to_string(),
                lint_w.into_iter().map(|w| w.message).collect(),
                guard_rep
                    .findings
                    .into_iter()
                    .map(|f| format!("[{}] {}", f.rule, f.detail))
                    .collect(),
            )
        };
        let (override_active, override_content, override_updated_at) =
            match evolution::read_override(&home, name) {
                Some((ov_body, ov_mtime)) => (true, Some(scrub_secrets(&ov_body, &tok)), ov_mtime),
                None => (false, None, None),
            };
        let status_label = if override_active {
            "已覆写".to_string()
        } else {
            "内置".to_string()
        };
        out.push(ScannedSkill {
            id: format!("builtin:{name}"),
            name: name.to_string(),
            track: "builtin".to_string(),
            track_label: "内置托管技能".to_string(),
            target: "Moss 内置".to_string(),
            version: format!("v{}", env!("CARGO_PKG_VERSION")),
            status: "builtin".to_string(),
            status_label,
            linter,
            guard,
            guard_label,
            description: scrub_secrets(&desc, &tok),
            path: path_display,
            updated_label: "随版本内置".to_string(),
            snapshot_count: 0,
            body_markdown: body,
            linter_findings,
            guard_findings,
            snapshots: Vec::new(),
            pending_proposal: None,
            agent: None,
            installed_version: None,
            expected_version: None,
            source_repo: None,
            source_url: None,
            installed_commit: None,
            latest_commit: None,
            update_available: false,
            consistency_status: None,
            consistency_detail: None,
            override_active,
            override_content,
            override_updated_at,
        });
    }

    out
}

/// `GET /api/v1/skills?view=all|global|user|builtin|pending|quarantine&guard=...&scope=...&q=...`
pub fn handle_skills(ctx: &WebContext, query: &str) -> WebResponse {
    let view = url_query_param(query, "view")
        .or_else(|| url_query_param(query, "track"))
        .unwrap_or_else(|| "all".to_string());
    let guard_filter =
        url_query_param(query, "guard").filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("ALL"));
    let scope = url_query_param(query, "scope").unwrap_or_else(|| "name".to_string());
    let q = url_query_param(query, "q")
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty());

    let updates_cache = read_skill_updates_cache(&ctx.state_dir);
    let all = scan_all_skills(ctx);
    let updates_available_count = all.iter().filter(|s| s.update_available).count();
    let drift_count = all
        .iter()
        .filter(|s| s.consistency_status.as_deref() == Some("version_drift"))
        .count();
    let counts = json!({
        "all": all.len(),
        "global": all.iter().filter(|s| s.track == "global").count(),
        "user": all.iter().filter(|s| s.track == "user").count(),
        "builtin": all.iter().filter(|s| s.track == "builtin").count(),
        "pending": all.iter().filter(|s| s.status == "pending").count(),
        "quarantine": all.iter().filter(|s| s.track == "quarantine" || s.status == "quarantine").count(),
        "updates_available": updates_available_count,
        "drift": drift_count,
    });

    let items: Vec<Value> = all
        .iter()
        .filter(|s| {
            match view.as_str() {
                "all" | "" => {}
                "global" if s.track != "global" => return false,
                "user" if s.track != "user" => return false,
                "builtin" if s.track != "builtin" => return false,
                "pending" if s.status != "pending" => return false,
                "quarantine" if s.track != "quarantine" && s.status != "quarantine" => {
                    return false;
                }
                _ => {}
            }
            if let Some(ref gf) = guard_filter {
                if !s.guard.eq_ignore_ascii_case(gf) {
                    return false;
                }
            }
            if let Some(ref needle) = q {
                let hay = match scope.as_str() {
                    "desc" => s.description.to_ascii_lowercase(),
                    "path" => s.path.to_ascii_lowercase(),
                    _ => s.name.to_ascii_lowercase(),
                };
                if !hay.contains(needle) {
                    return false;
                }
            }
            true
        })
        .map(ScannedSkill::to_item_json)
        .collect();

    ctx.json_ok(json!({
        "counts": counts,
        "updates_checked_at": updates_cache.checked_at,
        "items": items,
    }))
}

/// `GET /api/v1/skills/:id`
pub fn handle_skill_detail(ctx: &WebContext, id: &str) -> WebResponse {
    let tok = ctx.current_token_snapshot();
    let all = scan_all_skills(ctx);
    let Some(found) = all.into_iter().find(|s| s.id == id || s.name == id) else {
        return ctx.json_error(404, "not_found", &format!("skill `{id}` not found"));
    };
    ctx.json_ok(found.to_detail_json(&tok))
}

/// `POST /api/v1/skills/builtin/:name/override/reset`
pub fn handle_skill_builtin_override_reset(ctx: &WebContext, name: &str) -> WebResponse {
    let canonical = match evolution::validate_builtin_skill_name(name) {
        Ok(valid) => valid,
        Err(e) => return ctx.json_error(400, "invalid_skill", &format!("{e}")),
    };
    let home = ctx.moss_home();
    let reset = match evolution::reset_override(&home, canonical) {
        Ok(v) => v,
        Err(e) => return ctx.json_error(500, "override_reset_failed", &format!("{e:#}")),
    };
    let audit_line = json!({
        "schema": 1,
        "at": rfc3339(now_ms()),
        "by": "web-console",
        "action": "reset_builtin_override",
        "args": [canonical],
        "outcome": "done",
        "message": if reset {
            format!("已恢复内置技能 `{canonical}` 为默认版本（原覆写已备份至 .snapshots/）。")
        } else {
            format!("内置技能 `{canonical}` 无生效覆写，保持默认版本。")
        },
    });
    let _ = append_audit(&audit_path(&ctx.state_dir), &audit_line.to_string());
    ctx.json_ok(json!({
        "ok": true,
        "reset": reset,
    }))
}

/// Read-only upstream HEAD refresh for third-party skills tracked in
/// `~/.agents/.skill-lock.json`, caching results under
/// `<state_dir>/daemon/skill-updates-cache.json`.
///
/// Shared by `POST /api/v1/skills/check-updates` and the daemon's 24h Watch.
/// Returns `Some((unique_repos_len, checked_repos, failed_repos, checked_at))`
/// or `None` when `HOME` is unavailable.
pub fn refresh_skill_updates_cache_for_state(
    state_dir: &Path,
) -> Option<(usize, usize, usize, String)> {
    let checked_at = rfc3339(now_ms());
    let user_home = global_skills::home_dir().ok()?;
    let lockfile = read_skill_lockfile(&user_home);

    // Collect deduplicated valid GitHub repos (capped at 32 repos per check).
    let mut unique_repos: Vec<(String, String)> = Vec::new();
    let mut seen_repos: HashSet<String> = HashSet::new();
    for entry in lockfile.values() {
        let Some(ref git_url) = entry.git_url else {
            continue;
        };
        if seen_repos.insert(entry.source_repo.clone()) {
            unique_repos.push((entry.source_repo.clone(), git_url.clone()));
            if unique_repos.len() >= 32 {
                break;
            }
        }
    }
    unique_repos.sort_by(|a, b| a.0.cmp(&b.0));

    let mut existing = read_skill_updates_cache(state_dir).repos;
    let mut checked_repos = 0usize;
    let mut failed_repos = 0usize;

    // Run bounded parallel `git ls-remote` in chunks of 6 (8s timeout per repo).
    for chunk in unique_repos.chunks(6) {
        let results: Vec<(String, Option<String>)> = std::thread::scope(|s| {
            let handles: Vec<_> = chunk
                .iter()
                .map(|(repo, url)| s.spawn(move || (repo.clone(), fetch_remote_head_commit(url))))
                .collect();
            handles.into_iter().filter_map(|h| h.join().ok()).collect()
        });
        for (repo, head_opt) in results {
            if let Some(head) = head_opt {
                existing.insert(repo, head);
                checked_repos += 1;
            } else {
                failed_repos += 1;
            }
        }
    }

    let mut repos_obj = serde_json::Map::new();
    for (repo, head) in &existing {
        repos_obj.insert(
            repo.clone(),
            json!({
                "head_commit": head,
                "checked_at": checked_at,
            }),
        );
    }
    let cache_payload = json!({
        "schema": 1,
        "checked_at": checked_at,
        "repos": repos_obj,
    });
    let cache_path = skill_updates_cache_path(state_dir);
    if let Ok(bytes) = serde_json::to_vec_pretty(&cache_payload) {
        let _ = crate::cmd::files::write_atomically(&cache_path, &bytes);
    }

    Some((unique_repos.len(), checked_repos, failed_repos, checked_at))
}

/// Inspect `~/.agents/.skill-lock.json` and `<state>/daemon/skill-updates-cache.json`
/// to list non-`Foreign` third-party skills installed as regular directories under
/// `~/.claude/skills` whose upstream HEAD commit differs from the locked commit.
///
/// Never includes built-in `cc-moss-toolkit`, symlinked/custom (`Foreign`) skills,
/// or skills without a pinned lockfile commit.
pub(crate) fn collect_autonomous_skill_update_candidates(
    state_dir: &Path,
    user_home: &Path,
) -> Vec<String> {
    let lockfile = read_skill_lockfile(user_home);
    if lockfile.is_empty() {
        return Vec::new();
    }
    let cache = read_skill_updates_cache(state_dir);
    if cache.repos.is_empty() {
        return Vec::new();
    }
    let claude_skills = global_skills::claude_root(user_home).join("skills");
    if !claude_skills.is_dir() {
        return Vec::new();
    }

    let mut lines: Vec<String> = Vec::new();
    let mut names: Vec<&String> = lockfile.keys().collect();
    names.sort();
    for name in names {
        if name == global_skills::SKILL_NAME || name.starts_with('.') {
            continue;
        }
        let skill_dir = claude_skills.join(name);
        let Ok(meta) = std::fs::symlink_metadata(&skill_dir) else {
            continue;
        };
        if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
            continue;
        }
        if global_skills::read_safe_skill_file(&claude_skills, name, SKILL_MAX_BYTES).is_none() {
            continue;
        }
        let lock = &lockfile[name];
        let (Some(inst_full), Some(head_full)) = (
            lock.commit_full.as_deref(),
            cache.repos.get(&lock.source_repo).map(String::as_str),
        ) else {
            continue;
        };
        if inst_full == head_full {
            continue;
        }
        let inst_short = lock
            .commit_short
            .as_deref()
            .or_else(|| inst_full.get(..7))
            .unwrap_or("?");
        let head_short_owned = short_sha(head_full);
        let head_short = head_short_owned
            .as_deref()
            .or_else(|| head_full.get(..7))
            .unwrap_or("?");
        lines.push(format!(
            "- `{name}` ({}) @{inst_short} → @{head_short} [有新版本]",
            lock.source_repo
        ));
    }
    lines
}

pub(crate) fn collect_autonomous_skill_update_candidates_default(state_dir: &Path) -> Vec<String> {
    let Ok(user_home) = global_skills::home_dir() else {
        return Vec::new();
    };
    collect_autonomous_skill_update_candidates(state_dir, &user_home)
}

/// `POST /api/v1/skills/check-updates`
///
/// Strictly read-only upstream HEAD lookup for third-party skills tracked in
/// `~/.agents/.skill-lock.json` via `git ls-remote -- <github_url> HEAD`,
/// caching results under `<state_dir>/daemon/skill-updates-cache.json`.
pub fn handle_skills_check_updates(ctx: &WebContext) -> WebResponse {
    let Some((unique_repos_len, checked_repos, failed_repos, checked_at)) =
        refresh_skill_updates_cache_for_state(&ctx.state_dir)
    else {
        return ctx.json_error(500, "home_unavailable", "HOME is not set");
    };

    let all_after = scan_all_skills(ctx);
    let updates_available = all_after.iter().filter(|s| s.update_available).count();
    let drift_count = all_after
        .iter()
        .filter(|s| s.consistency_status.as_deref() == Some("version_drift"))
        .count();

    let message = if unique_repos_len == 0 {
        if updates_available > 0 {
            format!(
                "未检测到第三方锁文件；发现 {} 项内置技能可更新。",
                updates_available
            )
        } else {
            "未检测到第三方技能锁文件，全部内置技能已是最新。".to_string()
        }
    } else if updates_available > 0 {
        format!(
            "已检查 {} 个上游仓库{}，发现 {} 项技能有新版本。",
            checked_repos,
            if failed_repos > 0 {
                format!("（{} 个超时/不可达）", failed_repos)
            } else {
                String::new()
            },
            updates_available
        )
    } else {
        format!(
            "已检查 {} 个上游仓库{}，已锁定技能均与上游最新一致。",
            checked_repos,
            if failed_repos > 0 {
                format!("（{} 个超时/不可达）", failed_repos)
            } else {
                String::new()
            }
        )
    };

    let audit_line = json!({
        "schema": 1,
        "at": checked_at,
        "by": "web-console",
        "action": "check_skill_updates",
        "args": [],
        "outcome": "done",
        "message": message,
    });
    let _ = append_audit(&audit_path(&ctx.state_dir), &audit_line.to_string());

    ctx.json_ok(json!({
        "checked_at": checked_at,
        "checked_repos": checked_repos,
        "failed_repos": failed_repos,
        "updates_available": updates_available,
        "drift": drift_count,
        "message": message,
    }))
}

#[derive(Deserialize, Default)]
struct DispatchSkillUpgradeBody {
    #[serde(default)]
    skills: Vec<String>,
}

/// `POST /api/v1/skills/dispatch-upgrade`: hand a `%skills-upgrade` command to `moss-kube`
/// via its inbox so Moss audits diffs, maintains `~/.claude/skills` single-source consistency,
/// and upgrades outdated or drifted skills safely.
///
/// Security: NEVER writes `chat::FROM_YOU` or `user-say.txt` so Web Console dispatch
/// can never forge `--because` destructive consent or bypass Slack Step-Up.
pub fn handle_skills_dispatch_upgrade(ctx: &WebContext, body: &[u8]) -> WebResponse {
    let input: DispatchSkillUpgradeBody = if body.is_empty() {
        DispatchSkillUpgradeBody::default()
    } else {
        match serde_json::from_slice(body) {
            Ok(v) => v,
            Err(e) => return ctx.json_error(400, "invalid_json", &format!("Invalid JSON: {e}")),
        }
    };

    if input.skills.len() > 100 {
        return ctx.json_error(400, "too_many_skills", "单次指定技能数量不能超过 100 项");
    }
    let mut requested: Vec<String> = Vec::new();
    for raw in &input.skills {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.len() > 120 || trimmed.chars().any(|c| c.is_control()) {
            return ctx.json_error(400, "invalid_skill_name", "技能名称包含非法字符或长度超限");
        }
        if !requested.iter().any(|s| s == trimmed) {
            requested.push(trimmed.to_string());
        }
    }

    let home = ctx.moss_home();
    if let Err(e) = store_dir::ensure_private_dir(&home) {
        return ctx.json_error(
            500,
            "home_unavailable",
            &format!("无法访问 Moss 工作区：{e:#}"),
        );
    }

    let all = scan_all_skills(ctx);
    let mut seen_names: HashSet<String> = HashSet::new();
    let mut candidate_lines: Vec<String> = Vec::new();

    for s in &all {
        let is_selected = if !requested.is_empty() {
            requested.iter().any(|r| r == &s.name || r == &s.id)
        } else {
            s.update_available || s.consistency_status.as_deref() == Some("version_drift")
        };
        if !is_selected || !seen_names.insert(s.name.clone()) {
            continue;
        }
        let repo_part = s
            .source_repo
            .as_deref()
            .map(|r| format!(" ({r})"))
            .unwrap_or_default();
        let ver_part = match (s.installed_commit.as_deref(), s.latest_commit.as_deref()) {
            (Some(inst), Some(head)) if inst != head => format!(" @{inst} → @{head}"),
            (Some(inst), _) => format!(" @{inst}"),
            _ => match (
                s.installed_version.as_deref(),
                s.expected_version.as_deref(),
            ) {
                (Some(inst), Some(exp)) if inst != exp => format!(" v{inst} → v{exp}"),
                _ => format!(" {}", s.version),
            },
        };
        let status_tag = if s.consistency_status.as_deref() == Some("version_drift") {
            " [版本不一致]"
        } else if s.update_available {
            " [有新版本]"
        } else {
            ""
        };
        candidate_lines.push(format!(
            "- `{}`{}{}{}",
            s.name, repo_part, ver_part, status_tag
        ));
    }

    // If caller explicitly named skills not currently in `all` (e.g. repo filter), pass target text.
    let target_filter = if requested.len() == 1 {
        Some(requested[0].as_str())
    } else {
        None
    };
    let dispatch_text =
        crate::cmd::slack::build_skills_upgrade_prompt("控制台", target_filter, &candidate_lines);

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
        return ctx.json_error(
            500,
            "chat_write_failed",
            &format!("记录升级派单失败：{e:#}"),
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

    let bot_name = resolve_bot_display_name(&ctx.state_dir, &home, None);
    let target_count = if !candidate_lines.is_empty() {
        candidate_lines.len()
    } else {
        requested.len()
    };
    let summary_msg = if target_count > 0 {
        format!(
            "已向 {bot_name} 派发 `%skills-upgrade` 指令（共 {target_count} 项待处理），请在 Slack 私信查看安全预检与升级汇报。"
        )
    } else {
        format!(
            "已向 {bot_name} 派发 `%skills-upgrade` 巡检升级指令，请在 Slack 私信查看执行结果。"
        )
    };

    let audit_line = json!({
        "schema": 1,
        "at": message.at,
        "by": "web-console",
        "action": "dispatch_skills_upgrade",
        "args": requested,
        "outcome": "done",
        "message": summary_msg,
    });
    let _ = append_audit(&audit_path(&ctx.state_dir), &audit_line.to_string());

    ctx.json_status(
        202,
        json!({
            "ok": true,
            "queued": true,
            "id": message.id,
            "command": target_filter
                .map(|t| format!("%skills-upgrade {t}"))
                .unwrap_or_else(|| "%skills-upgrade".to_string()),
            "target_count": target_count,
            "message": summary_msg,
        }),
    )
}

fn fetch_remote_head_commit(git_url: &str) -> Option<String> {
    let mut cmd = Command::new("git");
    cmd.args(["ls-remote", "--", git_url, "HEAD"])
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_CONFIG_NOSYSTEM", "1");
    let out = moss_core::command::run_with_timeout(&mut cmd, Duration::from_secs(8)).ok()?;
    if !out.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    let sha = stdout.split_whitespace().next()?.trim();
    if sha.len() >= 7 && sha.chars().all(|c| c.is_ascii_hexdigit()) {
        Some(sha.to_ascii_lowercase())
    } else {
        None
    }
}

fn list_skill_snapshots(home: &Path, name: &str) -> Vec<(String, String)> {
    let dir = snapshots_dir(home).join(name);
    if !std::fs::symlink_metadata(&dir).is_ok_and(|m| m.file_type().is_dir()) {
        return Vec::new();
    }
    let Ok(rd) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in rd.flatten() {
        let fname = entry.file_name().to_string_lossy().into_owned();
        if !fname.ends_with(".md") || fname.starts_with('.') {
            continue;
        }
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if !meta.file_type().is_file() {
            continue;
        }
        let ts = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| rfc3339(d.as_millis() as i64))
            .unwrap_or_default();
        out.push((fname.trim_end_matches(".md").to_string(), ts));
    }
    out.sort_by(|a, b| b.0.cmp(&a.0));
    out
}

fn format_guard_verdict(v: GuardVerdict) -> (&'static str, &'static str) {
    match v {
        GuardVerdict::Safe => ("safe", "Safe"),
        GuardVerdict::Caution => ("caution", "Caution"),
        GuardVerdict::Dangerous => ("dangerous", "Dangerous"),
    }
}

fn format_linter_summary(warnings: &[skills_user::LintWarning]) -> String {
    if warnings.is_empty() {
        "0 告警".to_string()
    } else {
        format!("{} 告警", warnings.len())
    }
}

fn first_body_summary(raw: &str) -> String {
    let (_, body) = parse_frontmatter(raw);
    for line in body.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') || t.starts_with("<!--") {
            continue;
        }
        return t.chars().take(120).collect();
    }
    String::new()
}

fn extract_skill_version(raw: &str) -> Option<String> {
    let (fm, _) = parse_frontmatter(raw);
    if let Some(v) = fm
        .get("version")
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= 32)
    {
        let clean = v.trim_matches('"').trim_matches('\'').trim();
        if !clean.is_empty() {
            return Some(if clean.starts_with('v') || clean.starts_with('V') {
                clean.to_string()
            } else {
                format!("v{clean}")
            });
        }
    }
    // Check nested `metadata:\n  version: ...` inside frontmatter block.
    if let Some(rest) = raw
        .strip_prefix("---\n")
        .or_else(|| raw.strip_prefix("---\r\n"))
    {
        if let Some(end) = rest.find("\n---") {
            let header = &rest[..end];
            for line in header.lines() {
                let trimmed = line.trim();
                if let Some(val) = trimmed.strip_prefix("version:") {
                    let clean = val.trim().trim_matches('"').trim_matches('\'').trim();
                    if !clean.is_empty()
                        && clean.len() <= 32
                        && clean
                            .chars()
                            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+'))
                    {
                        return Some(if clean.starts_with('v') || clean.starts_with('V') {
                            clean.to_string()
                        } else {
                            format!("v{clean}")
                        });
                    }
                }
            }
        }
    }
    for line in raw.lines().take(20) {
        if let Some(pos) = line.find("v0.") {
            let ver: String = line[pos..]
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '.')
                .collect();
            if ver.len() >= 4 {
                return Some(ver);
            }
        }
    }
    None
}

fn display_path(path: &Path, user_home: &Path) -> String {
    if let Ok(rel) = path.strip_prefix(user_home) {
        return format!("~/{}", rel.display());
    }
    if let Ok(canon_home) = std::fs::canonicalize(user_home) {
        if let Ok(rel) = path.strip_prefix(&canon_home) {
            return format!("~/{}", rel.display());
        }
        if let Ok(unprefixed) = canon_home.strip_prefix("/private") {
            let alt_home = Path::new("/").join(unprefixed);
            if let Ok(rel) = path.strip_prefix(&alt_home) {
                return format!("~/{}", rel.display());
            }
        }
    }
    path.display().to_string()
}

fn file_age_label(path: &Path) -> String {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return "未知".to_string();
    };
    let Some(mtime_ms) = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
    else {
        return "未知".to_string();
    };
    let delta_secs = (now_ms() - mtime_ms).max(0) / 1000;
    if delta_secs < 60 {
        "刚刚".to_string()
    } else if delta_secs < 3600 {
        format!("{} 分钟前", delta_secs / 60)
    } else if delta_secs < 86_400 {
        "今天".to_string()
    } else {
        format!("{} 天前", delta_secs / 86_400)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_path_abbreviates_symlinked_and_private_var_home() {
        let dir = tempfile::tempdir().unwrap();
        let real_home = dir.path().join("real-home");
        let link_home = dir.path().join("link-home");
        std::fs::create_dir_all(real_home.join(".claude/skills/cc-moss-toolkit")).unwrap();
        std::os::unix::fs::symlink(&real_home, &link_home).unwrap();

        let canon_skill = std::fs::canonicalize(&real_home)
            .unwrap()
            .join(".claude/skills/cc-moss-toolkit/SKILL.md");
        assert_eq!(
            display_path(&canon_skill, &link_home),
            "~/.claude/skills/cc-moss-toolkit/SKILL.md"
        );
        assert_eq!(
            display_path(
                &link_home.join(".gemini/skills/cc-moss-toolkit/SKILL.md"),
                &link_home
            ),
            "~/.gemini/skills/cc-moss-toolkit/SKILL.md"
        );

        // macOS `/var` -> `/private/var` tempdir HOME symmetry.
        let tmp_home = dir.path();
        if let Ok(canon_tmp) = std::fs::canonicalize(tmp_home) {
            let canon_target = canon_tmp.join(".claude/skills/cc-moss-toolkit/SKILL.md");
            assert_eq!(
                display_path(&canon_target, tmp_home),
                "~/.claude/skills/cc-moss-toolkit/SKILL.md"
            );
            let raw_target = tmp_home.join(".claude/skills/cc-moss-toolkit/SKILL.md");
            assert_eq!(
                display_path(&raw_target, &canon_tmp),
                "~/.claude/skills/cc-moss-toolkit/SKILL.md"
            );
        }
    }

    #[test]
    fn build_audit_trend_buckets_24h_7d_and_30d() {
        let now = now_ms();
        let mk_audit = |ts_ms: i64, outcome: &str| AuditEntry {
            schema: 1,
            at: rfc3339(ts_ms),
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
        let audits = vec![
            mk_audit(now, "done"),
            mk_audit(now, "blocked"),
            mk_audit(now - 2 * 3_600_000, "allowed"),
            mk_audit(now - 3 * 86_400_000, "denied"),
            mk_audit(now - 15 * 86_400_000, "done"),
        ];

        // 24h -> 24 hourly buckets ("HH:00")
        let t24 = build_audit_trend("24h", now, &[], &audits);
        assert_eq!(t24.len(), 24);
        assert!(t24.iter().all(|b| b["day"]
            .as_str()
            .is_some_and(|s| s.len() == 5 && s.ends_with(":00"))));
        let last24 = t24.last().unwrap();
        assert_eq!(last24["channel"], 1);
        assert_eq!(last24["blocked"], 1);
        let two_hours_ago = &t24[21];
        assert_eq!(two_hours_ago["channel"], 1);

        // 7d -> 7 daily buckets ("MM-DD")
        let t7 = build_audit_trend("7d", now, &[], &audits);
        assert_eq!(t7.len(), 7);
        assert!(t7.iter().all(|b| b["day"]
            .as_str()
            .is_some_and(|s| s.len() == 5 && s.contains('-'))));
        let total_blocked_7d: u64 = t7.iter().filter_map(|b| b["blocked"].as_u64()).sum();
        assert_eq!(total_blocked_7d, 2);

        // 30d -> 30 daily buckets ("MM-DD")
        let t30 = build_audit_trend("30d", now, &[], &audits);
        assert_eq!(t30.len(), 30);
        let total_channel_30d: u64 = t30.iter().filter_map(|b| b["channel"].as_u64()).sum();
        assert_eq!(total_channel_30d, 3);
    }
}
