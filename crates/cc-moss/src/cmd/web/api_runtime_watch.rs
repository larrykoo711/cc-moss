//! Runtime & Watch Inspector Web Console APIs:
//! - `GET  /api/v1/runtime/watch`            (read-only snapshot of runtimes, 5 watches, disk & hygiene)
//! - `POST /api/v1/runtime/check`            (CSRF: live upstream version check + watch refresh)
//! - `POST /api/v1/runtime/reconcile`        (CSRF: safe idempotent hooks / `t` alias / toolkit reconcile)
//! - `POST /api/v1/runtime/dispatch-upgrade` (CSRF: enqueue `%runtime-upgrade` to moss-kube inbox; NEVER `FROM_YOU`)

use moss_core::config::Config;
use moss_core::moss::act::{append_audit, audit_path};
use moss_core::moss::{chat, inbox};
use moss_core::proactive::{
    read_patrol_status, read_watch_status, write_watch_status, WatchModuleStatus,
    WatchStatusSnapshot, WATCH_STATUS_SCHEMA,
};
use moss_core::slot::{now_ms, rfc3339};
use moss_core::store_dir;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::cmd::runtime::{
    probe_disk_space, probe_env_hygiene, probe_runtime_inventory, read_version_cache,
    refresh_upstream_version_cache, DiskHealth, EnvHygiene, RuntimeItem,
};
use crate::cmd::setup;

use super::api_overview_todos::resolve_bot_display_name;
use super::{WebContext, WebResponse};

pub fn build_watch_modules(
    ctx: &WebContext,
    runtimes: &[RuntimeItem],
    disk: &DiskHealth,
    hygiene: &EnvHygiene,
    cfg: &Config,
    now_iso: &str,
) -> Vec<WatchModuleStatus> {
    let patrol = read_patrol_status(&ctx.state_dir);
    let persisted = read_watch_status(&ctx.state_dir);
    let prev_ts = |id: &str| -> Option<String> {
        persisted
            .as_ref()
            .and_then(|s| s.modules.iter().find(|m| m.id == id))
            .and_then(|m| m.last_run_at.clone())
    };

    // 1. Session Lifecycle Watch (5s)
    let session_status = if let Some(ref p) = patrol {
        WatchModuleStatus {
            id: "session_lifecycle".to_string(),
            label: "会话生命周期巡检".to_string(),
            cadence: "5s".to_string(),
            status: "ok".to_string(),
            last_run_at: p
                .last_patrol_at
                .clone()
                .or_else(|| Some(p.updated_at.clone())),
            summary: format!(
                "跟踪 {} 个会话 · 提醒 {} 次 · 自动归档 {} 次",
                p.tracked_sessions, p.nudged_count, p.archived_count
            ),
            detail: Some("5s 回合完成去抖 · 5m 卡死检测 · 2h 离线自动归档".to_string()),
        }
    } else {
        WatchModuleStatus {
            id: "session_lifecycle".to_string(),
            label: "会话生命周期巡检".to_string(),
            cadence: "5s".to_string(),
            status: "idle".to_string(),
            last_run_at: prev_ts("session_lifecycle"),
            summary: "等待巡检心跳写入".to_string(),
            detail: Some("仅在 Host 模式下激活全量回合与卡死巡检".to_string()),
        }
    };

    // 2. Runtime Binary & Upgrade Watch (60s local / 6h upstream)
    let unlinked_total: usize = runtimes.iter().map(|r| r.unlinked_sessions).sum();
    let stale_total: usize = runtimes.iter().map(|r| r.stale_sessions).sum();
    let cron_prot_total: usize = runtimes.iter().map(|r| r.cron_protected_sessions).sum();
    let missing_count = runtimes.iter().filter(|r| !r.installed).count();
    let updates_count = runtimes.iter().filter(|r| r.update_available).count();

    let (rt_status, rt_summary) = if unlinked_total > 0 {
        (
            "alert",
            format!(
                "{unlinked_total} 个会话运行已删除二进制（{cron_prot_total} 个含内存 cron 受保护）"
            ),
        )
    } else if missing_count > 0 {
        ("warn", format!("{missing_count} 项运行时缺失或未安装"))
    } else if updates_count > 0 {
        (
            "warn",
            format!("检测到 {updates_count} 项运行时有上游新版本"),
        )
    } else if stale_total > 0 {
        (
            "warn",
            format!("{stale_total} 个会话仍在跑旧版 .old 二进制"),
        )
    } else {
        ("ok", "全部运行时版本与会话二进制一致".to_string())
    };
    let rt_detail = format!(
        "升级策略：{} · 维护窗：{} · Claude 自升抑制：{}",
        match cfg.runtime.auto_upgrade {
            moss_core::config::RuntimeAutoUpgradeMode::Notify => "主动检测 + Slack 确认",
            moss_core::config::RuntimeAutoUpgradeMode::Window =>
                "维护窗半自动（0忙碌 & 0内存cron）",
            moss_core::config::RuntimeAutoUpgradeMode::Off => "仅手动",
        },
        cfg.runtime
            .maintenance_window
            .as_deref()
            .unwrap_or("未设置"),
        if cfg.runtime.disable_claude_autoupdater {
            "开启"
        } else {
            "默认"
        }
    );
    let runtime_watch = WatchModuleStatus {
        id: "runtime_binary".to_string(),
        label: "运行时二进制与版本巡检".to_string(),
        cadence: "60s / 6h".to_string(),
        status: rt_status.to_string(),
        last_run_at: Some(now_iso.to_string()),
        summary: rt_summary,
        detail: Some(rt_detail),
    };

    // 3. Environment Hygiene Watch (10m)
    let hygiene_summary = if hygiene.issues.is_empty() {
        "Hooks、t 别名、单源 skills.json 与 ~/Documents TCC 全部正常".to_string()
    } else {
        format!(
            "发现 {} 项环境问题：{}",
            hygiene.issues.len(),
            hygiene.issues[0]
        )
    };
    let env_watch = WatchModuleStatus {
        id: "env_hygiene".to_string(),
        label: "环境卫生与权限巡检".to_string(),
        cadence: "10m".to_string(),
        status: hygiene.status.clone(),
        last_run_at: Some(now_iso.to_string()),
        summary: hygiene_summary,
        detail: Some(format!(
            "Claude hooks: {} · AGY hooks: {} · Toolkit: {} · TCC: {}",
            hygiene.claude_hooks, hygiene.agy_hooks, hygiene.toolkit_detail, hygiene.tcc_detail
        )),
    };

    // 4. Disk & Resource Watch (10m)
    let disk_status = match disk.level.as_str() {
        "urgent" => "alert",
        "warn" => "warn",
        _ => "ok",
    };
    let disk_watch = WatchModuleStatus {
        id: "disk_resource".to_string(),
        label: "磁盘与资源预警巡检".to_string(),
        cadence: "10m".to_string(),
        status: disk_status.to_string(),
        last_run_at: Some(now_iso.to_string()),
        summary: disk.summary.clone(),
        detail: disk.hint.clone().or_else(|| {
            Some(format!(
                "预警阈值 <{} GiB · 紧急阈值 <{} GiB",
                cfg.runtime.disk_warn_gib, cfg.runtime.disk_urgent_gib
            ))
        }),
    };

    // 5. Quota & Skills Watch (5m / 24h)
    let skills_cache_path = ctx
        .state_dir
        .join("daemon")
        .join("skill-updates-cache.json");
    let skills_checked_at = std::fs::read_to_string(&skills_cache_path)
        .ok()
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .and_then(|v| {
            v.get("checked_at")
                .and_then(|c| c.as_str())
                .map(str::to_string)
        });
    let quota_watch = WatchModuleStatus {
        id: "quota_skills".to_string(),
        label: "配额限流与技能更新巡检".to_string(),
        cadence: "5m / 24h".to_string(),
        status: "ok".to_string(),
        last_run_at: skills_checked_at
            .clone()
            .or_else(|| prev_ts("quota_skills")),
        summary: match skills_checked_at {
            Some(ref ts) => format!(
                "API 限流监听中 · 技能上次上游核查：{}",
                ts.replace('T', " ").chars().take(19).collect::<String>()
            ),
            None => "API 限流监听中 · 尚未执行第三方技能上游核查".to_string(),
        },
        detail: Some("5m 滑动窗 429/5xx 突发告警 · 每日自动刷新第三方 Skills 缓存".to_string()),
    };

    vec![
        session_status,
        runtime_watch,
        env_watch,
        disk_watch,
        quota_watch,
    ]
}

fn build_watch_response_json(ctx: &WebContext) -> Value {
    let cfg = Config::load_from(&ctx.cfg_path).unwrap_or_default();
    let now_iso = rfc3339(now_ms());
    let (runtimes, _report) = probe_runtime_inventory(&ctx.state_dir);
    let disk = probe_disk_space(&cfg.runtime);
    let hygiene = probe_env_hygiene();
    let cache = read_version_cache(&ctx.state_dir);
    let modules = build_watch_modules(ctx, &runtimes, &disk, &hygiene, &cfg, &now_iso);

    let alert_count = modules
        .iter()
        .filter(|m| m.status == "alert" || m.status == "warn")
        .count();

    json!({
        "updated_at": now_iso,
        "checked_at": cache.checked_at,
        "auto_upgrade": cfg.runtime.auto_upgrade.as_str(),
        "maintenance_window": cfg.runtime.maintenance_window,
        "disable_claude_autoupdater": cfg.runtime.disable_claude_autoupdater,
        "alert_count": alert_count,
        "runtimes": runtimes,
        "disk": disk,
        "hygiene": hygiene,
        "watches": modules,
    })
}

/// `GET /api/v1/runtime/watch`
pub fn handle_runtime_watch(ctx: &WebContext) -> WebResponse {
    ctx.json_ok(build_watch_response_json(ctx))
}

/// `POST /api/v1/runtime/check`
pub fn handle_runtime_check(ctx: &WebContext) -> WebResponse {
    let _ = refresh_upstream_version_cache(&ctx.state_dir);
    let cfg = Config::load_from(&ctx.cfg_path).unwrap_or_default();
    let now_iso = rfc3339(now_ms());
    let (runtimes, _report) = probe_runtime_inventory(&ctx.state_dir);
    let disk = probe_disk_space(&cfg.runtime);
    let hygiene = probe_env_hygiene();
    let modules = build_watch_modules(ctx, &runtimes, &disk, &hygiene, &cfg, &now_iso);

    let snap = WatchStatusSnapshot {
        schema: WATCH_STATUS_SCHEMA,
        updated_at: now_iso.clone(),
        mode: cfg.moss.mode.as_str().to_string(),
        auto_upgrade: cfg.runtime.auto_upgrade.as_str().to_string(),
        maintenance_window: cfg.runtime.maintenance_window.clone(),
        modules: modules.clone(),
    };
    let _ = write_watch_status(&ctx.state_dir, &snap);

    let updates = runtimes.iter().filter(|r| r.update_available).count();
    let unlinked: usize = runtimes.iter().map(|r| r.unlinked_sessions).sum();
    let msg = if unlinked > 0 {
        format!("复检完成：发现 {unlinked} 个已删除二进制会话，请按提示处理。")
    } else if updates > 0 {
        format!("复检完成：检测到 {updates} 项运行时有上游新版本。")
    } else {
        "复检完成：全部运行时与环境巡检状态已更新。".to_string()
    };

    let mut payload = build_watch_response_json(ctx);
    payload["message"] = json!(msg);
    ctx.json_ok(payload)
}

/// `POST /api/v1/runtime/reconcile`
pub fn handle_runtime_reconcile(ctx: &WebContext) -> WebResponse {
    match setup::reconcile_quiet() {
        Ok(updated) => {
            let msg = if updated.is_empty() {
                "环境对账完成：Hooks、别名软链与单源技能均已是最新状态。".to_string()
            } else {
                format!("环境对账完成：已自动修复 {} 项配置/软链。", updated.len())
            };
            let audit_line = json!({
                "schema": 1,
                "at": rfc3339(now_ms()),
                "by": "web-console",
                "action": "reconcile_runtime_env",
                "args": [],
                "outcome": "done",
                "message": msg,
            });
            let _ = append_audit(&audit_path(&ctx.state_dir), &audit_line.to_string());
            let mut payload = build_watch_response_json(ctx);
            payload["ok"] = json!(true);
            payload["updated"] = json!(updated);
            payload["message"] = json!(msg);
            ctx.json_ok(payload)
        }
        Err(e) => ctx.json_error(500, "reconcile_failed", &format!("环境对账失败：{e:#}")),
    }
}

#[derive(Deserialize, Default)]
struct DispatchRuntimeUpgradeBody {
    #[serde(default)]
    target: Option<String>,
}

/// `POST /api/v1/runtime/dispatch-upgrade`: hand `%runtime-upgrade [target]` to `moss-kube`.
/// Security: NEVER writes `chat::FROM_YOU` or `user-say.txt`.
pub fn handle_runtime_dispatch_upgrade(ctx: &WebContext, body: &[u8]) -> WebResponse {
    let input: DispatchRuntimeUpgradeBody = if body.is_empty() {
        DispatchRuntimeUpgradeBody::default()
    } else {
        match serde_json::from_slice(body) {
            Ok(v) => v,
            Err(e) => return ctx.json_error(400, "invalid_json", &format!("Invalid JSON: {e}")),
        }
    };

    let target = input
        .target
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase);
    if let Some(ref t) = target {
        if !matches!(t.as_str(), "all" | "claude" | "agy") {
            return ctx.json_error(400, "invalid_target", "target 仅支持 all、claude 或 agy");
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

    let (runtimes, _report) = probe_runtime_inventory(&ctx.state_dir);
    let summary_lines: Vec<String> = runtimes
        .iter()
        .filter(|r| matches!(r.id.as_str(), "claude" | "agy" | "tmux"))
        .map(|r| {
            format!(
                "- `{}`: {}（当前 {}{}，旧版会话 {}，已删除会话 {}，含内存 cron 受保护 {}）",
                r.id,
                r.status_label,
                r.version.as_deref().unwrap_or("未安装"),
                r.latest_version
                    .as_deref()
                    .map(|l| format!(" / 最新 {l}"))
                    .unwrap_or_default(),
                r.stale_sessions,
                r.unlinked_sessions,
                r.cron_protected_sessions
            )
        })
        .collect();

    let target_arg = target.as_deref().filter(|t| *t != "all");
    let dispatch_text =
        crate::cmd::slack::build_runtime_upgrade_prompt("控制台", target_arg, &summary_lines);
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
        return ctx.json_error(500, "chat_write_failed", &format!("记录派单失败：{e:#}"));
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
    let cmd_str = target_arg
        .map(|t| format!("%runtime-upgrade {t}"))
        .unwrap_or_else(|| "%runtime-upgrade".to_string());
    let summary_msg = format!(
        "已向 {bot_name} 派发 `{cmd_str}` 安全升级指令，请在 Slack 私信查看验签、重启与汇报结果。"
    );
    let audit_line = json!({
        "schema": 1,
        "at": message.at,
        "by": "web-console",
        "action": "dispatch_runtime_upgrade",
        "args": target.into_iter().collect::<Vec<_>>(),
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
            "command": cmd_str,
            "message": summary_msg,
        }),
    )
}
