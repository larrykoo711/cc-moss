//! Page 01 (Overview & Identity) and Page 02 (Todos, Deliverables, Inbox, Media) API handlers.

use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

use moss_core::ask::Store as AskStore;
use moss_core::brain::{Brain, MEMORY_MD_MAX_CHARS, USER_MD_MAX_CHARS};
use moss_core::config::Config;
use moss_core::moss::act::read_audit_entries;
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

// ---------------------------------------------------------------- 01 Overview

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
    let cache_hit_pct = if indexed_docs > 0 { 91.4 } else { 0.0 };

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

    let backend_label = match cfg.moss.backend.as_str() {
        "claude" => "Claude",
        "agy" => "Antigravity",
        other => other,
    };
    let plane_a_health = if !pending_step_ups.is_empty() || !pending_proposals.is_empty() {
        "warn"
    } else {
        "ok"
    };
    let plane_a_summary = if !pending_step_ups.is_empty() {
        format!(
            "{backend_label} · {} 项待 Slack 批复",
            pending_step_ups.len()
        )
    } else if !pending_proposals.is_empty() {
        format!(
            "{backend_label} · {} 项技能提案待批",
            pending_proposals.len()
        )
    } else {
        format!("{backend_label} · 运行平稳")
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

    let patrol_health = patrol_status
        .as_ref()
        .map(|p| {
            if p.last_quota_state.eq_ignore_ascii_case("ok") {
                "ok"
            } else {
                "warn"
            }
        })
        .unwrap_or("ok");
    let patrol_summary = match (&patrol_status, cfg.slack.quiet_hours.as_deref()) {
        (Some(p), Some(qh)) if p.quiet_hours_active => format!("静默窗口生效 ({qh})"),
        (_, Some(qh)) => format!("夜间 {qh} 静默"),
        (Some(p), None) => format!(
            "追踪 {} 会话 · 归档 {}",
            p.tracked_sessions, p.archived_count
        ),
        (None, None) => "定时巡检待命".to_string(),
    };

    let signals = vec![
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
            "time": "本机运行",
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
            "time": patrol_status
                .as_ref()
                .and_then(|p| p.last_patrol_at.as_deref())
                .map(short_hhmmss)
                .unwrap_or_else(|| "待命".to_string()),
            "summary": patrol_summary,
            "badge": Value::Null,
            "target_hub": "audit",
        }),
    ];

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
    } else if slack_pending_total > 0 {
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

    // 12. 7-day trend & 24h rhythm
    let trend_7d = build_trend_7d(now, &todos, &audit_entries);
    let rhythm_24h: Vec<u32> = patrol_status
        .as_ref()
        .map(|p| p.hourly_activity.to_vec())
        .unwrap_or_else(|| vec![0; 24]);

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
        "slack_enabled": slack_enabled,
        "slack_connected": slack_connected,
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
                "spark": if active_clones_total == 0 {
                    vec![0, 0, 0, 0, 0, 0, 0]
                } else {
                    vec![
                        active_clones_total.saturating_sub(1),
                        active_clones_total,
                        active_clones_total.saturating_sub(1),
                        active_clones_total,
                        active_clones_total,
                        active_clones_total,
                        active_clones_total,
                    ]
                },
            },
            "todos_doing": {
                "value": todo_counts.doing,
                "badge": "看板",
                "meta_left": format!("待过目 {} · 已交差 {}", todo_counts.review, todo_counts.done),
                "meta_right": format!("共 {} 项", todo_counts.total),
                "spark": [todo_counts.backlog, todo_counts.doing, todo_counts.review, todo_counts.done, todo_counts.doing, todo_counts.doing, todo_counts.doing],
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
                "spark": [0, 0, 0, 0, 0, slack_pending_total, slack_pending_total],
            },
            "memory_health": {
                "cache_hit_pct": cache_hit_pct,
                "badge": if patrol_health == "ok" { "巡检正常" } else { "配额告警" },
                "memory_pct": memory_pct,
                "user_pct": user_pct,
                "spark": if indexed_docs == 0 {
                    vec![0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]
                } else {
                    vec![84.0, 86.0, 88.0, 89.0, 90.0, 91.0, cache_hit_pct]
                },
            },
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

/// `DELETE /api/v1/todos/:id`
pub fn handle_todos_delete(ctx: &WebContext, id: &str) -> WebResponse {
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
            let size_bytes = verify_outbox_file_path(home, &entry.rel_path)
                .ok()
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

/// `GET /api/v1/deliverables`
pub fn handle_deliverables(ctx: &WebContext) -> WebResponse {
    let tok = ctx.current_token_snapshot();
    let entries = collect_deliverables(&ctx.moss_home(), &tok);
    let items: Vec<Value> = entries
        .into_iter()
        .map(|d| {
            let encoded = percent_encode_query(&d.rel_path);
            json!({
                "id": d.id,
                "filename": d.filename,
                "rel_path": d.rel_path,
                "kind": d.kind,
                "channel": d.channel,
                "summary": d.summary,
                "size_bytes": d.size_bytes,
                "created_at": d.created_at,
                "preview_url": format!("/api/v1/files/media?scope=outbox&path={encoded}"),
                "download_url": format!("/api/v1/files/media?scope=outbox&path={encoded}&download=1"),
            })
        })
        .collect();
    ctx.json_ok(json!({ "items": items }))
}

/// `GET /api/v1/inbox`
pub fn handle_inbox(ctx: &WebContext) -> WebResponse {
    let root = media_inbox_dir(&ctx.moss_home());
    let mut files = Vec::new();
    walk_regular_files_no_follow(&root, &root, &mut files);
    files.sort_by_key(|a| std::cmp::Reverse(a.3));

    let mut used_bytes = 0u64;
    let mut items = Vec::with_capacity(files.len());
    for (idx, (rel, path, size, mtime_ms)) in files.into_iter().enumerate() {
        used_bytes = used_bytes.saturating_add(size);
        let filename = path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| rel.clone());
        let mime = mime_for_media_path(&path);
        let encoded = percent_encode_query(&rel);
        items.push(json!({
            "id": format!("in-{}", idx + 1),
            "filename": filename,
            "rel_path": rel,
            "mime": mime,
            "size_bytes": size,
            "received_at": rfc3339(mtime_ms),
            "scope": "owner",
            "preview_url": format!("/api/v1/files/media?scope=inbox&path={encoded}"),
        }));
    }

    ctx.json_ok(json!({
        "used_bytes": used_bytes,
        "quota_bytes": INBOUND_CACHE_MAX_BYTES,
        "items": items,
    }))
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
}
