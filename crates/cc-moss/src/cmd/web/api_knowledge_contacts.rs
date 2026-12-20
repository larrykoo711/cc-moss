//! Page 03 (Knowledge: Memory Atlas + Persona) and Page 04 (Contacts + Audited Private Notes Reveal).

use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::UNIX_EPOCH;

use moss_core::brain::channels::{get_channel_meta, upsert_channel_roles};
use moss_core::brain::contacts::{
    compute_local_time, get_contact, infer_tz_offset_secs, list_contacts, normalize_language,
    normalize_mbti, normalize_mbti_confidence, normalize_tags, upsert_contact, ContactCard,
    ContactUpdate,
};
use moss_core::brain::scope::{
    effective_scope, infer_title, parse_frontmatter, CallerScope, DocScope,
};
use moss_core::brain::{
    temporal_decay_factor, validate_channel_id, validate_user_id, Brain, DECAY_FLOOR,
    DECAY_HALF_LIFE_DAYS, EVERGREEN_DECAY_FLOOR, MEMORY_MD_MAX_CHARS, USER_MD_MAX_CHARS,
};
use moss_core::config::{
    save_dream_config_to_path, save_persona_dials_to_path, Config, DreamConfig, PersonaDials,
};
use moss_core::fs_atomic::write_atomic_private;
use moss_core::moss::act::{append_audit, audit_path};
use moss_core::moss::dream::{
    evaluate_dream_eligibility, DreamGateInput, DreamModuleId, DreamStore,
};
use moss_core::moss::home::{workers_root_dir, USER_DIRS};
use moss_core::network::{read_status as read_network_status, NetworkPhase};
use moss_core::proactive::read_workers_status;
use moss_core::slack::api::BOT_AVATAR_MAX_BYTES;
use moss_core::slot::{now_ms, rfc3339};
use serde::Deserialize;
use serde_json::{json, Value};

use super::api_overview_todos::{
    compute_index_coverage_pct, enqueue_web_console_dispatch, resolve_bot_display_name,
};
use super::auth::scrub_secrets;
use super::{read_regular_text_no_follow, url_query_param, WebContext, WebResponse};

const MAX_DOC_BYTES: usize = 256 * 1024;

// ---------------------------------------------------------------- 03 Knowledge — Memory Atlas

/// `GET /api/v1/knowledge/memory?scope=owner|channel:<cid>&category=...&q=...`
///
/// SECURITY INVARIANT: When `scope=channel:<cid>` (or `shared`), ANY document whose
/// effective scope is NOT permitted by `CallerScope` MUST be returned with
/// `"locked": true, "body": null` — NEVER transmit private text or match `q` against
/// the hidden private body over the wire.
pub fn handle_knowledge_memory(ctx: &WebContext, query: &str) -> WebResponse {
    let scope_raw = url_query_param(query, "scope").unwrap_or_else(|| "owner".to_string());
    let caller_scope = match CallerScope::parse(&scope_raw) {
        Ok(s) => s,
        Err(e) => return ctx.json_error(400, "invalid_scope", &format!("{e:#}")),
    };
    let category_filter = url_query_param(query, "category")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && s != "全部");
    let q_filter = url_query_param(query, "q")
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty());

    let home = ctx.moss_home();
    let tok = ctx.current_token_snapshot();
    let now = now_ms();

    let available_channels: Vec<Value> = list_channel_metas(&home)
        .into_iter()
        .map(|ch| {
            json!({
                "id": ch.channel_id,
                "name": format!("#{}", ch.name.trim_start_matches('#')),
            })
        })
        .collect();

    let memory_chars = read_regular_text_no_follow(&home.join("MEMORY.md"), MAX_DOC_BYTES)
        .map(|s| s.chars().count())
        .unwrap_or(0);
    let user_chars = read_regular_text_no_follow(&home.join("USER.md"), MAX_DOC_BYTES)
        .map(|s| s.chars().count())
        .unwrap_or(0);
    let brain_status = Brain::open(&home).and_then(|b| b.status()).ok();
    let indexed_docs = brain_status.as_ref().map(|s| s.indexed_docs).unwrap_or(0);
    let cache_hit_pct = compute_index_coverage_pct(&home, brain_status.as_ref());
    let brain_pillars = json!({
        "persona": brain_status.as_ref().map(|s| s.persona_count).unwrap_or(0),
        "roles": brain_status.as_ref().map(|s| s.role_count).unwrap_or(0),
        "decisions": brain_status.as_ref().map(|s| s.decision_count).unwrap_or(0),
        "journal": brain_status.as_ref().map(|s| s.journal_count).unwrap_or(0),
        "threads": brain_status.as_ref().map(|s| s.thread_count).unwrap_or(0),
        "memory": brain_status.as_ref().map(|s| s.memory_count).unwrap_or(0),
        "knowledge": brain_status.as_ref().map(|s| s.kb_count).unwrap_or(0),
        "contacts": brain_status.as_ref().map(|s| s.contact_count).unwrap_or(0),
        "channels": brain_status.as_ref().map(|s| s.channel_count).unwrap_or(0),
        "db_size_bytes": brain_status.as_ref().map(|s| s.db_size_bytes).unwrap_or(0),
    });

    let sources = collect_memory_files(&home);
    let mut cards = Vec::new();
    for (idx, (category, rel_path, abs_path)) in sources.into_iter().enumerate() {
        let Some(raw) = read_regular_text_no_follow(&abs_path, MAX_DOC_BYTES) else {
            continue;
        };
        let (fm, body_raw) = parse_frontmatter(&raw);
        let doc_scope = effective_scope(&rel_path, &fm);
        let allowed = caller_scope.allows(&doc_scope);

        let mtime_ns = std::fs::symlink_metadata(&abs_path)
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_nanos() as i64)
            .unwrap_or(now.saturating_mul(1_000_000));
        let floor = if rel_path.starts_with("knowledge/") {
            EVERGREEN_DECAY_FLOOR
        } else {
            DECAY_FLOOR
        };
        let freshness_pct = (temporal_decay_factor(mtime_ns, now, DECAY_HALF_LIFE_DAYS, floor)
            * 100.0)
            .round() as u32;
        let updated_at = fm
            .updated_at
            .clone()
            .unwrap_or_else(|| rfc3339(mtime_ns / 1_000_000));

        let scope_label = match &doc_scope {
            DocScope::OwnerPrivate => "owner".to_string(),
            DocScope::Shared => "shared".to_string(),
            DocScope::Channel(cid) => format!("channel:{cid}"),
        };

        // Fail-closed redaction: locked cards NEVER expose private title snippets or body over the wire.
        let (locked, title, body, tags) = if allowed {
            let inferred = infer_title(&rel_path, &fm, body_raw);
            let clean_body = scrub_secrets(body_raw.trim(), &tok);
            let clean_title = scrub_secrets(&inferred, &tok);
            (false, clean_title, Some(clean_body), fm.tags.clone())
        } else {
            let safe_title = format!("{rel_path} · 当前视角已锁定");
            (true, safe_title, None, Vec::new())
        };

        if let Some(ref cat) = category_filter {
            if category != cat.as_str() {
                continue;
            }
        }
        if let Some(ref q) = q_filter {
            let hay_title = title.to_ascii_lowercase();
            let hay_path = rel_path.to_ascii_lowercase();
            let hay_tags = tags.join(" ").to_ascii_lowercase();
            let body_match = body
                .as_deref()
                .is_some_and(|b| b.to_ascii_lowercase().contains(q));
            if !hay_title.contains(q)
                && !hay_path.contains(q)
                && !hay_tags.contains(q)
                && !body_match
            {
                continue;
            }
        }

        cards.push(json!({
            "id": format!("mem-{}", idx + 1),
            "category": category,
            "title": title,
            "rel_path": rel_path,
            "scope": scope_label,
            "locked": locked,
            "editable": !locked,
            "body": body,
            "tags": tags,
            "freshness_pct": freshness_pct,
            "updated_at": updated_at,
        }));
    }

    let response_scope = match caller_scope {
        CallerScope::OwnerPrivate => "owner".to_string(),
        CallerScope::Shared => "shared".to_string(),
        CallerScope::Channel(cid) => format!("channel:{cid}"),
    };

    ctx.json_ok(json!({
        "scope": response_scope,
        "available_channels": available_channels,
        "budgets": {
            "memory_chars": memory_chars,
            "memory_max": MEMORY_MD_MAX_CHARS,
            "user_chars": user_chars,
            "user_max": USER_MD_MAX_CHARS,
            "cache_hit_pct": cache_hit_pct,
            "indexed_docs": indexed_docs,
            "half_life_days": DECAY_HALF_LIFE_DAYS as u32,
        },
        "brain_pillars": brain_pillars,
        "categories": ["全部", "长期记忆", "主人偏好", "团队决策", "知识库", "工作日志"],
        "cards": cards,
    }))
}

fn collect_memory_files(home: &Path) -> Vec<(&'static str, String, PathBuf)> {
    let mut out = Vec::new();
    for (cat, file) in [("长期记忆", "MEMORY.md"), ("主人偏好", "USER.md")] {
        let p = home.join(file);
        if std::fs::symlink_metadata(&p).is_ok_and(|m| m.file_type().is_file()) {
            out.push((cat, file.to_string(), p));
        }
    }
    for (cat, dir_name) in [
        ("长期记忆", "memory"),
        ("团队决策", "decisions"),
        ("知识库", "knowledge"),
        ("工作日志", "journal"),
    ] {
        let dir = home.join(dir_name);
        if !std::fs::symlink_metadata(&dir).is_ok_and(|m| m.file_type().is_dir()) {
            continue;
        }
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut names = Vec::new();
        for entry in rd.flatten() {
            let fname = entry.file_name().to_string_lossy().into_owned();
            if !fname.ends_with(".md")
                || fname.starts_with('.')
                || fname.eq_ignore_ascii_case("INDEX.md")
            {
                continue;
            }
            let p = entry.path();
            if std::fs::symlink_metadata(&p).is_ok_and(|m| m.file_type().is_file()) {
                names.push((fname, p));
            }
        }
        names.sort_by(|a, b| b.0.cmp(&a.0));
        for (fname, p) in names {
            out.push((cat, format!("{dir_name}/{fname}"), p));
        }
    }
    out
}

// ---------------------------------------------------------------- 03 Knowledge — Persona

/// `GET /api/v1/knowledge/persona`
pub fn handle_knowledge_persona(ctx: &WebContext) -> WebResponse {
    let home = ctx.moss_home();
    let tok = ctx.current_token_snapshot();
    let slack_status = moss_core::slack::read_status(&ctx.state_dir);
    let bot_name = resolve_bot_display_name(&ctx.state_dir, &home, slack_status.as_ref());
    let mut cards = Vec::new();

    // 1. Top-1 Card: Workspace directory index + One-click Open in Finder
    let mut entries = Vec::new();
    for dir in USER_DIRS {
        let p = home.join(dir);
        let count = count_dir_entries_no_follow(&p);
        entries.push(json!({
            "dir": dir,
            "name": format!("{dir}/"),
            "count": count,
            "note": dir_note_zh(dir),
        }));
    }
    cards.push(json!({
        "id": "p-workspace",
        "kind": "workspace-index",
        "badge": "目录索引",
        "tone": "primary",
        "readonly": true,
        "editable": false,
        "can_open_finder": true,
        "home_display": abbreviate_home_display(&home),
        "title": format!("{bot_name} 家目录结构"),
        "body": "全部记忆、交付件、任务与自学习技能均以明文 Markdown / SQLite 保存在本机私有状态目录。",
        "entries": entries,
    }));

    // 2. IDENTITY.md (editable)
    let identity_raw = read_regular_text_no_follow(&home.join("IDENTITY.md"), MAX_DOC_BYTES)
        .unwrap_or_else(|| crate::cmd::moss::IDENTITY_MD.to_string());
    let (_, identity_body) = parse_frontmatter(&identity_raw);
    cards.push(json!({
        "id": "p-identity",
        "kind": "IDENTITY.md",
        "rel_path": "IDENTITY.md",
        "badge": "核心身份",
        "tone": "primary",
        "readonly": false,
        "editable": true,
        "title": format!("{bot_name} · 驻扎本机的数字员工"),
        "body": scrub_secrets(identity_body.trim(), &tok),
        "meta": "跨后端共享 · 支持 Markdown 编辑",
    }));

    // 3. SOUL.md (editable)
    let soul_raw = read_regular_text_no_follow(&home.join("SOUL.md"), MAX_DOC_BYTES)
        .unwrap_or_else(|| crate::cmd::moss::SOUL_MD.to_string());
    let (_, soul_body) = parse_frontmatter(&soul_raw);
    cards.push(json!({
        "id": "p-soul",
        "kind": "SOUL.md",
        "rel_path": "SOUL.md",
        "badge": "表达分寸",
        "tone": "moss",
        "readonly": false,
        "editable": true,
        "title": "行为边界与沟通气质",
        "body": scrub_secrets(soul_body.trim(), &tok),
        "meta": "支持 Markdown 编辑",
    }));

    // 4. moss-voice guidelines (built-in managed skill, read-only)
    let voice_body = read_regular_text_no_follow(
        &home.join(".claude/skills/moss-voice/SKILL.md"),
        MAX_DOC_BYTES,
    )
    .or_else(|| {
        read_regular_text_no_follow(
            &home.join(".agents/skills/moss-voice/SKILL.md"),
            MAX_DOC_BYTES,
        )
    })
    .unwrap_or_else(|| crate::cmd::moss::VOICE_SKILL.to_string());
    let (_, voice_clean) = parse_frontmatter(&voice_body);
    cards.push(json!({
        "id": "p-voice",
        "kind": "moss-voice",
        "badge": "表达规范",
        "tone": "amber",
        "readonly": true,
        "editable": false,
        "title": "moss-voice · 去 AI 腔与结论先行",
        "body": scrub_secrets(voice_clean.trim(), &tok),
        "meta": "内置托管技能 · 只读",
        "examples": [
            { "bad": "好的！我已经收到您的请求，接下来我将一步步为您分析…", "good": "结论：接口重试上限已改为 3 次，回归测试 12/12 通过。" }
        ],
    }));

    // 5. Channel role masks (`roles/*.md`, editable)
    let roles_dir = home.join("roles");
    if std::fs::symlink_metadata(&roles_dir).is_ok_and(|m| m.file_type().is_dir()) {
        if let Ok(rd) = std::fs::read_dir(&roles_dir) {
            let mut role_files: Vec<(String, PathBuf)> = rd
                .flatten()
                .filter_map(|e| {
                    let name = e.file_name().to_string_lossy().into_owned();
                    if name.ends_with(".md") && !name.starts_with('.') {
                        let p = e.path();
                        if std::fs::symlink_metadata(&p).is_ok_and(|m| m.file_type().is_file()) {
                            return Some((name, p));
                        }
                    }
                    None
                })
                .collect();
            role_files.sort_by(|a, b| a.0.cmp(&b.0));
            for (fname, path) in role_files {
                if let Some(raw) = read_regular_text_no_follow(&path, MAX_DOC_BYTES) {
                    let (_, body) = parse_frontmatter(&raw);
                    let cid = fname.trim_end_matches(".md");
                    cards.push(json!({
                        "id": format!("p-role-{cid}"),
                        "kind": "channel-role",
                        "rel_path": format!("roles/{fname}"),
                        "badge": "频道面具",
                        "tone": "neutral",
                        "readonly": false,
                        "editable": true,
                        "title": format!("roles/{fname}"),
                        "body": scrub_secrets(body.trim(), &tok),
                        "meta": format!("scope: channel:{cid}"),
                    }));
                }
            }
        }
    }

    // 6. SECURITY.md (strictly readonly — NEVER editable)
    let security_body = read_regular_text_no_follow(&home.join("SECURITY.md"), MAX_DOC_BYTES)
        .unwrap_or_else(|| crate::cmd::moss::SECURITY_MD.to_string());
    cards.push(json!({
        "id": "p-security",
        "kind": "SECURITY.md",
        "rel_path": "SECURITY.md",
        "badge": "安全底线",
        "tone": "crimson",
        "readonly": true,
        "editable": false,
        "title": "SECURITY.md · 不可篡改安全规则",
        "body": scrub_secrets(security_body.trim(), &tok),
        "meta": "受守卫保护 · 仅只读",
    }));

    let synced_from_slack = slack_status
        .as_ref()
        .is_some_and(|s| s.connected || s.bot_user_id.is_some());
    let slack_name = slack_status
        .as_ref()
        .and_then(|s| s.bot_display_name.clone().or_else(|| s.bot_name.clone()))
        .and_then(|n| crate::cmd::moss::sanitize_persona_name(&n))
        .unwrap_or_default();
    let identity_file_name =
        crate::cmd::moss::parse_identity_name_from_text(&identity_raw).unwrap_or_default();
    let identity_name_mismatch = !slack_name.is_empty()
        && !identity_file_name.is_empty()
        && !slack_name.eq_ignore_ascii_case(&identity_file_name);
    let has_legacy_moss_soul = soul_raw.contains(crate::cmd::moss::LEGACY_MOSS_SOUL_LINE);
    let detected = identity_name_mismatch || has_legacy_moss_soul;
    let cfg = Config::load_from(&ctx.cfg_path).unwrap_or_default();

    ctx.json_ok(json!({
        "cards": cards,
        "identity_drift": {
            "detected": detected,
            "slack_name": slack_name,
            "identity_file_name": identity_file_name,
            "identity_name_mismatch": identity_name_mismatch,
            "has_legacy_moss_soul": has_legacy_moss_soul,
            "synced_from_slack": synced_from_slack,
        },
        "dials": persona_dials_json(cfg.moss.persona),
    }))
}

fn persona_dials_json(dials: PersonaDials) -> Value {
    let d = dials.clamped();
    let defaults = PersonaDials::default();
    let presets: Vec<Value> = PersonaDials::PRESETS
        .iter()
        .map(|p| {
            json!({
                "id": p.id,
                "label": p.label_zh,
                "archetype": p.archetype,
                "summary": p.summary_zh,
                "honesty": p.dials.honesty,
                "humor": p.dials.humor,
                "warmth": p.dials.warmth,
                "brevity": p.dials.brevity,
            })
        })
        .collect();
    json!({
        "honesty": d.honesty,
        "humor": d.humor,
        "warmth": d.warmth,
        "brevity": d.brevity,
        "preset": d.matched_preset(),
        "defaults": {
            "honesty": defaults.honesty,
            "humor": defaults.humor,
            "warmth": defaults.warmth,
            "brevity": defaults.brevity,
        },
        "presets": presets,
    })
}

#[derive(Debug, Deserialize, Default)]
struct UpdatePersonaDialsInput {
    #[serde(default)]
    preset: Option<String>,
    #[serde(default)]
    honesty: Option<i64>,
    #[serde(default)]
    humor: Option<i64>,
    #[serde(default)]
    warmth: Option<i64>,
    #[serde(default)]
    brevity: Option<i64>,
    #[serde(default)]
    reset: Option<bool>,
}

fn write_persona_dials_markdown(
    state_dir: &Path,
    home: &Path,
    dials: PersonaDials,
) -> std::io::Result<()> {
    let rendered = dials.clamped().render_markdown();
    let bytes = rendered.as_bytes();
    write_atomic_private(&home.join("PERSONA_DIALS.md"), bytes)?;

    for root in [workers_root_dir(state_dir), home.join("channels")] {
        let Ok(root_meta) = std::fs::symlink_metadata(&root) else {
            continue;
        };
        if root_meta.file_type().is_symlink() || !root_meta.file_type().is_dir() {
            continue;
        }
        let Ok(rd) = std::fs::read_dir(&root) else {
            continue;
        };
        for entry in rd.flatten() {
            if entry.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            let sub = entry.path();
            if std::fs::symlink_metadata(&sub)
                .is_ok_and(|m| !m.file_type().is_symlink() && m.file_type().is_dir())
            {
                let _ = write_atomic_private(&sub.join("PERSONA_DIALS.md"), bytes);
            }
        }
    }
    Ok(())
}

/// `POST /api/v1/knowledge/persona/dials`
///
/// Updates `[moss.persona]` in `config.toml` and hot-writes `PERSONA_DIALS.md` (`0o600`)
/// into `moss_home` and active channel worker directories.
pub fn handle_update_persona_dials(ctx: &WebContext, body: &[u8]) -> WebResponse {
    if let Err(resp) = super::require_host_mode(ctx) {
        return resp;
    }
    let input: UpdatePersonaDialsInput = if body.is_empty() {
        UpdatePersonaDialsInput::default()
    } else {
        match serde_json::from_slice(body) {
            Ok(v) => v,
            Err(e) => return ctx.json_error(400, "invalid_json", &format!("Invalid JSON: {e}")),
        }
    };

    let cfg = Config::load_from(&ctx.cfg_path).unwrap_or_default();
    let mut next = cfg.moss.persona.clamped();

    if input.reset == Some(true) {
        next = PersonaDials::default();
    } else if let Some(ref raw_preset) = input.preset {
        let trimmed = raw_preset.trim();
        if !trimmed.is_empty() {
            match PersonaDials::from_preset(trimmed) {
                Some(preset_dials) => next = preset_dials,
                None => {
                    return ctx.json_error(
                        400,
                        "invalid_preset",
                        &format!("未知人格预设：`{trimmed}`"),
                    );
                }
            }
        }
    }

    if let Some(v) = input.honesty {
        next.honesty = v.clamp(0, 100) as u8;
    }
    if let Some(v) = input.humor {
        next.humor = v.clamp(0, 100) as u8;
    }
    if let Some(v) = input.warmth {
        next.warmth = v.clamp(0, 100) as u8;
    }
    if let Some(v) = input.brevity {
        next.brevity = v.clamp(0, 100) as u8;
    }

    let saved = match save_persona_dials_to_path(&ctx.cfg_path, next) {
        Ok(d) => d,
        Err(e) => {
            return ctx.json_error(500, "save_failed", &format!("保存人格标尺配置失败：{e:#}"));
        }
    };

    let home = ctx.moss_home();
    if let Err(e) = write_persona_dials_markdown(&ctx.state_dir, &home, saved) {
        return ctx.json_error(
            500,
            "write_failed",
            &format!("写入 PERSONA_DIALS.md 失败：{e}"),
        );
    }

    let preset_tag = saved.matched_preset().unwrap_or("custom");
    let dial_summary = format!(
        "{}/{}/{}/{}",
        saved.honesty, saved.humor, saved.warmth, saved.brevity
    );
    let audit_line = json!({
        "schema": 1,
        "at": rfc3339(now_ms()),
        "by": "web-console",
        "action": "update_persona_dials",
        "args": [preset_tag, &dial_summary],
        "outcome": "done",
        "message": format!(
            "在控制台调整人格标尺（{} · 坦率 {}% / 幽默 {}% / 温度 {}% / 简洁 {}%）",
            preset_tag, saved.honesty, saved.humor, saved.warmth, saved.brevity
        ),
    });
    let _ = append_audit(&audit_path(&ctx.state_dir), &audit_line.to_string());

    ctx.json_ok(json!({
        "ok": true,
        "dials": persona_dials_json(saved),
    }))
}

// ---------------------------------------------------------------- 03 Knowledge — Moss Dream

fn current_local_hour() -> u8 {
    let secs = (now_ms() / 1000) as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: `localtime_r` initializes `tm` via a valid stack out-pointer.
    let ptr = unsafe { libc::localtime_r(&secs, &mut tm) };
    if ptr.is_null() {
        return 0;
    }
    tm.tm_hour.clamp(0, 23) as u8
}

fn is_daemon_network_offline(state_dir: &Path) -> bool {
    read_network_status(state_dir).is_some_and(|s| {
        matches!(
            s.phase,
            NetworkPhase::OfflineHibernating | NetworkPhase::Recovering
        )
    })
}

fn build_dream_payload_json(ctx: &WebContext, cfg: &Config) -> Value {
    let host_mode_enabled = cfg.moss.is_kube_enabled();
    let dream_cfg = cfg.moss.dream.clamped();
    let store = DreamStore::new(&ctx.state_dir);
    let state = store.load_state();
    let latest_report = store.latest_report();
    let recent_runs = store.list_reports(10);
    let eligibility = evaluate_dream_eligibility(
        dream_cfg,
        &state,
        DreamGateInput {
            host_mode_enabled,
            network_offline: is_daemon_network_offline(&ctx.state_dir),
            local_hour: current_local_hour(),
            now_ms: now_ms(),
            last_human_activity_ms: None,
            owner_turn_active: false,
        },
    );

    json!({
        "host_mode_enabled": host_mode_enabled,
        "config": dream_cfg,
        "state": state,
        "eligibility": eligibility,
        "latest_report": latest_report,
        "recent_runs": recent_runs,
    })
}

/// `GET /api/v1/knowledge/dream`
///
/// Returns Moss Dream configuration, persisted state, live eligibility gate evaluation,
/// latest report, and recent run history (up to 10 runs).
pub fn handle_knowledge_dream_get(ctx: &WebContext) -> WebResponse {
    let cfg = Config::load_from(&ctx.cfg_path).unwrap_or_default();
    ctx.json_ok(build_dream_payload_json(ctx, &cfg))
}

#[derive(Debug, Deserialize, Default)]
struct UpdateDreamModulesInput {
    #[serde(default)]
    memory_space: Option<bool>,
    #[serde(default)]
    slack_voice: Option<bool>,
    #[serde(default)]
    colleagues: Option<bool>,
    #[serde(default)]
    fleet_ops: Option<bool>,
}

#[derive(Debug, Deserialize, Default)]
struct UpdateDreamConfigInput {
    #[serde(default)]
    enabled: Option<bool>,
    #[serde(default)]
    window_start_hour: Option<i64>,
    #[serde(default)]
    window_end_hour: Option<i64>,
    #[serde(default)]
    min_idle_mins: Option<i64>,
    #[serde(default)]
    min_interval_hours: Option<i64>,
    #[serde(default)]
    deliver_digest: Option<bool>,
    #[serde(default)]
    modules: Option<UpdateDreamModulesInput>,
}

/// `POST /api/v1/knowledge/dream/config`
///
/// Persists partial or full `[moss.dream]` configuration to `config.toml` and returns
/// the fresh `GET /api/v1/knowledge/dream` payload.
pub fn handle_knowledge_dream_config(ctx: &WebContext, body: &[u8]) -> WebResponse {
    if let Err(resp) = super::require_host_mode(ctx) {
        return resp;
    }
    let input: UpdateDreamConfigInput = if body.is_empty() {
        UpdateDreamConfigInput::default()
    } else {
        match serde_json::from_slice(body) {
            Ok(v) => v,
            Err(e) => return ctx.json_error(400, "invalid_json", &format!("Invalid JSON: {e}")),
        }
    };

    let mut cfg = Config::load_from(&ctx.cfg_path).unwrap_or_default();
    let mut next: DreamConfig = cfg.moss.dream.clamped();

    if let Some(enabled) = input.enabled {
        next.enabled = enabled;
    }
    if let Some(v) = input.window_start_hour {
        next.window_start_hour = v.clamp(0, 23) as u8;
    }
    if let Some(v) = input.window_end_hour {
        next.window_end_hour = v.clamp(0, 23) as u8;
    }
    if let Some(v) = input.min_idle_mins {
        next.min_idle_mins = v.clamp(5, 720) as u32;
    }
    if let Some(v) = input.min_interval_hours {
        next.min_interval_hours = v.clamp(1, 168) as u32;
    }
    if let Some(deliver) = input.deliver_digest {
        next.deliver_digest = deliver;
    }
    if let Some(mods) = input.modules {
        if let Some(v) = mods.memory_space {
            next.modules.memory_space = v;
        }
        if let Some(v) = mods.slack_voice {
            next.modules.slack_voice = v;
        }
        if let Some(v) = mods.colleagues {
            next.modules.colleagues = v;
        }
        if let Some(v) = mods.fleet_ops {
            next.modules.fleet_ops = v;
        }
    }

    let saved = match save_dream_config_to_path(&ctx.cfg_path, next) {
        Ok(d) => d,
        Err(e) => {
            return ctx.json_error(500, "save_failed", &format!("保存夜间整理配置失败：{e:#}"));
        }
    };
    cfg.moss.dream = saved;

    let window_label = format!(
        "{:02}:00-{:02}:00",
        saved.window_start_hour, saved.window_end_hour
    );
    let state_label = if saved.enabled { "enabled" } else { "paused" };
    let audit_line = json!({
        "schema": 1,
        "at": rfc3339(now_ms()),
        "by": "web-console",
        "action": "update_dream_config",
        "args": [state_label, &window_label],
        "outcome": "done",
        "message": format!(
            "在控制台更新 Moss Dream 配置（{} · 窗口 {} · 晨报推送：{}）",
            if saved.enabled { "已开启" } else { "已暂停" },
            window_label,
            if saved.deliver_digest { "开" } else { "关" }
        ),
    });
    let _ = append_audit(&audit_path(&ctx.state_dir), &audit_line.to_string());

    ctx.json_ok(build_dream_payload_json(ctx, &cfg))
}

#[derive(Debug, Deserialize, Default)]
struct RunDreamInput {
    #[serde(default)]
    no_llm: Option<bool>,
    #[serde(default)]
    dry_run: Option<bool>,
    #[serde(default)]
    module: Option<String>,
}

/// `POST /api/v1/knowledge/dream/run`
///
/// Triggers an immediate Moss Dream cycle (defaults to `no_llm: true` for fast responsive
/// feedback unless the caller explicitly requests `no_llm: false`) and returns both the
/// run report and the refreshed Dream payload.
pub fn handle_knowledge_dream_run(ctx: &WebContext, body: &[u8]) -> WebResponse {
    if let Err(resp) = super::require_host_mode(ctx) {
        return resp;
    }
    let input: RunDreamInput = if body.is_empty() {
        RunDreamInput::default()
    } else {
        match serde_json::from_slice(body) {
            Ok(v) => v,
            Err(e) => return ctx.json_error(400, "invalid_json", &format!("Invalid JSON: {e}")),
        }
    };

    let only_module = match input
        .module
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => match DreamModuleId::parse(raw) {
            Some(m) => Some(m),
            None => {
                return ctx.json_error(
                    400,
                    "invalid_module",
                    &format!("未知整理模块：`{raw}`（仅支持 memory_space / slack_voice / colleagues / fleet_ops）"),
                );
            }
        },
        None => None,
    };

    let no_llm = input.no_llm.unwrap_or(true);
    let dry_run = input.dry_run.unwrap_or(false);
    let cfg = Config::load_from(&ctx.cfg_path).unwrap_or_default();

    let report = match crate::cmd::dream::run_dream_from_web(
        &ctx.state_dir,
        &cfg,
        no_llm,
        dry_run,
        only_module,
    ) {
        Ok(r) => r,
        Err(e) => {
            return ctx.json_error(500, "dream_run_failed", &format!("执行夜间整理失败：{e:#}"));
        }
    };

    let audit_line = json!({
        "schema": 1,
        "at": rfc3339(now_ms()),
        "by": "web-console",
        "action": "run_dream_manual",
        "args": [
            &report.run_id,
            report.mode.as_str(),
            only_module.map(DreamModuleId::as_str).unwrap_or("all")
        ],
        "outcome": "done",
        "message": format!(
            "在控制台手动触发 Moss Dream（{} · 发现 {} 项 · 自动收口 {} 项）",
            report.run_id,
            report.total_findings(),
            report.total_actions()
        ),
    });
    let _ = append_audit(&audit_path(&ctx.state_dir), &audit_line.to_string());

    ctx.json_ok(json!({
        "report": report,
        "dream": build_dream_payload_json(ctx, &cfg),
    }))
}

/// `POST /api/v1/knowledge/sync-identity`
///
/// Force-syncs `IDENTITY.md` (and cleans any legacy `SOUL.md` line) to match the active
/// Slack bot display name, backs up previous files in `.snapshots/`, re-renders `CLAUDE.md`
/// and `AGENTS.md`, propagates to active Plane B channel workers, and reindexes `brain.db`.
pub fn handle_knowledge_sync_identity(ctx: &WebContext) -> WebResponse {
    if let Err(resp) = super::require_host_mode(ctx) {
        return resp;
    }
    let home = ctx.moss_home();
    let slack_status = moss_core::slack::read_status(&ctx.state_dir);
    let target_name = slack_status
        .as_ref()
        .and_then(|s| s.bot_display_name.clone().or_else(|| s.bot_name.clone()))
        .and_then(|n| crate::cmd::moss::sanitize_persona_name(&n))
        .or_else(|| crate::cmd::moss::parse_identity_name(&home))
        .unwrap_or_else(|| "Moss".to_string());

    let result = match crate::cmd::moss::sync_persona_identity_with_slack(
        &ctx.state_dir,
        &home,
        &target_name,
        true,
    ) {
        Ok(r) => r,
        Err(e) => {
            return ctx.json_error(500, "sync_failed", &format!("同步人设身份失败：{e:#}"));
        }
    };

    let audit_line = json!({
        "schema": 1,
        "at": rfc3339(now_ms()),
        "by": "web-console",
        "action": "sync_persona_identity",
        "args": [&result.name],
        "outcome": "done",
        "message": format!(
            "在控制台同步人设身份为 {}（更新 {} 个文件）",
            result.name,
            result.updated_files.len()
        ),
    });
    let _ = append_audit(&audit_path(&ctx.state_dir), &audit_line.to_string());

    ctx.json_ok(json!({
        "synced": true,
        "name": result.name,
        "updated_files": result.updated_files,
    }))
}

#[derive(Debug, Deserialize)]
struct DispatchTidyInput {
    action: String,
    #[serde(default)]
    target: Option<String>,
}

/// `POST /api/v1/knowledge/dispatch-tidy`
///
/// Enqueues a safe `"web-console"` memory compaction or persona polish request to `moss-kube`.
/// Security: NEVER writes `chat::FROM_YOU` or `user-say.txt`.
pub fn handle_knowledge_dispatch_tidy(ctx: &WebContext, body: &[u8]) -> WebResponse {
    if let Err(resp) = super::require_host_mode(ctx) {
        return resp;
    }
    let input: DispatchTidyInput = match serde_json::from_slice(body) {
        Ok(v) => v,
        Err(e) => return ctx.json_error(400, "invalid_json", &format!("Invalid JSON: {e}")),
    };
    let action = input.action.trim();
    if !matches!(action, "compact-memory" | "polish-persona") {
        return ctx.json_error(
            400,
            "invalid_action",
            "action 仅支持 `compact-memory` 或 `polish-persona`",
        );
    }
    let target = match input
        .target
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => {
            if raw.len() > 120
                || raw.contains("..")
                || raw.contains('\\')
                || raw.chars().any(char::is_control)
            {
                return ctx.json_error(400, "invalid_target", "target 参数包含非法字符或路径越界");
            }
            Some(raw.to_string())
        }
        None => None,
    };

    let target_clause = target
        .as_deref()
        .map(|t| format!("（重点范围：`{t}`）"))
        .unwrap_or_default();
    let (dispatch_text, summary_prefix) = match action {
        "compact-memory" => (
            format!(
                "[控制台记忆整理请求]{target_clause}\nOwner 从 Web 控制台发起了一次记忆去重与精简请求：\n\
                 1. 检视 `MEMORY.md`（上限 {MEMORY_MD_MAX_CHARS} 字）、`USER.md`（上限 {USER_MD_MAX_CHARS} 字）及 `memory/` 目录下的重复或过期条目。\n\
                 2. 合并冗余记录，将低频细节下沉到主题文件，保持核心记忆高信噪比，绝不删除仍有价值的长期决策或偏好。\n\
                 3. 完成后执行 `cc-moss moss brain reindex`，并在 Slack 私信简洁汇报整理前后的字数变化与主要归并项。"
            ),
            "记忆精简整理",
        ),
        _ => (
            format!(
                "[控制台人设润色请求]{target_clause}\nOwner 从 Web 控制台发起了一次人设与沟通风格检查请求：\n\
                 1. 检视 `IDENTITY.md` 与 `SOUL.md` 是否与当前 Slack 身份一致、表达是否自然精炼、有无遗留模板矛盾。\n\
                 2. 如需修改，请先准备简洁草稿并通过 `cc-moss moss profile <identity|soul> --from drafts/...`（或先在 Slack 私信征求 Owner 确认）落地。\n\
                 3. 在 Slack 私信简洁汇报检查结论与建议改动。"
            ),
            "人设润色检查",
        ),
    };

    let mut audit_args = vec![action.to_string()];
    if let Some(ref t) = target {
        audit_args.push(t.clone());
    }
    let summary_msg = format!("已派发{summary_prefix}指令{target_clause}");
    match enqueue_web_console_dispatch(
        ctx,
        dispatch_text,
        "dispatch_knowledge_tidy",
        &audit_args,
        &summary_msg,
    ) {
        Ok((id, bot_name)) => ctx.json_status(
            202,
            json!({
                "ok": true,
                "queued": true,
                "id": id,
                "bot_name": bot_name,
                "action": action,
                "message": format!("已向 {bot_name} 派发{summary_prefix}任务，请在 Slack 私信查看汇报。"),
            }),
        ),
        Err(resp) => resp,
    }
}

fn abbreviate_home_display(path: &Path) -> String {
    if let Some(home_dir) = std::env::var_os("HOME").map(PathBuf::from) {
        if let Ok(rel) = path.strip_prefix(&home_dir) {
            return format!("~/{}", rel.display());
        }
    }
    path.display().to_string()
}

#[derive(Debug, Deserialize, Default)]
struct OpenFinderInput {
    #[serde(default)]
    subdir: Option<String>,
}

/// Strictly validate target directory for Finder open: ONLY `moss_home` itself or a
/// non-symlink child strictly inside `USER_DIRS`.
fn resolve_safe_finder_dir(
    home: &Path,
    subdir: Option<&str>,
) -> std::result::Result<(PathBuf, String), (u16, &'static str, String)> {
    let home_meta = std::fs::symlink_metadata(home).map_err(|_| {
        (
            404,
            "not_found",
            "Moss home directory does not exist yet".to_string(),
        )
    })?;
    if home_meta.file_type().is_symlink() || !home_meta.file_type().is_dir() {
        return Err((
            403,
            "forbidden_symlink",
            "Refusing to open symlinked or non-directory Moss home".to_string(),
        ));
    }

    let cleaned = subdir
        .map(str::trim)
        .map(|s| s.trim_end_matches('/'))
        .filter(|s| !s.is_empty());

    let Some(dir_name) = cleaned else {
        return Ok((home.to_path_buf(), "<home>/".to_string()));
    };

    if dir_name.contains('/')
        || dir_name.contains('\\')
        || dir_name.contains('\0')
        || dir_name == "."
        || dir_name == ".."
        || !USER_DIRS.contains(&dir_name)
    {
        return Err((
            400,
            "invalid_subdir",
            format!("Subdirectory `{dir_name}` is not in the allowed workspace directory list"),
        ));
    }

    let candidate = home.join(dir_name);
    match std::fs::symlink_metadata(&candidate) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
                return Err((
                    403,
                    "forbidden_symlink",
                    format!("Refusing to open symlinked subdirectory `{dir_name}`"),
                ));
            }
            Ok((candidate, format!("<home>/{dir_name}/")))
        }
        Err(_) => Ok((home.to_path_buf(), "<home>/".to_string())),
    }
}

/// `POST /api/v1/knowledge/open-finder`
///
/// Opens the local Moss workspace directory (or a whitelisted `USER_DIRS` child) in the
/// OS file manager (`open` on macOS, `xdg-open` on Linux, `explorer` on Windows) without a shell.
pub fn handle_knowledge_open_finder(ctx: &WebContext, body: &[u8]) -> WebResponse {
    let input: OpenFinderInput = if body.is_empty() {
        OpenFinderInput::default()
    } else {
        match serde_json::from_slice(body) {
            Ok(v) => v,
            Err(e) => return ctx.json_error(400, "invalid_json", &format!("Invalid JSON: {e}")),
        }
    };

    let home = ctx.moss_home();
    let (target, display_label) = match resolve_safe_finder_dir(&home, input.subdir.as_deref()) {
        Ok(v) => v,
        Err((status, code, msg)) => return ctx.json_error(status, code, &msg),
    };

    #[cfg(target_os = "macos")]
    let spawn_res = Command::new("open").arg(&target).spawn();
    #[cfg(target_os = "windows")]
    let spawn_res = Command::new("explorer").arg(&target).spawn();
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    let spawn_res = Command::new("xdg-open").arg(&target).spawn();

    match spawn_res {
        Ok(mut child) => {
            // Reap the launcher process asynchronously so it never leaks a `<defunct>` zombie.
            let _ = std::thread::Builder::new()
                .name("moss-open-finder-reap".into())
                .spawn(move || {
                    let _ = child.wait();
                });
        }
        Err(e) => {
            return ctx.json_error(
                500,
                "open_failed",
                &format!("无法在系统文件管理器中打开目录：{e}"),
            );
        }
    }

    let audit_line = json!({
        "schema": 1,
        "at": rfc3339(now_ms()),
        "by": "web-console",
        "action": "open_finder",
        "args": [&display_label],
        "outcome": "done",
        "message": format!("在系统文件管理器中打开工作目录 {display_label}"),
    });
    let _ = append_audit(&audit_path(&ctx.state_dir), &audit_line.to_string());

    ctx.json_ok(json!({
        "opened": true,
        "target": display_label,
    }))
}

#[derive(Debug, Deserialize)]
struct PutKnowledgeDocInput {
    rel_path: String,
    body: String,
}

const WRITABLE_TOP_FILES: &[&str] = &["IDENTITY.md", "SOUL.md", "MEMORY.md", "USER.md"];
const WRITABLE_CHILD_DIRS: &[&str] = &["roles", "memory", "decisions", "knowledge", "journal"];

/// Validate and resolve a writable knowledge Markdown file inside `moss_home`.
/// HARD INVARIANT: `SECURITY.md`, hidden files, symlinks, and path traversal are ALWAYS rejected.
fn resolve_writable_knowledge_doc(
    home: &Path,
    raw_rel_path: &str,
) -> std::result::Result<(PathBuf, String), (u16, &'static str, String)> {
    let rel = raw_rel_path.trim();
    if rel.is_empty()
        || rel.contains('\0')
        || rel.contains('\\')
        || rel.starts_with('/')
        || rel.contains("..")
    {
        return Err((
            400,
            "invalid_path",
            "Invalid knowledge document path".to_string(),
        ));
    }
    if rel.eq_ignore_ascii_case("SECURITY.md") || rel.to_ascii_lowercase().ends_with("/security.md")
    {
        return Err((
            403,
            "forbidden_readonly",
            "SECURITY.md 受安全守卫保护，禁止通过 Web 编辑".to_string(),
        ));
    }

    let home_meta = std::fs::symlink_metadata(home).map_err(|_| {
        (
            404,
            "not_found",
            "Moss home directory does not exist".to_string(),
        )
    })?;
    if home_meta.file_type().is_symlink() || !home_meta.file_type().is_dir() {
        return Err((
            403,
            "forbidden_symlink",
            "Refusing to write inside symlinked Moss home".to_string(),
        ));
    }

    let target = if let Some((dir, fname)) = rel.split_once('/') {
        if !WRITABLE_CHILD_DIRS.contains(&dir)
            || fname.is_empty()
            || fname.contains('/')
            || fname.starts_with('.')
            || fname.eq_ignore_ascii_case("INDEX.md")
            || !fname.ends_with(".md")
            || fname.chars().any(|c| c.is_control())
        {
            return Err((
                403,
                "forbidden_path",
                format!("Path `{rel}` is not an editable knowledge Markdown document"),
            ));
        }
        let parent = home.join(dir);
        match std::fs::symlink_metadata(&parent) {
            Ok(meta) => {
                if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
                    return Err((
                        403,
                        "forbidden_symlink",
                        format!("Refusing to write inside symlinked directory `{dir}`"),
                    ));
                }
            }
            Err(_) => {
                std::fs::create_dir_all(&parent).map_err(|e| {
                    (
                        500,
                        "io_error",
                        format!("Failed to prepare directory `{dir}`: {e}"),
                    )
                })?;
            }
        }
        parent.join(fname)
    } else {
        if !WRITABLE_TOP_FILES.contains(&rel) {
            return Err((
                403,
                "forbidden_path",
                format!("Document `{rel}` is not editable from the Web Console"),
            ));
        }
        home.join(rel)
    };

    if let Ok(meta) = std::fs::symlink_metadata(&target) {
        if meta.file_type().is_symlink() || !meta.file_type().is_file() {
            return Err((
                403,
                "forbidden_symlink",
                format!("Refusing to overwrite symlink `{rel}`"),
            ));
        }
    }

    Ok((target, rel.to_string()))
}

/// Extract exact leading YAML frontmatter prefix (`---\n...\n---\n`) if present so
/// editing Markdown body in the Web Console never strips `scope:` or `tags:` metadata.
fn extract_raw_frontmatter_prefix(raw: &str) -> &str {
    let prefix_len = if raw.starts_with("---\n") {
        4
    } else if raw.starts_with("---\r\n") {
        5
    } else {
        return "";
    };
    let rest = &raw[prefix_len..];
    let mut offset = 0usize;
    for line in rest.split_inclusive('\n') {
        let trimmed = line.trim_end_matches(['\r', '\n']).trim();
        if trimmed == "---" {
            return &raw[..prefix_len + offset + line.len()];
        }
        offset += line.len();
    }
    ""
}

fn write_file_atomic_no_follow(target: &Path, content: &[u8]) -> std::io::Result<()> {
    let parent = target.parent().ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "missing parent directory")
    })?;
    let nanos = std::time::SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp_path = parent.join(format!(".moss-edit-{}-{nanos}.tmp", std::process::id()));

    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&tmp_path)?;
    if let Err(e) = file.write_all(content).and_then(|_| file.sync_all()) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(e);
    }
    drop(file);

    // Re-check symlink right before rename to close TOCTOU window as tightly as possible.
    if let Ok(meta) = std::fs::symlink_metadata(target) {
        if meta.file_type().is_symlink() {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "target became symlink",
            ));
        }
    }

    if let Err(e) = std::fs::rename(&tmp_path, target) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(e);
    }
    Ok(())
}

/// `PUT /api/v1/knowledge/doc`
///
/// Saves an edited Markdown body to a strictly whitelisted knowledge/persona document,
/// preserving any existing YAML frontmatter (`scope:`, `tags:`, etc.), re-indexing the
/// local Brain FTS index, and recording a sanitized audit trail entry.
pub fn handle_knowledge_doc_put(ctx: &WebContext, body: &[u8]) -> WebResponse {
    if let Err(resp) = super::require_host_mode(ctx) {
        return resp;
    }
    let input: PutKnowledgeDocInput = match serde_json::from_slice(body) {
        Ok(v) => v,
        Err(e) => return ctx.json_error(400, "invalid_json", &format!("Invalid JSON: {e}")),
    };
    if input.body.len() > MAX_DOC_BYTES {
        return ctx.json_error(
            413,
            "payload_too_large",
            "Markdown 内容超过 256 KB 上限，无法保存",
        );
    }

    let home = ctx.moss_home();
    let (target, rel_path) = match resolve_writable_knowledge_doc(&home, &input.rel_path) {
        Ok(v) => v,
        Err((status, code, msg)) => return ctx.json_error(status, code, &msg),
    };

    let existing_raw = read_regular_text_no_follow(&target, MAX_DOC_BYTES).unwrap_or_default();
    let fm_prefix = extract_raw_frontmatter_prefix(&existing_raw);

    let normalized_body = input.body.replace("\r\n", "\n");
    let trimmed_body = normalized_body.trim_end_matches('\n');
    let mut final_text = String::with_capacity(fm_prefix.len() + trimmed_body.len() + 2);
    final_text.push_str(fm_prefix);
    if !fm_prefix.is_empty() && !trimmed_body.is_empty() && !trimmed_body.starts_with('\n') {
        final_text.push('\n');
    }
    final_text.push_str(trimmed_body);
    final_text.push('\n');

    if final_text.len() > MAX_DOC_BYTES {
        return ctx.json_error(
            413,
            "payload_too_large",
            "合并元信息后超过 256 KB 上限，无法保存",
        );
    }

    let is_persona_core = matches!(rel_path.as_str(), "IDENTITY.md" | "SOUL.md" | "USER.md");
    if is_persona_core && !existing_raw.is_empty() {
        let _ = crate::cmd::moss::snapshot_profile_file(&home, &rel_path, &existing_raw);
    }

    if let Err(e) = write_file_atomic_no_follow(&target, final_text.as_bytes()) {
        return ctx.json_error(500, "write_failed", &format!("保存文档失败：{e}"));
    }

    if is_persona_core {
        crate::cmd::moss::propagate_persona_changes(&ctx.state_dir, &home);
    } else if let Ok(brain) = Brain::open(&home) {
        let _ = brain.reindex();
    }

    let now_iso = rfc3339(now_ms());
    let audit_line = json!({
        "schema": 1,
        "at": &now_iso,
        "by": "web-console",
        "action": "update_knowledge_doc",
        "args": [&rel_path],
        "outcome": "done",
        "message": format!("在控制台更新知识文档 {rel_path}"),
    });
    let _ = append_audit(&audit_path(&ctx.state_dir), &audit_line.to_string());

    let tok = ctx.current_token_snapshot();
    ctx.json_ok(json!({
        "saved": true,
        "rel_path": rel_path,
        "body": scrub_secrets(trimmed_body.trim(), &tok),
        "updated_at": now_iso,
    }))
}

fn count_dir_entries_no_follow(dir: &Path) -> usize {
    if !std::fs::symlink_metadata(dir).is_ok_and(|m| m.file_type().is_dir()) {
        return 0;
    }
    std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
                .count()
        })
        .unwrap_or(0)
}

fn dir_note_zh(dir: &str) -> &'static str {
    match dir {
        "journal" => "按日工作日志",
        "memory" => "分层主题记忆",
        "roles" => "群聊角色面具",
        "decisions" => "团队决策记录",
        "threads" => "线程上下文摘要",
        "knowledge" => "共享知识库",
        "contacts" => "同事名片档案",
        "channels" => "频道元数据缓存",
        "outbox" => "交付产物发件箱",
        "media-inbox" => "入站媒体资料箱",
        "skills-user" => "自学习技能库",
        "cron" => "定时巡检任务",
        "todos" => "四列任务看板",
        _ => "工作区目录",
    }
}

// ---------------------------------------------------------------- 04 Contacts

/// `GET /api/v1/contacts`
///
/// SECURITY INVARIANT: `private_notes` MUST NEVER be included in this list response;
/// only the boolean flag `has_private_notes` is returned.
pub fn handle_contacts(ctx: &WebContext) -> WebResponse {
    let home = ctx.moss_home();
    let tok = ctx.current_token_snapshot();
    let cfg = Config::load_from(&ctx.cfg_path).unwrap_or_default();
    let slack_status = moss_core::slack::read_status(&ctx.state_dir);
    let slack_team = slack_status
        .as_ref()
        .and_then(|s| s.workspace_name.as_deref())
        .map(|s| scrub_secrets(s.trim(), &tok))
        .filter(|s| !s.is_empty());
    let owner_uid = cfg
        .slack
        .owner_user_id
        .as_deref()
        .or_else(|| {
            slack_status
                .as_ref()
                .and_then(|s| s.owner_user_id.as_deref())
        })
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let bot_uid = slack_status
        .as_ref()
        .and_then(|s| s.bot_user_id.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let cards = list_contacts(&home, &CallerScope::OwnerPrivate).unwrap_or_default();
    let now_secs = now_ms() / 1000;
    let mut contact_summaries: HashMap<String, (u8, String, Value)> = HashMap::new();
    let mut ranked: Vec<(u8, String, Value)> = cards
        .into_iter()
        .map(|c| {
            let (rank, member_rank, sort_key, row, summary) = build_contact_colleague_json(
                &c,
                &ctx.state_dir,
                &tok,
                &cfg,
                slack_team.as_deref(),
                owner_uid.as_deref(),
                now_secs,
            );
            contact_summaries.insert(c.user_id.clone(), (member_rank, sort_key.clone(), summary));
            (rank, sort_key, row)
        })
        .collect();
    ranked.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    let colleagues: Vec<Value> = ranked.into_iter().map(|(_, _, v)| v).collect();

    let workers = read_workers_status(&ctx.state_dir).unwrap_or_default();
    let warm_map: HashMap<String, u64> = workers
        .workers
        .into_iter()
        .map(|w| (w.channel_id, w.remaining_secs.div_ceil(60)))
        .collect();

    let channels: Vec<Value> = list_channel_metas(&home)
        .into_iter()
        .map(|ch| {
            let role_mask = read_regular_text_no_follow(
                &home.join("roles").join(format!("{}.md", ch.channel_id)),
                32 * 1024,
            )
            .map(|raw| {
                let (_, body) = parse_frontmatter(&raw);
                body.lines()
                    .map(str::trim)
                    .find(|l| !l.is_empty() && !l.starts_with('#'))
                    .unwrap_or("")
                    .chars()
                    .take(120)
                    .collect::<String>()
            })
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "默认频道身份".to_string());

            let (active, remaining_min) = match warm_map.get(&ch.channel_id) {
                Some(&m) => (true, m),
                None => (false, 0),
            };
            let owner_in_channel = owner_uid
                .as_deref()
                .is_some_and(|o| ch.member_ids.iter().any(|u| u == o));
            let channel_active = ch.is_member == Some(true) && owner_in_channel;

            // Assemble channel member cards (excluding the bot itself) for drag-and-drop role assignment.
            let mut ch_member_rows: Vec<(u8, String, Value)> = ch
                .member_ids
                .iter()
                .filter(|uid| bot_uid.as_deref() != Some(uid.as_str()))
                .map(|uid| {
                    if let Some(entry) = contact_summaries.get(uid) {
                        entry.clone()
                    } else {
                        let is_owner = owner_uid.as_deref() == Some(uid.as_str());
                        let has_avatar =
                            moss_core::slack::find_cached_user_avatar(&ctx.state_dir, uid)
                                .is_some();
                        let avatar_url =
                            has_avatar.then(|| format!("/api/v1/contacts/{uid}/avatar"));
                        let fallback_name = if is_owner {
                            "Owner".to_string()
                        } else {
                            uid.clone()
                        };
                        let initials = compute_initials(&fallback_name);
                        let rank = if is_owner { 0 } else { 3 };
                        (
                            rank,
                            fallback_name.to_lowercase(),
                            json!({
                                "uid": uid,
                                "name": fallback_name,
                                "username": Value::Null,
                                "initials": initials,
                                "member_kind": "human",
                                "is_owner": is_owner,
                                "role": "频道成员",
                                "has_avatar": has_avatar,
                                "avatar_url": avatar_url,
                            }),
                        )
                    }
                })
                .collect();
            ch_member_rows.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
            let channel_members: Vec<Value> =
                ch_member_rows.into_iter().map(|(_, _, v)| v).collect();

            json!({
                "id": ch.channel_id,
                "name": format!("#{}", ch.name.trim_start_matches('#')),
                "topic": scrub_secrets(ch.topic.as_deref().unwrap_or(""), &tok),
                "purpose": scrub_secrets(ch.purpose.as_deref().unwrap_or(""), &tok),
                "is_private": ch.is_private,
                "member_count": ch.num_members.unwrap_or(channel_members.len() as u64),
                "is_member": ch.is_member,
                "owner_in_channel": owner_in_channel,
                "channel_active": channel_active,
                "role_members": ch.role_members,
                "role_reviewers": ch.role_reviewers,
                "channel_members": channel_members,
                "warm_pool": {
                    "active": active,
                    "remaining_min": remaining_min,
                },
                "role_mask": scrub_secrets(&role_mask, &tok),
            })
        })
        .collect();

    let slack_enabled = cfg.slack.enabled;
    let slack_connected = slack_enabled && slack_status.as_ref().is_some_and(|s| s.connected);

    ctx.json_ok(json!({
        "slack_enabled": slack_enabled,
        "slack_connected": slack_connected,
        "slack_team": slack_team,
        "owner_uid": owner_uid,
        "dm_policy": "owner_only_deflect",
        "colleagues": colleagues,
        "channels": channels,
    }))
}

/// `GET /api/v1/contacts/:uid/avatar`
///
/// Serves a locally cached Slack member avatar (`<state>/daemon/avatars/<uid>.<ext>`)
/// with strict `validate_user_id`, `O_NOFOLLOW`, and size caps.
pub fn handle_contact_avatar(ctx: &WebContext, uid: &str) -> WebResponse {
    let valid_uid = match validate_user_id(uid) {
        Ok(u) => u,
        Err(e) => return ctx.json_error(400, "invalid_uid", &format!("{e:#}")),
    };
    let Some((_, path)) = moss_core::slack::find_cached_user_avatar(&ctx.state_dir, valid_uid)
    else {
        return ctx.json_error(404, "not_found", "Contact avatar is not cached locally");
    };
    let Ok(file) = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&path)
    else {
        return ctx.json_error(404, "not_found", "Contact avatar unavailable");
    };
    let mut bytes = Vec::new();
    if file
        .take((BOT_AVATAR_MAX_BYTES as u64).saturating_add(1))
        .read_to_end(&mut bytes)
        .is_err()
        || bytes.is_empty()
        || bytes.len() > BOT_AVATAR_MAX_BYTES
    {
        return ctx.json_error(404, "not_found", "Contact avatar unreadable");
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

#[derive(Debug, Deserialize)]
struct ChannelRolesRequest {
    #[serde(default)]
    members: Vec<String>,
    #[serde(default)]
    reviewers: Vec<String>,
}

/// `POST /api/v1/channels/:cid/roles`
///
/// Assigns `member` (work collaborator) and `reviewer` (read-only) speaker roles for a Slack
/// channel. Owner is implicit when present in the channel and is never duplicated into either
/// list; unassigned users receive absolute silence.
pub fn handle_channel_roles(ctx: &WebContext, cid: &str, body: &[u8]) -> WebResponse {
    if let Err(resp) = super::require_slack_enabled(ctx) {
        return resp;
    }
    let valid_cid = match validate_channel_id(cid) {
        Ok(c) => c,
        Err(e) => return ctx.json_error(400, "invalid_channel_id", &format!("{e:#}")),
    };
    let req: ChannelRolesRequest = match serde_json::from_slice(body) {
        Ok(r) => r,
        Err(e) => return ctx.json_error(400, "invalid_json", &format!("invalid body: {e}")),
    };
    for uid in req.members.iter().chain(req.reviewers.iter()) {
        if let Err(e) = validate_user_id(uid.trim()) {
            return ctx.json_error(400, "invalid_uid", &format!("{e:#}"));
        }
    }

    let home = ctx.moss_home();
    let cfg = Config::load_from(&ctx.cfg_path).unwrap_or_default();
    let slack_status = moss_core::slack::read_status(&ctx.state_dir);
    let owner_uid = cfg
        .slack
        .owner_user_id
        .as_deref()
        .or_else(|| {
            slack_status
                .as_ref()
                .and_then(|s| s.owner_user_id.as_deref())
        })
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let updated =
        match upsert_channel_roles(&home, valid_cid, &req.members, &req.reviewers, owner_uid) {
            Ok(m) => m,
            Err(e) => return ctx.json_error(500, "channel_roles_write_failed", &format!("{e:#}")),
        };

    let audit_line = json!({
        "schema": 1,
        "at": rfc3339(now_ms()),
        "by": "web-console",
        "action": "channel_roles",
        "args": [valid_cid],
        "outcome": "done",
        "message": format!(
            "更新频道 {valid_cid} 角色权限（member={}，reviewer={}）",
            updated.role_members.len(),
            updated.role_reviewers.len()
        ),
    });
    let _ = append_audit(&audit_path(&ctx.state_dir), &audit_line.to_string());

    ctx.json_ok(json!({
        "ok": true,
        "channel_id": valid_cid,
        "members": updated.role_members,
        "reviewers": updated.role_reviewers,
    }))
}

#[derive(Debug, Deserialize)]
struct FollowContactRequest {
    followed: bool,
}

/// `POST /api/v1/contacts/:uid/follow`
///
/// Marks or unmarks a colleague as followed (`followed: true|false`) so the Team
/// Topology canvas only displays Owner-followed Slack colleagues.
pub fn handle_contacts_follow(ctx: &WebContext, uid: &str, body: &[u8]) -> WebResponse {
    let valid_uid = match validate_user_id(uid) {
        Ok(u) => u,
        Err(e) => return ctx.json_error(400, "invalid_uid", &format!("{e:#}")),
    };
    let req: FollowContactRequest = match serde_json::from_slice(body) {
        Ok(r) => r,
        Err(e) => return ctx.json_error(400, "invalid_json", &format!("invalid body: {e}")),
    };
    let home = ctx.moss_home();
    match get_contact(&home, valid_uid, &CallerScope::OwnerPrivate) {
        Ok(Some(_)) => {}
        Ok(None) => {
            return ctx.json_error(
                404,
                "not_found",
                &format!("contact `{valid_uid}` not found"),
            );
        }
        Err(e) => return ctx.json_error(400, "contact_error", &format!("{e:#}")),
    }
    let updated = match upsert_contact(
        &home,
        &ContactUpdate {
            user_id: valid_uid.to_string(),
            followed: Some(req.followed),
            ..ContactUpdate::default()
        },
    ) {
        Ok(c) => c,
        Err(e) => return ctx.json_error(500, "contact_write_failed", &format!("{e:#}")),
    };
    ctx.json_ok(json!({
        "ok": true,
        "uid": updated.user_id,
        "followed": updated.followed,
    }))
}

fn deserialize_present_value<'de, D>(
    deserializer: D,
) -> std::result::Result<Option<Value>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Value::deserialize(deserializer).map(Some)
}

#[derive(Debug, Deserialize, Default)]
struct ContactProfileUpdateRequest {
    #[serde(default)]
    language: Option<String>,
    #[serde(default)]
    timezone: Option<String>,
    #[serde(default, deserialize_with = "deserialize_present_value")]
    mbti: Option<Value>,
    #[serde(default)]
    mbti_confidence: Option<String>,
    #[serde(default)]
    mbti_notes: Option<String>,
    #[serde(default)]
    tags: Option<Vec<String>>,
    #[serde(default)]
    role: Option<String>,
    #[serde(default)]
    notes: Option<String>,
}

fn build_contact_colleague_json(
    c: &ContactCard,
    state_dir: &Path,
    tok: &str,
    cfg: &Config,
    slack_team: Option<&str>,
    owner_uid: Option<&str>,
    now_secs: i64,
) -> (u8, u8, String, Value, Value) {
    let name = c
        .display_name
        .clone()
        .or_else(|| c.username.clone())
        .unwrap_or_else(|| c.user_id.clone());
    let clean_name = scrub_secrets(&name, tok);
    let username = c
        .username
        .as_deref()
        .map(|u| scrub_secrets(u.trim().trim_start_matches('@'), tok))
        .filter(|u| !u.is_empty());
    let initials = compute_initials(&clean_name);
    let has_private_notes = c
        .private_notes
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty());
    let public_summary = c
        .notes
        .as_deref()
        .or(c.preferences.as_deref())
        .map(|s| scrub_secrets(s.trim(), tok))
        .unwrap_or_default();
    let is_owner = owner_uid == Some(c.user_id.as_str());
    let member_kind = detect_member_kind(c, is_owner);
    let is_whitelisted = is_owner
        || cfg
            .slack
            .allowed_user_ids
            .iter()
            .any(|allowed| allowed == &c.user_id);
    let has_avatar = moss_core::slack::find_cached_user_avatar(state_dir, &c.user_id).is_some();
    let avatar_url = has_avatar.then(|| format!("/api/v1/contacts/{}/avatar", c.user_id));
    let clean_role = scrub_secrets(c.role.as_deref().unwrap_or("团队成员"), tok);
    let language = c
        .language
        .as_deref()
        .map(|s| scrub_secrets(s.trim(), tok))
        .filter(|s| !s.is_empty());
    let timezone = c
        .timezone
        .as_deref()
        .map(|s| scrub_secrets(s.trim(), tok))
        .filter(|s| !s.is_empty());
    let tz_offset_secs = c
        .tz_offset_secs
        .or_else(|| timezone.as_deref().and_then(infer_tz_offset_secs));
    let local_time = compute_local_time(tz_offset_secs, timezone.as_deref(), now_secs);
    let presence = c.presence.clone();
    let presence_updated_at = c.presence_updated_at.clone();
    let status_emoji = c
        .status_emoji
        .as_deref()
        .map(|s| scrub_secrets(s.trim(), tok))
        .filter(|s| !s.is_empty());
    let status_text = c
        .status_text
        .as_deref()
        .map(|s| scrub_secrets(s.trim(), tok))
        .filter(|s| !s.is_empty());
    let mbti = c.mbti.clone();
    let mbti_confidence = c.mbti_confidence.clone();
    let mbti_notes = c
        .mbti_notes
        .as_deref()
        .map(|s| scrub_secrets(s.trim(), tok))
        .filter(|s| !s.is_empty());
    let tags: Vec<String> = c
        .tags
        .iter()
        .map(|t| scrub_secrets(t.trim(), tok))
        .filter(|t| !t.is_empty())
        .collect();
    let mut missing_required_tags: Vec<&'static str> = Vec::new();
    if language.is_none() {
        missing_required_tags.push("language");
    }
    if timezone.is_none() {
        missing_required_tags.push("timezone");
    }

    let member_rank = if is_owner {
        0
    } else if member_kind == "human" {
        1
    } else {
        2
    };
    let summary = json!({
        "uid": c.user_id,
        "name": clean_name,
        "username": username,
        "initials": initials,
        "member_kind": member_kind,
        "is_owner": is_owner,
        "role": clean_role,
        "has_avatar": has_avatar,
        "avatar_url": avatar_url,
    });
    let rank = if is_owner {
        0
    } else if c.followed {
        1
    } else if is_whitelisted {
        2
    } else {
        3
    };
    let sort_key = clean_name.to_lowercase();
    let row = json!({
        "uid": c.user_id,
        "name": clean_name,
        "username": username,
        "slack_team": slack_team,
        "member_kind": member_kind,
        "is_owner": is_owner,
        "is_whitelisted": is_whitelisted,
        "followed": c.followed,
        "dm_locked": !is_whitelisted,
        "has_avatar": has_avatar,
        "avatar_url": avatar_url,
        "initials": initials,
        "role": clean_role,
        "primary_channel": "-",
        "last_seen": c.last_seen_at.clone().unwrap_or_else(|| "未知".to_string()),
        "activity_7d": [0, 0, 0, 0, 0, 0, 0],
        "has_private_notes": has_private_notes,
        "public_summary": public_summary,
        "language": language,
        "timezone": timezone,
        "tz_offset_secs": tz_offset_secs,
        "local_time": local_time,
        "presence": presence,
        "presence_updated_at": presence_updated_at,
        "status_emoji": status_emoji,
        "status_text": status_text,
        "mbti": mbti,
        "mbti_confidence": mbti_confidence,
        "mbti_notes": mbti_notes,
        "tags": tags,
        "missing_required_tags": missing_required_tags,
    });
    (rank, member_rank, sort_key, row, summary)
}

/// `POST /api/v1/contacts/:uid/profile`
///
/// Updates colleague language, timezone, evolving MBTI profile, custom tags, role, and
/// public notes via `upsert_contact`. Returns `{ "ok": true, "contact": <updated_item_json> }`.
pub fn handle_contacts_profile_update(ctx: &WebContext, uid: &str, body: &[u8]) -> WebResponse {
    let valid_uid = match validate_user_id(uid) {
        Ok(u) if !u.eq_ignore_ascii_case("index") => u,
        Ok(_) => {
            return ctx.json_error(
                400,
                "invalid_uid",
                "contact user_id `INDEX` is reserved for the index file",
            );
        }
        Err(e) => return ctx.json_error(400, "invalid_uid", &format!("{e:#}")),
    };
    let req: ContactProfileUpdateRequest = if body.is_empty() {
        ContactProfileUpdateRequest::default()
    } else {
        match serde_json::from_slice(body) {
            Ok(r) => r,
            Err(e) => return ctx.json_error(400, "invalid_json", &format!("invalid body: {e}")),
        }
    };

    let language = match req.language.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(raw) => match normalize_language(raw) {
            Some(norm) => Some(norm),
            None => {
                return ctx.json_error(
                    400,
                    "invalid_language",
                    &format!("无效的语言标签：`{raw}`（请使用 zh / en / ja / ko / zh-TW 等短码）"),
                );
            }
        },
    };

    let timezone = match req.timezone.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(raw) => {
            if raw.len() > 64 || raw.chars().any(char::is_control) {
                return ctx.json_error(400, "invalid_timezone", "时区格式无效或长度超限");
            }
            Some(raw.to_string())
        }
    };
    let tz_offset_secs = timezone.as_deref().and_then(infer_tz_offset_secs);

    let mut clear_mbti = false;
    let mut mbti: Option<String> = None;
    if let Some(raw_mbti) = req.mbti {
        match raw_mbti {
            Value::Null => {
                clear_mbti = true;
            }
            Value::String(s) => {
                let trimmed = s.trim();
                if trimmed.is_empty() {
                    clear_mbti = true;
                } else {
                    match normalize_mbti(trimmed) {
                        Some(norm) => mbti = Some(norm),
                        None => {
                            return ctx.json_error(
                                400,
                                "invalid_mbti",
                                &format!(
                                    "无效的 MBTI 类型：`{trimmed}`（示例：INFJ-A、INTJ、ENFP-T）"
                                ),
                            );
                        }
                    }
                }
            }
            _ => {
                return ctx.json_error(
                    400,
                    "invalid_mbti",
                    "mbti 字段必须为字符串（如 INFJ-A）或 null",
                );
            }
        }
    }

    let mbti_confidence = if clear_mbti {
        None
    } else {
        match req.mbti_confidence.as_deref().map(str::trim) {
            None | Some("") => mbti.as_ref().map(|_| "confirmed".to_string()),
            Some(raw) => match normalize_mbti_confidence(raw) {
                Some(norm) => Some(norm),
                None => {
                    return ctx.json_error(
                        400,
                        "invalid_mbti_confidence",
                        &format!(
                            "无效的 MBTI 置信度：`{raw}`（仅支持 low / medium / high / confirmed）"
                        ),
                    );
                }
            },
        }
    };

    let mbti_notes = if clear_mbti { None } else { req.mbti_notes };
    let tags = req.tags.map(|list| normalize_tags(&list));

    let home = ctx.moss_home();
    let updated = match upsert_contact(
        &home,
        &ContactUpdate {
            user_id: valid_uid.to_string(),
            role: req.role,
            language,
            timezone,
            tz_offset_secs,
            mbti,
            mbti_confidence,
            mbti_notes,
            tags,
            notes: req.notes,
            clear_mbti,
            ..ContactUpdate::default()
        },
    ) {
        Ok(c) => c,
        Err(e) => return ctx.json_error(500, "contact_write_failed", &format!("{e:#}")),
    };

    let audit_line = json!({
        "schema": 1,
        "at": rfc3339(now_ms()),
        "by": "web-console",
        "action": "update_contact_profile",
        "args": [valid_uid],
        "outcome": "done",
        "message": format!("在控制台更新同事 {valid_uid} 的语言、时区与画像标签"),
    });
    let _ = append_audit(&audit_path(&ctx.state_dir), &audit_line.to_string());

    let tok = ctx.current_token_snapshot();
    let cfg = Config::load_from(&ctx.cfg_path).unwrap_or_default();
    let slack_status = moss_core::slack::read_status(&ctx.state_dir);
    let slack_team = slack_status
        .as_ref()
        .and_then(|s| s.workspace_name.as_deref())
        .map(|s| scrub_secrets(s.trim(), &tok))
        .filter(|s| !s.is_empty());
    let owner_uid = cfg
        .slack
        .owner_user_id
        .as_deref()
        .or_else(|| {
            slack_status
                .as_ref()
                .and_then(|s| s.owner_user_id.as_deref())
        })
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let now_secs = now_ms() / 1000;
    let (_, _, _, contact_json, _) = build_contact_colleague_json(
        &updated,
        &ctx.state_dir,
        &tok,
        &cfg,
        slack_team.as_deref(),
        owner_uid.as_deref(),
        now_secs,
    );

    ctx.json_ok(json!({
        "ok": true,
        "contact": contact_json,
    }))
}

/// `POST /api/v1/contacts/:uid/reveal-notes`
///
/// Validates `:uid`, appends an audited record (`action: "reveal_private_notes"`) to
/// `<state>/audit.jsonl` WITHOUT logging the note body itself, and returns the Owner private notes.
pub fn handle_contacts_reveal_notes(ctx: &WebContext, uid: &str) -> WebResponse {
    let valid_uid = match validate_user_id(uid) {
        Ok(u) => u,
        Err(e) => return ctx.json_error(400, "invalid_uid", &format!("{e:#}")),
    };
    let home = ctx.moss_home();
    let card = match get_contact(&home, valid_uid, &CallerScope::OwnerPrivate) {
        Ok(Some(c)) => c,
        Ok(None) => {
            return ctx.json_error(
                404,
                "not_found",
                &format!("contact `{valid_uid}` not found"),
            );
        }
        Err(e) => return ctx.json_error(400, "contact_error", &format!("{e:#}")),
    };

    let audit_line = json!({
        "schema": 1,
        "at": rfc3339(now_ms()),
        "by": "web-console",
        "action": "reveal_private_notes",
        "args": [valid_uid],
        "outcome": "done",
        "message": format!("Owner 查看了联系人 {valid_uid} 的私密备注"),
    });
    if let Err(e) = append_audit(&audit_path(&ctx.state_dir), &audit_line.to_string()) {
        return ctx.json_error(
            500,
            "audit_write_failed",
            &format!("refusing reveal without audit trail: {e}"),
        );
    }

    let tok = ctx.current_token_snapshot();
    let notes = card
        .private_notes
        .as_deref()
        .map(|s| scrub_secrets(s.trim(), &tok))
        .unwrap_or_default();

    ctx.json_ok(json!({
        "uid": valid_uid,
        "private_notes": notes,
    }))
}

pub(crate) fn detect_member_kind(
    card: &moss_core::brain::ContactCard,
    is_owner: bool,
) -> &'static str {
    if is_owner {
        return "human";
    }
    let fields = [
        card.role.as_deref().unwrap_or(""),
        card.username.as_deref().unwrap_or(""),
        card.display_name.as_deref().unwrap_or(""),
        card.notes.as_deref().unwrap_or(""),
    ];
    for raw in fields {
        if raw.contains("数字员工")
            || raw.contains("机器人")
            || raw.contains("智能体")
            || raw.contains("AI助手")
            || raw.contains("AI 助手")
        {
            return "agent";
        }
        let low = raw.to_ascii_lowercase();
        for token in low.split(|c: char| !c.is_ascii_alphanumeric()) {
            if matches!(
                token,
                "agent"
                    | "bot"
                    | "ai"
                    | "assistant"
                    | "automation"
                    | "moss"
                    | "claw"
                    | "copilot"
                    | "robot"
            ) || (token.ends_with("bot")
                && token.len() > 3
                && !matches!(token, "abbot" | "cabot" | "turbot"))
            {
                return "agent";
            }
        }
    }
    "human"
}

pub(crate) fn list_channel_metas(home: &Path) -> Vec<moss_core::brain::ChannelMeta> {
    let dir = home.join("channels");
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
        let cid = fname.trim_end_matches(".md");
        if let Ok(Some(meta)) = get_channel_meta(home, cid, &CallerScope::OwnerPrivate) {
            out.push(meta);
        }
    }
    out.sort_by(|a, b| a.channel_id.cmp(&b.channel_id));
    out
}

pub(crate) fn compute_initials(name: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().collect();
    if words.len() >= 2 {
        let a = words[0].chars().next().unwrap_or('M');
        let b = words[1].chars().next().unwrap_or('?');
        format!("{}{}", a.to_uppercase(), b.to_uppercase())
    } else {
        name.chars().take(2).collect::<String>().to_uppercase()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finder_dir_validation_rejects_traversal_and_non_whitelisted() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("moss");
        std::fs::create_dir_all(home.join("memory")).unwrap();

        let (root_path, root_label) = resolve_safe_finder_dir(&home, None).unwrap();
        assert_eq!(root_path, home);
        assert_eq!(root_label, "<home>/");

        let (mem_path, mem_label) = resolve_safe_finder_dir(&home, Some("memory/")).unwrap();
        assert_eq!(mem_path, home.join("memory"));
        assert_eq!(mem_label, "<home>/memory/");

        // Reject traversal, hidden dirs, and arbitrary paths
        assert!(resolve_safe_finder_dir(&home, Some("../etc")).is_err());
        assert!(resolve_safe_finder_dir(&home, Some(".claude")).is_err());
        assert!(resolve_safe_finder_dir(&home, Some("memory/nested")).is_err());
        assert!(resolve_safe_finder_dir(&home, Some("nonexistent")).is_err());

        // Reject symlinked subdir
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(tmp.path(), home.join("journal")).unwrap();
            let err = resolve_safe_finder_dir(&home, Some("journal")).unwrap_err();
            assert_eq!(err.0, 403);
            assert_eq!(err.1, "forbidden_symlink");
        }
    }

    #[test]
    fn writable_doc_validation_blocks_security_md_traversal_and_symlinks() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("moss");
        std::fs::create_dir_all(home.join("memory")).unwrap();

        // Allowed files
        assert!(resolve_writable_knowledge_doc(&home, "IDENTITY.md").is_ok());
        assert!(resolve_writable_knowledge_doc(&home, "SOUL.md").is_ok());
        assert!(resolve_writable_knowledge_doc(&home, "MEMORY.md").is_ok());
        assert!(resolve_writable_knowledge_doc(&home, "USER.md").is_ok());
        assert!(resolve_writable_knowledge_doc(&home, "memory/release.md").is_ok());
        assert!(resolve_writable_knowledge_doc(&home, "roles/C001REL.md").is_ok());

        // Hard-denied files
        let sec_err = resolve_writable_knowledge_doc(&home, "SECURITY.md").unwrap_err();
        assert_eq!(sec_err.0, 403);
        assert_eq!(sec_err.1, "forbidden_readonly");
        assert!(resolve_writable_knowledge_doc(&home, "security.md").is_err());
        assert!(resolve_writable_knowledge_doc(&home, "../escape.md").is_err());
        assert!(resolve_writable_knowledge_doc(&home, "contacts/U001.md").is_err());
        assert!(resolve_writable_knowledge_doc(&home, "memory/INDEX.md").is_err());
        assert!(
            resolve_writable_knowledge_doc(&home, ".claude/skills/moss-voice/SKILL.md").is_err()
        );

        // Frontmatter prefix preservation
        let raw = "---\nscope: owner-private\ntags: [pref]\n---\n\n# Old Title\nBody\n";
        assert_eq!(
            extract_raw_frontmatter_prefix(raw),
            "---\nscope: owner-private\ntags: [pref]\n---\n"
        );
        assert_eq!(
            extract_raw_frontmatter_prefix("# Plain Markdown\nHello"),
            ""
        );
    }

    fn make_test_web_ctx(root: &Path) -> WebContext {
        use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize};
        use std::sync::{Arc, Mutex};
        let state_dir = root.join("state");
        let cfg_path = root.join("config.toml");
        let _ = std::fs::create_dir_all(&state_dir);
        let _ = std::fs::write(&cfg_path, "[moss]\nenabled = true\nmode = \"host\"\n");
        WebContext {
            state_dir,
            cfg_path,
            port: 17420,
            auth: Mutex::new(super::super::auth::AuthState::new(
                "0123456789abcdef0123456789abcdef".to_string(),
            )),
            auth_epoch: AtomicU64::new(0),
            web_stop: Arc::new(AtomicBool::new(false)),
            daemon_stop: Arc::new(AtomicBool::new(false)),
            sse_active: Arc::new(AtomicUsize::new(0)),
            sse_workers: Arc::new(Mutex::new(Vec::new())),
        }
    }

    #[test]
    fn persona_dials_get_defaults_and_post_updates_config_and_markdown() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = make_test_web_ctx(tmp.path());
        let home = ctx.moss_home();
        let worker_dir = workers_root_dir(&ctx.state_dir).join("C0123456789");
        let channel_subdir = home.join("channels").join("C0987654321");
        std::fs::create_dir_all(&worker_dir).unwrap();
        std::fs::create_dir_all(&channel_subdir).unwrap();

        // 1. GET /api/v1/knowledge/persona returns calibrated INFJ-A defaults + 4 presets
        let get_resp = handle_knowledge_persona(&ctx);
        assert_eq!(get_resp.status, 200);
        let get_json: Value = serde_json::from_slice(&get_resp.body).unwrap();
        assert_eq!(get_json["dials"]["honesty"], 80);
        assert_eq!(get_json["dials"]["humor"], 35);
        assert_eq!(get_json["dials"]["warmth"], 75);
        assert_eq!(get_json["dials"]["brevity"], 70);
        assert_eq!(get_json["dials"]["preset"], "infj_a");
        assert_eq!(get_json["dials"]["defaults"]["honesty"], 80);
        assert_eq!(get_json["dials"]["presets"].as_array().unwrap().len(), 4);

        // 2. POST preset update persists to config.toml and writes PERSONA_DIALS.md everywhere
        let post_preset = handle_update_persona_dials(&ctx, br#"{"preset":"tars"}"#);
        assert_eq!(post_preset.status, 200);
        let preset_json: Value = serde_json::from_slice(&post_preset.body).unwrap();
        assert_eq!(preset_json["ok"], true);
        assert_eq!(preset_json["dials"]["preset"], "tars");
        assert_eq!(preset_json["dials"]["honesty"], 90);
        assert_eq!(preset_json["dials"]["humor"], 55);
        assert_eq!(preset_json["dials"]["warmth"], 45);
        assert_eq!(preset_json["dials"]["brevity"], 85);

        let reloaded = Config::load_from(&ctx.cfg_path).unwrap();
        assert_eq!(reloaded.moss.persona, PersonaDials::TARS);

        for target_dir in [&home, &worker_dir, &channel_subdir] {
            let md_path = target_dir.join("PERSONA_DIALS.md");
            let md = std::fs::read_to_string(&md_path).unwrap();
            assert!(
                md.contains("Honesty (90%)"),
                "missing honesty in {md_path:?}"
            );
            assert!(md.contains("Humor (55%)"), "missing humor in {md_path:?}");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = std::fs::symlink_metadata(&md_path)
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777;
                assert_eq!(mode, 0o600, "PERSONA_DIALS.md must be 0o600");
            }
        }

        // 3. POST custom clamped overrides clear matched preset
        let post_custom =
            handle_update_persona_dials(&ctx, br#"{"honesty":125,"humor":-10,"warmth":60}"#);
        assert_eq!(post_custom.status, 200);
        let custom_json: Value = serde_json::from_slice(&post_custom.body).unwrap();
        assert_eq!(custom_json["dials"]["honesty"], 100);
        assert_eq!(custom_json["dials"]["humor"], 0);
        assert_eq!(custom_json["dials"]["warmth"], 60);
        assert_eq!(custom_json["dials"]["brevity"], 85);
        assert!(custom_json["dials"]["preset"].is_null());

        // 4. POST reset restores INFJ-A defaults
        let post_reset = handle_update_persona_dials(&ctx, br#"{"reset":true}"#);
        assert_eq!(post_reset.status, 200);
        let reset_json: Value = serde_json::from_slice(&post_reset.body).unwrap();
        assert_eq!(reset_json["dials"]["preset"], "infj_a");
        assert_eq!(reset_json["dials"]["honesty"], 80);
        assert_eq!(reset_json["dials"]["humor"], 35);
        assert_eq!(reset_json["dials"]["warmth"], 75);
        assert_eq!(reset_json["dials"]["brevity"], 70);

        // 5. Invalid preset returns 400
        let bad = handle_update_persona_dials(&ctx, br#"{"preset":"unknown_profile"}"#);
        assert_eq!(bad.status, 400);
        let bad_json: Value = serde_json::from_slice(&bad.body).unwrap();
        assert_eq!(bad_json["code"], "invalid_preset");
    }

    #[test]
    fn contact_profile_update_persists_language_timezone_mbti_and_tags() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = make_test_web_ctx(tmp.path());
        let home = ctx.moss_home();

        // Seed two contacts: one complete after update, one missing required tags
        upsert_contact(
            &home,
            &ContactUpdate {
                user_id: "U001ALICE".to_string(),
                username: Some("alice".to_string()),
                display_name: Some("Alice Lin".to_string()),
                presence: Some("active".to_string()),
                status_emoji: Some(":laptop:".to_string()),
                status_text: Some("Deep work".to_string()),
                ..ContactUpdate::default()
            },
        )
        .unwrap();
        upsert_contact(
            &home,
            &ContactUpdate {
                user_id: "U002BOB".to_string(),
                display_name: Some("Bob Wu".to_string()),
                ..ContactUpdate::default()
            },
        )
        .unwrap();

        // 1. Update Alice's profile with required language/timezone + MBTI (defaults to confirmed) + custom tags
        let resp = handle_contacts_profile_update(
            &ctx,
            "U001ALICE",
            r#"{"language":"中文","timezone":"Asia/Tokyo","mbti":"infj-a","mbti_notes":"结论先行、注重协同","tags":["backend","决策人","backend"],"role":"Staff Engineer","notes":"核心评审人"}"#.as_bytes(),
        );
        assert_eq!(resp.status, 200);
        let body: Value = serde_json::from_slice(&resp.body).unwrap();
        assert_eq!(body["ok"], true);
        let c = &body["contact"];
        assert_eq!(c["uid"], "U001ALICE");
        assert_eq!(c["language"], "zh");
        assert_eq!(c["timezone"], "Asia/Tokyo");
        assert_eq!(c["tz_offset_secs"], 9 * 3600);
        assert_eq!(c["local_time"]["offset_label"], "UTC+9");
        assert_eq!(c["presence"], "active");
        assert_eq!(c["status_emoji"], ":laptop:");
        assert_eq!(c["status_text"], "Deep work");
        assert_eq!(c["mbti"], "INFJ-A");
        assert_eq!(c["mbti_confidence"], "confirmed");
        assert_eq!(c["mbti_notes"], "结论先行、注重协同");
        assert_eq!(c["tags"], json!(["backend", "决策人"]));
        assert_eq!(c["role"], "Staff Engineer");
        assert_eq!(c["public_summary"], "核心评审人");
        assert_eq!(c["missing_required_tags"], json!([]));

        // 2. GET /api/v1/contacts exposes persisted fields & flags missing required tags for Bob
        let list_resp = handle_contacts(&ctx);
        assert_eq!(list_resp.status, 200);
        let list_json: Value = serde_json::from_slice(&list_resp.body).unwrap();
        let colleagues = list_json["colleagues"].as_array().unwrap();
        let alice = colleagues.iter().find(|r| r["uid"] == "U001ALICE").unwrap();
        assert_eq!(alice["language"], "zh");
        assert_eq!(alice["timezone"], "Asia/Tokyo");
        assert_eq!(alice["mbti"], "INFJ-A");
        assert_eq!(alice["mbti_confidence"], "confirmed");
        assert_eq!(alice["missing_required_tags"], json!([]));
        let bob = colleagues.iter().find(|r| r["uid"] == "U002BOB").unwrap();
        assert!(bob["language"].is_null());
        assert!(bob["timezone"].is_null());
        assert_eq!(
            bob["missing_required_tags"],
            json!(["language", "timezone"])
        );

        // 3. Explicit confidence override is honored
        let conf_resp = handle_contacts_profile_update(
            &ctx,
            "U001ALICE",
            br#"{"mbti":"INTJ-T","mbti_confidence":"medium"}"#,
        );
        assert_eq!(conf_resp.status, 200);
        let conf_json: Value = serde_json::from_slice(&conf_resp.body).unwrap();
        assert_eq!(conf_json["contact"]["mbti"], "INTJ-T");
        assert_eq!(conf_json["contact"]["mbti_confidence"], "medium");

        // 4. Malformed non-empty MBTI returns 400
        let bad_mbti = handle_contacts_profile_update(&ctx, "U001ALICE", br#"{"mbti":"XXXX"}"#);
        assert_eq!(bad_mbti.status, 400);
        let bad_json: Value = serde_json::from_slice(&bad_mbti.body).unwrap();
        assert_eq!(bad_json["code"], "invalid_mbti");

        // 5. Clearing MBTI with null or empty string clears mbti/confidence/notes while preserving language/timezone/tags
        let clear_null = handle_contacts_profile_update(&ctx, "U001ALICE", br#"{"mbti":null}"#);
        assert_eq!(clear_null.status, 200);
        let cleared: Value = serde_json::from_slice(&clear_null.body).unwrap();
        assert!(cleared["contact"]["mbti"].is_null());
        assert!(cleared["contact"]["mbti_confidence"].is_null());
        assert!(cleared["contact"]["mbti_notes"].is_null());
        assert_eq!(cleared["contact"]["language"], "zh");
        assert_eq!(cleared["contact"]["timezone"], "Asia/Tokyo");
        assert_eq!(cleared["contact"]["tags"], json!(["backend", "决策人"]));

        let re_set = handle_contacts_profile_update(&ctx, "U001ALICE", br#"{"mbti":"ENFP"}"#);
        assert_eq!(re_set.status, 200);
        let clear_empty = handle_contacts_profile_update(&ctx, "U001ALICE", br#"{"mbti":""}"#);
        assert_eq!(clear_empty.status, 200);
        let cleared2: Value = serde_json::from_slice(&clear_empty.body).unwrap();
        assert!(cleared2["contact"]["mbti"].is_null());
    }

    #[test]
    fn dream_api_get_config_persist_and_manual_run_lifecycle() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = make_test_web_ctx(tmp.path());
        std::fs::create_dir_all(&ctx.state_dir).unwrap();
        std::fs::write(&ctx.cfg_path, "[moss]\nenabled = true\nmode = \"host\"\n").unwrap();

        // 1. GET /api/v1/knowledge/dream returns defaults + live eligibility + empty runs
        let get_resp = handle_knowledge_dream_get(&ctx);
        assert_eq!(get_resp.status, 200);
        let get_json: Value = serde_json::from_slice(&get_resp.body).unwrap();
        assert_eq!(get_json["host_mode_enabled"], true);
        assert_eq!(get_json["config"]["enabled"], true);
        assert_eq!(get_json["config"]["window_start_hour"], 2);
        assert_eq!(get_json["config"]["window_end_hour"], 6);
        assert_eq!(get_json["config"]["deliver_digest"], true);
        assert_eq!(get_json["config"]["modules"]["memory_space"], true);
        assert_eq!(get_json["config"]["modules"]["slack_voice"], true);
        assert_eq!(get_json["config"]["modules"]["colleagues"], true);
        assert_eq!(get_json["config"]["modules"]["fleet_ops"], true);
        assert!(get_json["latest_report"].is_null());
        assert_eq!(get_json["recent_runs"].as_array().unwrap().len(), 0);
        assert!(get_json["eligibility"]["reason"].is_string());

        // 2. POST /api/v1/knowledge/dream/config persists partial updates & clamps bounds
        let cfg_resp = handle_knowledge_dream_config(
            &ctx,
            br#"{"enabled":false,"window_start_hour":23,"window_end_hour":5,"min_idle_mins":45,"deliver_digest":false,"modules":{"colleagues":false}}"#,
        );
        assert_eq!(cfg_resp.status, 200);
        let cfg_json: Value = serde_json::from_slice(&cfg_resp.body).unwrap();
        assert_eq!(cfg_json["config"]["enabled"], false);
        assert_eq!(cfg_json["config"]["window_start_hour"], 23);
        assert_eq!(cfg_json["config"]["window_end_hour"], 5);
        assert_eq!(cfg_json["config"]["min_idle_mins"], 45);
        assert_eq!(cfg_json["config"]["deliver_digest"], false);
        assert_eq!(cfg_json["config"]["modules"]["colleagues"], false);
        assert_eq!(cfg_json["config"]["modules"]["memory_space"], true);
        assert_eq!(cfg_json["eligibility"]["eligible"], false);
        assert_eq!(cfg_json["eligibility"]["reason"], "dream_disabled");

        let reloaded = Config::load_from(&ctx.cfg_path).unwrap();
        assert!(!reloaded.moss.dream.enabled);
        assert_eq!(reloaded.moss.dream.window_start_hour, 23);
        assert_eq!(reloaded.moss.dream.window_end_hour, 5);
        assert_eq!(reloaded.moss.dream.min_idle_mins, 45);
        assert!(!reloaded.moss.dream.deliver_digest);
        assert!(!reloaded.moss.dream.modules.colleagues);
        assert!(reloaded.moss.dream.modules.memory_space);

        // 3. POST /api/v1/knowledge/dream/run creates a report and refreshes GET payload
        let run_resp = handle_knowledge_dream_run(&ctx, br#"{"no_llm":true,"dry_run":false}"#);
        assert_eq!(run_resp.status, 200);
        let run_json: Value = serde_json::from_slice(&run_resp.body).unwrap();
        let run_id = run_json["report"]["run_id"]
            .as_str()
            .expect("report must have run_id");
        assert!(!run_id.is_empty());
        assert_eq!(run_json["report"]["trigger"], "manual");
        assert_eq!(run_json["report"]["mode"], "deterministic_only");
        assert_eq!(run_json["report"]["status"], "completed");
        assert_eq!(run_json["dream"]["latest_report"]["run_id"], run_id);
        assert!(
            !run_json["dream"]["recent_runs"]
                .as_array()
                .unwrap()
                .is_empty(),
            "recent_runs should include newly persisted run"
        );

        // 4. Invalid module returns 400
        let bad_mod = handle_knowledge_dream_run(&ctx, br#"{"module":"nonexistent_mod"}"#);
        assert_eq!(bad_mod.status, 400);
        let bad_json: Value = serde_json::from_slice(&bad_mod.body).unwrap();
        assert_eq!(bad_json["code"], "invalid_module");
    }
}
