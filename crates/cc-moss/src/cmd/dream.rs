//! `cc-moss moss dream`: Idle sleep-time consolidation & self-evolution runner and CLI.
//!
//! Safety invariants:
//! - Strictly Plane A (`OwnerPrivate`); refuses Plane B channel workers and read-only subtasks.
//! - Stage 1 runs deterministically in Rust with 0 LLM tokens and never mutates files when `dry_run`.
//! - Stage 2 (when enabled) spawns an isolated short-lived subprocess (`claude -p` or `agy -p`)
//!   with a compact redacted JSON bundle (<= 8 KiB) and bounded timeout — NEVER injecting into
//!   OwnerMain's tmux session or live conversation context.
//! - Never modifies read-only built-in skills or `SOUL.md`.

use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use moss_core::agent::AgentKind;
use moss_core::ask::parse_time;
use moss_core::brain::contacts::{get_contact, infer_tz_offset_secs};
use moss_core::brain::CallerScope;
use moss_core::config::{config_path, save_dream_config_to_path, Config};
use moss_core::moss::act::{append_audit, audit_path};
use moss_core::moss::dream::{
    append_dream_notes, apply_safe_colleague_hint, contains_internal_leak,
    evaluate_dream_eligibility, is_owner_daytime_story_window, parse_dream_reflection_json,
    render_deterministic_digest, run_stage1_collectors, sanitize_dream_snippet,
    validate_dream_story, DreamEvidenceBundle, DreamGateInput, DreamMode, DreamModuleId,
    DreamReflection, DreamReport, DreamStatus, DreamStore, DreamTrigger, DREAM_STORY_MAX_AGE_MS,
    DREAM_STORY_MIN_INTERVAL_MS, MAX_RETAINED_RUNS,
};
use moss_core::moss::topic_share::{
    evaluate_topic_share, TopicProactiveCooldownStore, TopicShareDecision, TopicShareGateContext,
};
use moss_core::moss::{self, chat, inbox, progress};
use moss_core::proactive::{
    enqueue_notice, new_notice_id, CronDateTime, ProactiveNotice, ProactiveNoticeKind, QuietHours,
    PROACTIVE_NOTICE_SCHEMA,
};
use moss_core::registry::Registry;
use moss_core::slack;
use moss_core::slack::policy::sanitize_outbound;
use moss_core::slot::{now_ms, rfc3339, Status};
use serde_json::json;

use super::brain::effective_state_dir;
use super::moss::is_worker_context_for;
use super::moss_worker::WORKER_ROLE;
use super::proactive::PROACTIVE_NO_HEADER_TITLE;

/// Maximum serialized bytes of the Stage-1 evidence JSON passed to Stage-2 reflection.
const MAX_EVIDENCE_JSON_BYTES: usize = 8 * 1024;
/// Bounded wall-clock timeout for the isolated Stage-2 reflection subprocess.
const DREAM_REFLECTION_TIMEOUT_SECS: u64 = 60;
/// Maximum stdout bytes captured from the Stage-2 reflection subprocess.
const DREAM_REFLECTION_MAX_OUTPUT_BYTES: usize = 64 * 1024;
/// Minimal safe environment preserved for isolated `claude`/`agy` Stage-2 reflection turns.
const SAFE_DREAM_CLI_ENV: &[&str] = &[
    "PATH",
    "HOME",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "TERM",
    "TMPDIR",
    "USER",
    "LOGNAME",
    "SHELL",
    "TZ",
    "CLAUDE_CONFIG_DIR",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_CACHE_HOME",
    "XDG_STATE_HOME",
    "AGY_HOME",
    "ANTIGRAVITY_HOME",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "NO_PROXY",
    "ALL_PROXY",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "NODE_EXTRA_CA_CERTS",
];

/// Options controlling a Dream cycle execution.
#[derive(Debug, Clone, Default)]
pub struct DreamRunOptions {
    pub trigger: Option<DreamTrigger>,
    pub force: bool,
    pub dry_run: bool,
    pub no_llm: bool,
    pub only_module: Option<DreamModuleId>,
    pub deliver_digest_override: Option<bool>,
}

/// CLI subcommand actions under `cc-moss moss dream ...`.
#[derive(Debug, Clone)]
pub enum DreamAction {
    Status {
        json: bool,
    },
    Run {
        force: bool,
        dry_run: bool,
        no_llm: bool,
        module: Option<String>,
        no_digest: bool,
        json: bool,
    },
    History {
        limit: usize,
        json: bool,
    },
    Config {
        enable: bool,
        disable: bool,
        window: Option<String>,
        min_idle: Option<u32>,
        min_interval: Option<u32>,
        digest: Option<String>,
        module_memory: Option<String>,
        module_voice: Option<String>,
        module_colleagues: Option<String>,
        module_ops: Option<String>,
        json: bool,
    },
}

/// Entrypoint used by Web Console `POST /api/v1/knowledge/dream/run`.
#[allow(dead_code)]
pub fn run_dream_from_web(
    state_dir: &Path,
    cfg: &Config,
    no_llm: bool,
    dry_run: bool,
    only_module: Option<DreamModuleId>,
) -> Result<DreamReport> {
    run_dream_cycle(
        state_dir,
        cfg,
        DreamRunOptions {
            trigger: Some(DreamTrigger::Manual),
            force: true,
            dry_run,
            no_llm,
            only_module,
            deliver_digest_override: None,
        },
    )
}

/// Gather live [`DreamGateInput`] signals for eligibility evaluation.
pub fn gather_dream_gate_input(
    state_dir: &Path,
    cfg: &Config,
    network_offline: bool,
    now_epoch_ms: i64,
) -> DreamGateInput {
    let dt = CronDateTime::from_local_unix_ms(now_epoch_ms);
    let last_human_activity_ms = latest_human_activity_ms(state_dir);
    let owner_turn_active = is_owner_turn_active(state_dir);
    DreamGateInput {
        host_mode_enabled: cfg.moss.is_kube_enabled(),
        network_offline,
        local_hour: dt.hour,
        now_ms: now_epoch_ms,
        last_human_activity_ms,
        owner_turn_active,
    }
}

fn is_owner_turn_active(state_dir: &Path) -> bool {
    let moss_home = moss::home_dir(state_dir);
    if progress::read(&moss_home).is_some()
        || progress::read_active_target(&moss_home).is_some()
        || moss_home.join(inbox::INPUT_BUSY).exists()
        || !inbox::waiting(&moss_home).is_empty()
    {
        return true;
    }
    let db = state_dir.join("registry.db");
    if db.exists() {
        if let Ok(registry) = Registry::open_read_only(&db) {
            if let Ok(slots) = registry.slots() {
                if slots
                    .iter()
                    .any(|s| s.is_moss() && s.status == Status::Running && s.busy)
                {
                    return true;
                }
            }
        }
    }
    false
}

fn latest_human_activity_ms(state_dir: &Path) -> Option<i64> {
    let moss_home = moss::home_dir(state_dir);
    let mut best: Option<i64> = None;

    let mut scan_file = |path: &Path| {
        let Ok(meta) = std::fs::symlink_metadata(path) else {
            return;
        };
        if meta.file_type().is_symlink() || !meta.file_type().is_file() {
            return;
        }
        let Ok(raw) = std::fs::read_to_string(path) else {
            return;
        };
        for line in raw.lines().rev().take(200) {
            let Ok(entry) = serde_json::from_str::<chat::Line>(line) else {
                continue;
            };
            if entry.state.is_some() {
                continue;
            }
            if entry.from.as_deref().is_some_and(chat::is_human_sender) {
                if let Some(ts) = parse_time(&entry.at) {
                    best = Some(best.map_or(ts, |prev| prev.max(ts)));
                    break;
                }
            }
        }
    };

    scan_file(&chat::path(&moss_home));
    let workers_dir = moss_home.join("workers");
    if let Ok(rd) = std::fs::read_dir(&workers_dir) {
        for entry in rd.flatten() {
            let p = entry.path();
            if std::fs::symlink_metadata(&p)
                .map(|m| !m.file_type().is_symlink() && m.file_type().is_dir())
                .unwrap_or(false)
            {
                scan_file(&chat::path(&p));
            }
        }
    }
    best
}

fn resolve_owner_tz_offset_secs(state_dir: &Path, cfg: &Config) -> Option<i32> {
    let owner_uid = cfg
        .slack
        .owner_user_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| slack::read_status(state_dir).and_then(|s| s.owner_user_id))?;
    let moss_home = moss::home_dir(state_dir);
    let card = get_contact(&moss_home, &owner_uid, &CallerScope::OwnerPrivate)
        .ok()
        .flatten()?;
    card.tz_offset_secs
        .or_else(|| card.timezone.as_deref().and_then(infer_tz_offset_secs))
}

fn owner_local_hhmm(state_dir: &Path, cfg: &Config, ts_ms: i64) -> (u8, u8) {
    if let Some(offset_secs) = resolve_owner_tz_offset_secs(state_dir, cfg) {
        let local_secs = ts_ms
            .div_euclid(1_000)
            .saturating_add(i64::from(offset_secs));
        let secs_in_day = local_secs.rem_euclid(86_400);
        let hour = (secs_in_day / 3_600) as u8;
        let minute = ((secs_in_day % 3_600) / 60) as u8;
        return (hour, minute);
    }
    let dt = CronDateTime::from_local_unix_ms(ts_ms);
    (dt.hour, dt.minute)
}

/// Return `true` only when `ts_ms` falls inside Owner's daytime waking window
/// (`09:15 <= local < 20:30` in Owner's contact timezone, falling back to host local clock)
/// AND outside any configured `slack.quiet_hours` evaluated in that same Owner clock.
pub fn is_dream_story_delivery_window(state_dir: &Path, cfg: &Config, ts_ms: i64) -> bool {
    let (hour, minute) = owner_local_hhmm(state_dir, cfg, ts_ms);
    let quiet_active = cfg
        .slack
        .quiet_hours
        .as_deref()
        .and_then(|raw| QuietHours::parse(raw).ok())
        .is_some_and(|qh| qh.contains_hhmm(hour, minute));
    if quiet_active {
        return false;
    }
    is_owner_daytime_story_window(hour, minute)
}

fn enqueue_dream_digest_notice(
    state_dir: &Path,
    cfg: &Config,
    report: &DreamReport,
    ts_ms: i64,
) -> Result<()> {
    let Some(story) = report.dream_story.as_deref().and_then(validate_dream_story) else {
        bail!("dream report has no valid high-value dream story to deliver");
    };
    let body = sanitize_outbound(&story);
    if body.is_empty() {
        bail!("dream story is empty after outbound sanitization");
    }
    let notice = ProactiveNotice {
        schema: PROACTIVE_NOTICE_SCHEMA,
        id: new_notice_id(ts_ms),
        kind: ProactiveNoticeKind::Heartbeat,
        title: PROACTIVE_NO_HEADER_TITLE.to_string(),
        body,
        target_channel: cfg.slack.home_channel_id.clone(),
        target_thread_ts: None,
        dedup_key: Some(format!("dream:{}", report.run_id)),
        created_at_ms: ts_ms,
    };
    enqueue_notice(state_dir, &notice)?;
    Ok(())
}

/// Flush a deferred high-value Dream story once Owner's daytime waking window opens.
/// Returns `true` when a pending story was delivered to the Owner DM notice queue.
pub fn flush_pending_dream_digest(
    state_dir: &Path,
    cfg: &Config,
    now_epoch_ms: i64,
    say: &dyn Fn(&str),
) -> bool {
    let store = DreamStore::new(state_dir);
    let mut state = store.load_state();
    let Some(run_id) = state.pending_digest_run_id.clone() else {
        return false;
    };
    if !cfg.slack.enabled {
        return false;
    }
    if !is_dream_story_delivery_window(state_dir, cfg, now_epoch_ms) {
        return false;
    }
    let Some(mut report) = store.load_report(&run_id) else {
        state.pending_digest_run_id = None;
        let _ = store.save_state(&state);
        return false;
    };
    let stale = now_epoch_ms.saturating_sub(report.finished_at_ms) > DREAM_STORY_MAX_AGE_MS;
    let cooldown_active = state
        .last_story_sent_at_ms
        .is_some_and(|prev| now_epoch_ms.saturating_sub(prev) < DREAM_STORY_MIN_INTERVAL_MS);
    if report.digest_delivered || stale || !report.has_high_value_story() || cooldown_active {
        state.pending_digest_run_id = None;
        let _ = store.save_state(&state);
        return false;
    }
    match enqueue_dream_digest_notice(state_dir, cfg, &report, now_epoch_ms) {
        Ok(()) => {
            report.digest_delivered = true;
            let _ = store.save_report(&report);
            state.last_story_sent_at_ms = Some(now_epoch_ms);
            state.pending_digest_run_id = None;
            let _ = store.save_state(&state);
            say(&format!(
                "proactive: flushed pending Moss Dream story ({run_id})"
            ));
            true
        }
        Err(e) => {
            say(&format!(
                "proactive: failed flushing pending Moss Dream story ({run_id}): {e:#}"
            ));
            false
        }
    }
}

/// Run a complete Moss Dream cycle:
/// 1. Stage 1 deterministic collectors & safe hygiene across enabled modules.
/// 2. Optional Stage 2 isolated reflection pass (`!no_llm && !dry_run` + non-empty evidence).
/// 3. Report & state persistence (skipped in `dry_run`).
/// 4. Strict high-value Dream story delivery during Owner's daytime window (or clean deferral).
pub fn run_dream_cycle(
    state_dir: &Path,
    cfg: &Config,
    opts: DreamRunOptions,
) -> Result<DreamReport> {
    let zh = crate::i18n::lang() == crate::i18n::Lang::Zh;
    run_dream_cycle_inner(state_dir, cfg, opts, zh, now_ms, |bundle, lang_zh| {
        run_isolated_dream_reflection(cfg, bundle, lang_zh)
    })
}

fn run_dream_cycle_inner<C, F>(
    state_dir: &Path,
    cfg: &Config,
    opts: DreamRunOptions,
    zh: bool,
    clock: C,
    reflect_fn: F,
) -> Result<DreamReport>
where
    C: Fn() -> i64,
    F: FnOnce(&DreamEvidenceBundle, bool) -> Result<DreamReflection>,
{
    let started_at_ms = clock();
    let run_id = format!("dream-{started_at_ms}");
    let trigger = opts.trigger.unwrap_or(DreamTrigger::Manual);
    let dream_cfg = cfg.moss.dream.clamped();
    let store = DreamStore::new(state_dir);

    // Gate check for scheduled runs (unless forced) and active-turn safety for non-forced runs
    if !opts.force && !opts.dry_run {
        if trigger == DreamTrigger::Scheduled {
            let state = store.load_state();
            let gate = gather_dream_gate_input(state_dir, cfg, false, started_at_ms);
            let elig = evaluate_dream_eligibility(dream_cfg, &state, gate);
            if !elig.eligible {
                return Ok(DreamReport {
                    run_id,
                    started_at_ms,
                    finished_at_ms: clock(),
                    trigger,
                    mode: DreamMode::DeterministicOnly,
                    status: DreamStatus::Skipped,
                    skip_reason: Some(elig.reason),
                    error: None,
                    dry_run: false,
                    modules: Vec::new(),
                    actions_applied: Vec::new(),
                    proposals_created: Vec::new(),
                    digest_markdown: String::new(),
                    digest_delivered: false,
                    worth_sharing: false,
                    dream_story: None,
                });
            }
        } else if is_owner_turn_active(state_dir) {
            return Ok(DreamReport {
                run_id,
                started_at_ms,
                finished_at_ms: clock(),
                trigger,
                mode: DreamMode::DeterministicOnly,
                status: DreamStatus::Skipped,
                skip_reason: Some("owner_turn_active".into()),
                error: None,
                dry_run: false,
                modules: Vec::new(),
                actions_applied: Vec::new(),
                proposals_created: Vec::new(),
                digest_markdown: String::new(),
                digest_delivered: false,
                worth_sharing: false,
                dream_story: None,
            });
        }
    }

    // Stage 1: Deterministic collectors & safe hygiene
    let stage1 = run_stage1_collectors(
        state_dir,
        dream_cfg,
        cfg.moss.is_kube_enabled(),
        started_at_ms,
        opts.dry_run,
        opts.only_module,
        zh,
    );

    let has_evidence = stage1.has_evidence();
    let evidence = stage1.evidence;
    let mut report = DreamReport {
        run_id: run_id.clone(),
        started_at_ms,
        finished_at_ms: started_at_ms,
        trigger,
        mode: DreamMode::DeterministicOnly,
        status: DreamStatus::Completed,
        skip_reason: None,
        error: None,
        dry_run: opts.dry_run,
        modules: stage1.modules,
        actions_applied: stage1.actions_applied,
        proposals_created: Vec::new(),
        digest_markdown: String::new(),
        digest_delivered: false,
        worth_sharing: false,
        dream_story: None,
    };

    // Stage 2: Optional isolated LLM reflection (NEVER touches OwnerMain context or tmux)
    let mut llm_digest: Option<String> = None;
    if !opts.no_llm && !opts.dry_run && has_evidence {
        if let Ok(reflection) = reflect_fn(&evidence, zh) {
            report.mode = DreamMode::Hybrid;
            let date_label = rfc3339(started_at_ms)
                .get(..10)
                .unwrap_or("dream")
                .to_string();

            // 1. Safe incremental memory notes -> memory/dream-notes.md
            if !reflection.memory_notes.is_empty() {
                if let Ok(added) =
                    append_dream_notes(state_dir, &date_label, &reflection.memory_notes)
                {
                    if added > 0 {
                        report.actions_applied.push(if zh {
                            format!("沉淀 {added} 条整理笔记到夜间记忆")
                        } else {
                            format!("Added {added} consolidated bullet(s) to nightly memory notes")
                        });
                    }
                }
            }

            // 2. Safe colleague refinements (lossless, never overwrites high/confirmed MBTI)
            for hint in &reflection.colleague_updates {
                if let Ok(Some(desc)) = apply_safe_colleague_hint(state_dir, hint) {
                    report.actions_applied.push(desc);
                }
            }

            // 3. Self-upgrade proposals (recorded as proposals only; NEVER mutates base skills/SOUL.md)
            for idea in reflection.upgrade_ideas.iter().take(5) {
                let clean = sanitize_dream_snippet(idea, 220);
                if !clean.is_empty() && !contains_internal_leak(&clean) {
                    report.proposals_created.push(clean);
                }
            }

            // 4. Private console digest (accepted ONLY when non-empty & zero-leak; NEVER sent to Slack)
            if let Some(raw_digest) = reflection.morning_digest.as_deref() {
                let trimmed = raw_digest.trim();
                if !trimmed.is_empty() && !contains_internal_leak(trimmed) {
                    llm_digest = Some(trimmed.to_string());
                }
            }

            // 5. High-value Owner-facing Dream story (strictly validated; silent by default)
            report.worth_sharing = reflection.worth_sharing;
            if let Some(story) = reflection
                .dream_story
                .as_deref()
                .and_then(validate_dream_story)
            {
                report.dream_story = Some(story);
            }

            // 6. Optional cross-Topic proactive value sharing (strictly gated by 3 hard guardrails)
            if !reflection.topic_shares.is_empty() {
                let share_ts = clock();
                let share_dt = CronDateTime::from_local_unix_ms(share_ts);
                let host_quiet = cfg
                    .slack
                    .quiet_hours
                    .as_deref()
                    .and_then(|raw| QuietHours::parse(raw).ok())
                    .is_some_and(|qh| qh.contains_hhmm(share_dt.hour, share_dt.minute));
                let gate = TopicShareGateContext {
                    now_ms: share_ts,
                    fallback_local_hour: share_dt.hour,
                    host_quiet_hours_active: host_quiet,
                };
                let cooldown_store = TopicProactiveCooldownStore::new(state_dir);
                let mut cooldown_data = cooldown_store.load();

                for share in reflection.topic_shares.iter().take(3) {
                    if !cfg.slack.enabled {
                        let audit_line = json!({
                            "schema": 1,
                            "at": rfc3339(share_ts),
                            "by": "dream",
                            "action": "dream_topic_share",
                            "args": [share.channel_id],
                            "outcome": "skipped",
                            "message": "skipped topic share: slack_disabled",
                        });
                        let _ = append_audit(&audit_path(state_dir), &audit_line.to_string());
                        continue;
                    }
                    match evaluate_topic_share(share, &evidence.active_topics, &cooldown_data, gate)
                    {
                        TopicShareDecision::Allow {
                            channel_id,
                            verified_mentions,
                            formatted_message,
                        } => {
                            let body = sanitize_outbound(&formatted_message);
                            if body.trim().is_empty() {
                                let audit_line = json!({
                                    "schema": 1,
                                    "at": rfc3339(share_ts),
                                    "by": "dream",
                                    "action": "dream_topic_share",
                                    "args": [channel_id],
                                    "outcome": "skipped",
                                    "message": "skipped topic share: empty_after_sanitize",
                                });
                                let _ =
                                    append_audit(&audit_path(state_dir), &audit_line.to_string());
                                continue;
                            }
                            let notice = ProactiveNotice {
                                schema: PROACTIVE_NOTICE_SCHEMA,
                                id: new_notice_id(share_ts),
                                kind: ProactiveNoticeKind::TopicShare,
                                title: PROACTIVE_NO_HEADER_TITLE.to_string(),
                                body,
                                target_channel: Some(channel_id.clone()),
                                target_thread_ts: None,
                                dedup_key: Some(format!(
                                    "dream-topic-share:{}:{channel_id}",
                                    report.run_id
                                )),
                                created_at_ms: share_ts,
                            };
                            if enqueue_notice(state_dir, &notice).is_ok() {
                                cooldown_data
                                    .last_shared_at_ms
                                    .insert(channel_id.clone(), share_ts);
                                let _ = cooldown_store.save(&cooldown_data);
                                let audit_line = json!({
                                    "schema": 1,
                                    "at": rfc3339(share_ts),
                                    "by": "dream",
                                    "action": "dream_topic_share",
                                    "args": [channel_id],
                                    "outcome": "done",
                                    "channel": channel_id,
                                    "mentions": verified_mentions,
                                    "message": format!(
                                        "Delivered proactive value share to {channel_id} ({} mention(s))",
                                        verified_mentions.len()
                                    ),
                                });
                                let _ =
                                    append_audit(&audit_path(state_dir), &audit_line.to_string());
                                report.actions_applied.push(if zh {
                                    format!("向主题频道 {channel_id} 主动分享了一条高价值进展")
                                } else {
                                    format!(
                                        "Shared a high-value update in topic channel {channel_id}"
                                    )
                                });
                            } else {
                                let audit_line = json!({
                                    "schema": 1,
                                    "at": rfc3339(share_ts),
                                    "by": "dream",
                                    "action": "dream_topic_share",
                                    "args": [channel_id],
                                    "outcome": "failed",
                                    "message": format!("failed enqueueing topic share for {channel_id}"),
                                });
                                let _ =
                                    append_audit(&audit_path(state_dir), &audit_line.to_string());
                            }
                        }
                        TopicShareDecision::Reject { reason } => {
                            let audit_line = json!({
                                "schema": 1,
                                "at": rfc3339(share_ts),
                                "by": "dream",
                                "action": "dream_topic_share",
                                "args": [share.channel_id],
                                "outcome": "skipped",
                                "message": format!("skipped topic share: {reason}"),
                            });
                            let _ = append_audit(&audit_path(state_dir), &audit_line.to_string());
                        }
                    }
                }
            }
        }
    }

    report.digest_markdown = llm_digest.unwrap_or_else(|| render_deterministic_digest(&report, zh));
    report.finished_at_ms = clock();

    // Persistence & strict daytime Dream story delivery (skipped on dry-run)
    if !opts.dry_run {
        let _ = store.save_report(&report);
        let mut state = store.load_state();
        state.last_run_at_ms = Some(report.finished_at_ms);
        state.last_run_id = Some(report.run_id.clone());
        state.last_status = Some(report.status);
        state.last_trigger = Some(report.trigger);
        state.consecutive_failures = 0;
        state.total_runs = state.total_runs.saturating_add(1);

        let deliver_digest = opts
            .deliver_digest_override
            .unwrap_or(dream_cfg.deliver_digest);
        if deliver_digest && cfg.slack.enabled && report.has_high_value_story() {
            let cooldown_active = !opts.force
                && state.last_story_sent_at_ms.is_some_and(|prev| {
                    report.finished_at_ms.saturating_sub(prev) < DREAM_STORY_MIN_INTERVAL_MS
                });
            if !cooldown_active {
                if !is_dream_story_delivery_window(state_dir, cfg, report.finished_at_ms) {
                    state.pending_digest_run_id = Some(report.run_id.clone());
                } else if enqueue_dream_digest_notice(
                    state_dir,
                    cfg,
                    &report,
                    report.finished_at_ms,
                )
                .is_ok()
                {
                    report.digest_delivered = true;
                    state.last_story_sent_at_ms = Some(report.finished_at_ms);
                    state.pending_digest_run_id = None;
                    let _ = store.save_report(&report);
                }
            }
        }
        let _ = store.save_state(&state);
    }

    Ok(report)
}

// ------------------------------------------------------------------ Stage 2 Isolated Subprocess

fn serialize_bounded_evidence(bundle: &DreamEvidenceBundle) -> String {
    let mut trimmed = bundle.clone();
    loop {
        if let Ok(json) = serde_json::to_string(&trimmed) {
            if json.len() <= MAX_EVIDENCE_JSON_BYTES {
                return json;
            }
        }
        // Trim longest note vector from the back until compact enough
        let lens = [
            trimmed.memory_space_notes.len(),
            trimmed.slack_voice_notes.len(),
            trimmed.colleague_notes.len(),
            trimmed.fleet_ops_notes.len(),
        ];
        let max_len = lens.into_iter().max().unwrap_or(0);
        if max_len == 0 {
            if !trimmed.active_topics.is_empty() {
                trimmed.active_topics.pop();
                continue;
            }
            return "{}".to_string();
        }
        if trimmed.memory_space_notes.len() == max_len {
            trimmed.memory_space_notes.pop();
        } else if trimmed.slack_voice_notes.len() == max_len {
            trimmed.slack_voice_notes.pop();
        } else if trimmed.colleague_notes.len() == max_len {
            trimmed.colleague_notes.pop();
        } else {
            trimmed.fleet_ops_notes.pop();
        }
    }
}

fn build_dream_reflection_prompt(bundle: &DreamEvidenceBundle, zh: bool) -> String {
    let evidence_json = serialize_bounded_evidence(bundle);
    let (lang_hint, story_length_hint) = if zh {
        (
            "Write `memory_notes`, `upgrade_ideas`, private `morning_digest`, and (only when `worth_sharing=true`) `dream_story` in natural spoken Chinese.",
            "60-180 Chinese characters",
        )
    } else {
        (
            "Write `memory_notes`, `upgrade_ideas`, private `morning_digest`, and (only when `worth_sharing=true`) `dream_story` in natural spoken English.",
            "40-90 English words",
        )
    };
    format!(
        "You are Moss running your private subconscious overnight consolidation (Dream).\n\
         Dream is private by default: silently organize memory, refine colleague cues, and note self-upgrade ideas on disk WITHOUT messaging Owner on Slack.\n\
         Analyze the compact redacted Stage-1 evidence JSON below and respond ONLY with a single JSON object matching this schema:\n\
         {{\n\
           \"memory_notes\": [\"concise durable takeaway (max 3)\"],\n\
           \"colleague_updates\": [{{\"user_id\":\"U...\",\"language\":\"zh|en\",\"mbti\":\"INTJ\",\"mbti_confidence\":\"low|medium\",\"mbti_notes\":\"brief communication cue\"}}],\n\
           \"upgrade_ideas\": [\"high-impact self-upgrade proposal for Owner review (max 3)\"],\n\
           \"morning_digest\": \"optional brief private note for the local console archive (never sent to Slack)\",\n\
           \"worth_sharing\": false,\n\
           \"dream_story\": null,\n\
           \"topic_shares\": []\n\
         }}\n\
         STRICT RULES:\n\
         - Do NOT modify any files or call any tools.\n\
         - NEVER include filesystem paths, config/prompt filenames (SOUL.md, USER.md, PERSONA_DIALS.md, config.toml), raw 26-char ULIDs, or internal codenames.\n\
         - NEVER suggest MBTI changes for colleagues marked `mbti_locked=true`.\n\
         - DEFAULT TO SILENCE: Set `\"worth_sharing\": false`, `\"dream_story\": null`, and `\"topic_shares\": []` for routine maintenance, minor warnings, status-quo health checks, or small tweaks.\n\
         - HIGH-VALUE BAR ONLY: Set `\"worth_sharing\": true` ONLY for a genuinely major upgrade, breakthrough realization, or meaningful self-evolution worth casually sharing.\n\
         - DREAM STORY VOICE (ONLY when `worth_sharing` is true): Write `dream_story` as a single short paragraph (2-4 sentences, {story_length_hint}) in plain spoken human language — warm, lightly humorous, and artistically stylized. Hint at the feeling of the breakthrough through playful dream imagery rather than technical explanation.\n\
         - FORBIDDEN IN `dream_story`: NEVER use bullet points or numbered lists; NEVER mention counts or numbers (errors, warnings, tasks, todos, hours, briefs); NEVER reveal internal audit, log, memory, or formatting details; NEVER use robotic greetings or sign-offs (e.g. \"早安！帮你整理好了今天的重点\", \"新的一天祝你顺心\", \"有需要随时叫我\", \"Good morning! Here is your morning summary\").\n\
         - OPTIONAL `topic_shares` (DEFAULT `[]`): Emit `{{\"channel_id\":\"C...\",\"mention_uids\":[\"U...\"],\"message\":\"1-2 natural colleague sentences\"}}` ONLY when a genuinely high-value capability upgrade or insight directly helps a listed `active_topics` channel's work/colleagues. STRICT ISOLATION: `channel_id` MUST come from `active_topics` (never Owner DM), `mention_uids` MUST come from that topic's `members` (max 2, NEVER `<!channel>`/`<!here>`/`<!everyone>`), ZERO Owner private details or cross-channel leaks, and ZERO bullet lists or ops jargon.\n\
         - {lang_hint}\n\n\
         [Evidence JSON]\n\
         {evidence_json}\n"
    )
}

fn resolve_dream_cli_backend(cfg: &Config) -> Result<(AgentKind, String)> {
    #[cfg(test)]
    if let Ok(bin) = std::env::var("CC_MOSS_DREAM_TEST_CLI_BIN") {
        let trimmed = bin.trim();
        if !trimmed.is_empty() {
            return Ok((AgentKind::Agy, trimmed.to_string()));
        }
    }
    match cfg.moss.backend {
        AgentKind::Agy => {
            if let Ok(bin) = super::launch::agy_bin() {
                return Ok((AgentKind::Agy, bin));
            }
            if let Ok(bin) = super::launch::claude_bin() {
                return Ok((AgentKind::Claude, bin));
            }
            bail!("neither `agy` nor `claude` CLI available for Stage-2 reflection")
        }
        AgentKind::Claude => {
            if let Ok(bin) = super::launch::claude_bin() {
                return Ok((AgentKind::Claude, bin));
            }
            if let Ok(bin) = super::launch::agy_bin() {
                return Ok((AgentKind::Agy, bin));
            }
            bail!("neither `claude` nor `agy` CLI available for Stage-2 reflection")
        }
    }
}

fn run_isolated_dream_reflection(
    cfg: &Config,
    bundle: &DreamEvidenceBundle,
    zh: bool,
) -> Result<DreamReflection> {
    let (backend, bin) = resolve_dream_cli_backend(cfg)?;
    let prompt = build_dream_reflection_prompt(bundle, zh);

    let mut cmd = Command::new(&bin);
    cmd.env_clear();
    for key in SAFE_DREAM_CLI_ENV {
        if let Ok(val) = std::env::var(key) {
            cmd.env(key, val);
        }
    }
    match backend {
        AgentKind::Agy => {
            cmd.env("AGY_CLI_DISABLE_AUTO_UPDATE", "true");
            cmd.args([
                "-p",
                &prompt,
                "--disable-slash-commands",
                "--output-format",
                "text",
                "--print-timeout",
                &format!("{DREAM_REFLECTION_TIMEOUT_SECS}s"),
                "--sandbox",
                "--effort",
                "low",
            ]);
        }
        AgentKind::Claude => {
            cmd.env("DISABLE_AUTOUPDATER", "1");
            cmd.args([
                "-p",
                &prompt,
                "--no-session-persistence",
                "--output-format",
                "text",
                "--permission-mode",
                "dontAsk",
                "--effort",
                "low",
            ]);
        }
    }

    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());

    let mut child = cmd
        .spawn()
        .with_context(|| format!("failed to spawn isolated dream reflection subprocess `{bin}`"))?;

    let mut stdout_pipe = child
        .stdout
        .take()
        .context("missing stdout pipe on dream reflection subprocess")?;
    let reader_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let mut limited = (&mut stdout_pipe).take(DREAM_REFLECTION_MAX_OUTPUT_BYTES as u64);
        let _ = limited.read_to_end(&mut buf);
        String::from_utf8_lossy(&buf).into_owned()
    });

    let deadline = Instant::now() + Duration::from_secs(DREAM_REFLECTION_TIMEOUT_SECS);
    let status = loop {
        match child.try_wait()? {
            Some(st) => break st,
            None => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = reader_handle.join();
                    bail!("dream reflection subprocess timed out after {DREAM_REFLECTION_TIMEOUT_SECS}s");
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    };
    let stdout = reader_handle.join().unwrap_or_default();
    if !status.success() {
        bail!("dream reflection subprocess exited with status {status}");
    }
    parse_dream_reflection_json(&stdout)
        .context("dream reflection subprocess returned non-JSON or malformed reflection")
}

// ------------------------------------------------------------------ CLI Parsing & Handlers

fn ensure_owner_or_main_moss(state_dir: &Path) -> Result<()> {
    if let Ok(role) = std::env::var(moss::ROLE_ENV) {
        let r = role.trim();
        if r == WORKER_ROLE || r == moss_core::moss::orchestrator::SUBTASK_ROLE {
            bail!("`moss dream` is Plane-A only and blocked for channel workers and subtasks");
        }
    }
    if is_worker_context_for(state_dir) {
        bail!("`moss dream` is Plane-A only and blocked inside a channel worker workspace");
    }
    Ok(())
}

/// Parse a local hour window such as `"2-6"`, `"02-06"`, `"02:00-06:00"`, or `"23-5"`.
pub fn parse_window_hours(raw: &str) -> Result<(u8, u8)> {
    let trimmed = raw.trim();
    let Some((lhs, rhs)) = trimmed.split_once('-') else {
        bail!("invalid --window `{raw}`; expected START-END (e.g. `2-6` or `02:00-06:00`)");
    };
    let parse_hour = |part: &str| -> Result<u8> {
        let p = part.trim();
        let hour_part = p.split(':').next().unwrap_or(p).trim();
        let h: u8 = hour_part
            .parse()
            .with_context(|| format!("invalid hour `{part}` in --window `{raw}`"))?;
        if h > 23 {
            bail!("hour `{h}` out of range 0..=23 in --window `{raw}`");
        }
        Ok(h)
    };
    Ok((parse_hour(lhs)?, parse_hour(rhs)?))
}

/// Parse an explicit boolean switch (`on`/`off`/`true`/`false`/`1`/`0`).
pub fn parse_on_off(raw: &str, flag_name: &str) -> Result<bool> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "on" | "true" | "1" | "yes" => Ok(true),
        "off" | "false" | "0" | "no" => Ok(false),
        _ => bail!("invalid value `{raw}` for {flag_name}; expected `on` or `off`"),
    }
}

/// Execute `cc-moss moss dream <status|run|history|config>`.
pub fn run_cli(action: DreamAction) -> Result<()> {
    let state_dir = effective_state_dir();
    ensure_owner_or_main_moss(&state_dir)?;
    let cfg_file = config_path();
    run_cli_with_paths(&state_dir, &cfg_file, action)
}

fn run_cli_with_paths(state_dir: &Path, cfg_file: &Path, action: DreamAction) -> Result<()> {
    let cfg = Config::load_from(cfg_file).unwrap_or_default();
    let store = DreamStore::new(state_dir);
    let zh = crate::i18n::lang() == crate::i18n::Lang::Zh;

    match action {
        DreamAction::Status { json: as_json } => {
            let now_epoch = now_ms();
            let dream_cfg = cfg.moss.dream.clamped();
            let state = store.load_state();
            let gate = gather_dream_gate_input(state_dir, &cfg, false, now_epoch);
            let eligibility = evaluate_dream_eligibility(dream_cfg, &state, gate);
            let latest = store.latest_report();

            if as_json {
                let payload = json!({
                    "schema": 1,
                    "host_mode_enabled": gate.host_mode_enabled,
                    "config": dream_cfg,
                    "state": state,
                    "eligibility": eligibility,
                    "latest_report": latest,
                });
                println!("{}", serde_json::to_string_pretty(&payload)?);
                return Ok(());
            }

            if zh {
                println!(
                    "Moss Dream 状态：{}",
                    if dream_cfg.enabled {
                        "已开启"
                    } else {
                        "已关闭"
                    }
                );
                println!(
                    "  窗口：{:02}:00–{:02}:00 | 最少空闲：{} 分钟 | 最短间隔：{} 小时 | 晨报：{}",
                    dream_cfg.window_start_hour,
                    dream_cfg.window_end_hour,
                    dream_cfg.min_idle_mins,
                    dream_cfg.min_interval_hours,
                    if dream_cfg.deliver_digest {
                        "开"
                    } else {
                        "关"
                    }
                );
                println!(
                    "  当前资格：{}（{}）",
                    if eligibility.eligible {
                        "可运行"
                    } else {
                        "等待中"
                    },
                    eligibility.reason
                );
                println!(
                    "  累计运行：{} 次 | 待发晨报：{}",
                    state.total_runs,
                    state.pending_digest_run_id.as_deref().unwrap_or("无")
                );
                if let Some(rep) = latest {
                    println!(
                        "  最近一次：{} | {} | {} | 发现 {} / 收口 {} / 建议 {}",
                        rep.run_id,
                        rep.status.as_str(),
                        rep.mode.as_str(),
                        rep.total_findings(),
                        rep.total_actions(),
                        rep.proposals_created.len()
                    );
                }
            } else {
                println!(
                    "Moss Dream: {}",
                    if dream_cfg.enabled {
                        "enabled"
                    } else {
                        "disabled"
                    }
                );
                println!(
                    "  Window: {:02}:00-{:02}:00 | Min idle: {}m | Min interval: {}h | Digest: {}",
                    dream_cfg.window_start_hour,
                    dream_cfg.window_end_hour,
                    dream_cfg.min_idle_mins,
                    dream_cfg.min_interval_hours,
                    if dream_cfg.deliver_digest {
                        "on"
                    } else {
                        "off"
                    }
                );
                println!(
                    "  Eligibility: {} ({})",
                    if eligibility.eligible {
                        "ready"
                    } else {
                        "waiting"
                    },
                    eligibility.reason
                );
                println!(
                    "  Total runs: {} | Pending digest: {}",
                    state.total_runs,
                    state.pending_digest_run_id.as_deref().unwrap_or("none")
                );
                if let Some(rep) = latest {
                    println!(
                        "  Latest run: {} | {} | {} | findings={} actions={} proposals={}",
                        rep.run_id,
                        rep.status.as_str(),
                        rep.mode.as_str(),
                        rep.total_findings(),
                        rep.total_actions(),
                        rep.proposals_created.len()
                    );
                }
            }
            Ok(())
        }

        DreamAction::Run {
            force,
            dry_run,
            no_llm,
            module,
            no_digest,
            json: as_json,
        } => {
            let only_module = match module.as_deref() {
                Some(raw) => Some(DreamModuleId::parse(raw).ok_or_else(|| {
                    anyhow::anyhow!(
                        "unknown --module `{raw}`; expected one of: memory, voice, colleagues, ops"
                    )
                })?),
                None => None,
            };
            let report = run_dream_cycle(
                state_dir,
                &cfg,
                DreamRunOptions {
                    trigger: Some(DreamTrigger::Manual),
                    force,
                    dry_run,
                    no_llm,
                    only_module,
                    deliver_digest_override: no_digest.then_some(false),
                },
            )?;

            if as_json {
                let payload = json!({
                    "schema": 1,
                    "report": report,
                });
                println!("{}", serde_json::to_string_pretty(&payload)?);
                return Ok(());
            }

            if report.status == DreamStatus::Skipped {
                if zh {
                    println!(
                        "已跳过本次 Dream（{}）。如需强制执行请加 --force。",
                        report.skip_reason.as_deref().unwrap_or("unknown")
                    );
                } else {
                    println!(
                        "Dream run skipped ({}). Pass --force to override.",
                        report.skip_reason.as_deref().unwrap_or("unknown")
                    );
                }
                return Ok(());
            }

            println!(
                "[{}] {} ({}) | findings={} actions={} proposals={}{}",
                report.run_id,
                report.status.as_str(),
                report.mode.as_str(),
                report.total_findings(),
                report.total_actions(),
                report.proposals_created.len(),
                if report.dry_run { " [dry-run]" } else { "" }
            );
            if !report.digest_markdown.trim().is_empty() {
                println!("\n{}", report.digest_markdown);
            }
            Ok(())
        }

        DreamAction::History {
            limit,
            json: as_json,
        } => {
            let capped = limit.clamp(1, MAX_RETAINED_RUNS);
            let runs = store.list_reports(capped);
            if as_json {
                let payload = json!({
                    "schema": 1,
                    "runs": runs,
                });
                println!("{}", serde_json::to_string_pretty(&payload)?);
                return Ok(());
            }

            if runs.is_empty() {
                if zh {
                    println!("还没有 Moss Dream 运行记录。");
                } else {
                    println!("No Moss Dream runs recorded yet.");
                }
                return Ok(());
            }

            for r in &runs {
                println!(
                    "{}  {}  {:9}  {:18}  {:9}  findings={} actions={} proposals={}",
                    r.run_id,
                    rfc3339(r.started_at_ms),
                    r.trigger.as_str(),
                    r.mode.as_str(),
                    r.status.as_str(),
                    r.total_findings(),
                    r.total_actions(),
                    r.proposals_created.len()
                );
            }
            Ok(())
        }

        DreamAction::Config {
            enable,
            disable,
            window,
            min_idle,
            min_interval,
            digest,
            module_memory,
            module_voice,
            module_colleagues,
            module_ops,
            json: as_json,
        } => {
            if enable && disable {
                bail!("--enable and --disable cannot be combined");
            }
            let mut updated = cfg.moss.dream.clamped();
            if enable {
                updated.enabled = true;
            }
            if disable {
                updated.enabled = false;
            }
            if let Some(ref w) = window {
                let (s, e) = parse_window_hours(w)?;
                updated.window_start_hour = s;
                updated.window_end_hour = e;
            }
            if let Some(mins) = min_idle {
                updated.min_idle_mins = mins;
            }
            if let Some(hours) = min_interval {
                updated.min_interval_hours = hours;
            }
            if let Some(ref d) = digest {
                updated.deliver_digest = parse_on_off(d, "--digest")?;
            }
            if let Some(ref v) = module_memory {
                updated.modules.memory_space = parse_on_off(v, "--module-memory")?;
            }
            if let Some(ref v) = module_voice {
                updated.modules.slack_voice = parse_on_off(v, "--module-voice")?;
            }
            if let Some(ref v) = module_colleagues {
                updated.modules.colleagues = parse_on_off(v, "--module-colleagues")?;
            }
            if let Some(ref v) = module_ops {
                updated.modules.fleet_ops = parse_on_off(v, "--module-ops")?;
            }

            let saved = save_dream_config_to_path(cfg_file, updated)?;
            if as_json {
                let payload = json!({
                    "schema": 1,
                    "dream": saved,
                });
                println!("{}", serde_json::to_string_pretty(&payload)?);
                return Ok(());
            }

            if zh {
                println!(
                    "已更新 Moss Dream 配置：{} | 窗口 {:02}:00–{:02}:00 | 空闲 {}m | 间隔 {}h | 晨报 {}",
                    if saved.enabled { "开启" } else { "关闭" },
                    saved.window_start_hour,
                    saved.window_end_hour,
                    saved.min_idle_mins,
                    saved.min_interval_hours,
                    if saved.deliver_digest { "开" } else { "关" }
                );
            } else {
                println!(
                    "Updated Moss Dream config: {} | window {:02}:00-{:02}:00 | idle {}m | interval {}h | digest {}",
                    if saved.enabled { "enabled" } else { "disabled" },
                    saved.window_start_hour,
                    saved.window_end_hour,
                    saved.min_idle_mins,
                    saved.min_interval_hours,
                    if saved.deliver_digest { "on" } else { "off" }
                );
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use moss_core::brain::contacts::{get_contact, upsert_contact, ContactUpdate};
    use moss_core::brain::CallerScope;
    use moss_core::moss::dream::{DreamColleagueHint, DREAM_NOTES_REL};
    use moss_core::proactive::list_pending_notices;

    #[test]
    fn run_dream_cycle_respects_dry_run_no_llm_and_only_module() {
        let tmp = tempfile::tempdir().unwrap();
        let state = tmp.path();
        let moss_home = moss::home_dir(state);
        std::fs::create_dir_all(moss_home.join("outbox/tmp")).unwrap();
        let stale = moss_home.join("outbox/tmp/old.tmp");
        std::fs::write(&stale, b"temp").unwrap();

        let cfg = Config::default();

        // Dry run persists NOTHING and leaves state empty
        let dry_rep = run_dream_cycle(
            state,
            &cfg,
            DreamRunOptions {
                trigger: Some(DreamTrigger::Manual),
                force: true,
                dry_run: true,
                no_llm: true,
                only_module: Some(DreamModuleId::MemorySpace),
                deliver_digest_override: Some(false),
            },
        )
        .unwrap();
        assert!(dry_rep.dry_run);
        assert_eq!(dry_rep.mode, DreamMode::DeterministicOnly);
        assert_eq!(dry_rep.status, DreamStatus::Completed);
        assert_eq!(
            dry_rep.modules.iter().filter(|m| m.enabled).count(),
            1,
            "only MemorySpace should be enabled"
        );
        let store = DreamStore::new(state);
        assert_eq!(store.load_state().total_runs, 0);
        assert!(store.list_reports(10).is_empty());

        // Real no-llm run persists report & state
        let rep = run_dream_cycle(
            state,
            &cfg,
            DreamRunOptions {
                trigger: Some(DreamTrigger::Manual),
                force: true,
                dry_run: false,
                no_llm: true,
                only_module: Some(DreamModuleId::MemorySpace),
                deliver_digest_override: Some(false),
            },
        )
        .unwrap();
        assert!(!rep.dry_run);
        assert_eq!(rep.mode, DreamMode::DeterministicOnly);
        assert_eq!(store.load_state().total_runs, 1);
        assert_eq!(store.list_reports(10).len(), 1);
    }

    // Fixed UTC timestamps used across deterministic timezone/window tests:
    // Base day: 2026-12-18T00:00:00Z = 1_797_552_000_000 ms
    const BASE_UTC_MIDNIGHT_MS: i64 = 1_797_552_000_000;

    fn utc_ms(day_offset: i64, hour: i64, minute: i64) -> i64 {
        BASE_UTC_MIDNIGHT_MS + day_offset * 86_400_000 + hour * 3_600_000 + minute * 60_000
    }

    fn seed_owner_with_tz(
        state: &Path,
        cfg: &mut Config,
        tz_offset_secs: Option<i32>,
        timezone: Option<&str>,
    ) {
        let moss_home = moss::home_dir(state);
        std::fs::create_dir_all(&moss_home).unwrap();
        let owner_uid = "U01OWNER001";
        cfg.slack.enabled = true;
        cfg.slack.owner_user_id = Some(owner_uid.into());
        cfg.slack.home_channel_id = Some("D01OWNERDM".into());
        upsert_contact(
            &moss_home,
            &ContactUpdate {
                user_id: owner_uid.into(),
                display_name: Some("Owner".into()),
                timezone: timezone.map(str::to_string),
                tz_offset_secs,
                ..ContactUpdate::default()
            },
        )
        .unwrap();
    }

    fn seed_stage1_evidence(state: &Path, now_epoch_ms: i64) {
        let moss_home = moss::home_dir(state);
        std::fs::create_dir_all(&moss_home).unwrap();
        let recent_iso = rfc3339(now_epoch_ms - 600_000);
        chat::append(
            &moss_home,
            &chat::Line::message("m1", &recent_iso, chat::FROM_MOSS, &"a".repeat(1_500)),
        )
        .unwrap();
    }

    #[test]
    fn owner_timezone_offset_controls_daytime_story_delivery_window() {
        let tmp = tempfile::tempdir().unwrap();
        let state = tmp.path();
        let mut cfg = Config::default();
        // Owner in JST (UTC+9 = 32_400s), even if host is CST (UTC+8)
        seed_owner_with_tz(state, &mut cfg, Some(9 * 3_600), Some("Asia/Tokyo"));

        // 00:20 UTC = 08:20 CST (host), 09:20 JST (Owner) -> ALLOWED
        assert!(is_dream_story_delivery_window(
            state,
            &cfg,
            utc_ms(0, 0, 20)
        ));
        // 00:14 UTC = 09:14 JST -> BLOCKED
        assert!(!is_dream_story_delivery_window(
            state,
            &cfg,
            utc_ms(0, 0, 14)
        ));
        // 00:15 UTC = 09:15 JST -> ALLOWED
        assert!(is_dream_story_delivery_window(
            state,
            &cfg,
            utc_ms(0, 0, 15)
        ));
        // 18:04 UTC (prev day) = 02:04 CST (host), 03:04 JST (Owner) -> BLOCKED
        assert!(!is_dream_story_delivery_window(
            state,
            &cfg,
            utc_ms(-1, 18, 4)
        ));
        // 11:29 UTC = 20:29 JST -> ALLOWED
        assert!(is_dream_story_delivery_window(
            state,
            &cfg,
            utc_ms(0, 11, 29)
        ));
        // 11:30 UTC = 20:30 JST -> BLOCKED
        assert!(!is_dream_story_delivery_window(
            state,
            &cfg,
            utc_ms(0, 11, 30)
        ));

        // Configured quiet_hours are evaluated in Owner's timezone and still block daytime
        cfg.slack.quiet_hours = Some("12:00-13:30".into());
        // 03:30 UTC = 12:30 JST -> inside Owner quiet_hours -> BLOCKED
        assert!(!is_dream_story_delivery_window(
            state,
            &cfg,
            utc_ms(0, 3, 30)
        ));
        // 04:45 UTC = 13:45 JST -> outside quiet_hours & inside daytime -> ALLOWED
        assert!(is_dream_story_delivery_window(
            state,
            &cfg,
            utc_ms(0, 4, 45)
        ));

        // Timezone string inference (no explicit tz_offset_secs) works identically
        let tmp_tz = tempfile::tempdir().unwrap();
        let mut cfg_tz = Config::default();
        seed_owner_with_tz(tmp_tz.path(), &mut cfg_tz, None, Some("Asia/Tokyo"));
        assert!(is_dream_story_delivery_window(
            tmp_tz.path(),
            &cfg_tz,
            utc_ms(0, 0, 20)
        ));
        assert!(!is_dream_story_delivery_window(
            tmp_tz.path(),
            &cfg_tz,
            utc_ms(-1, 18, 4)
        ));
    }

    #[test]
    fn stage2_reflection_applies_safe_updates_and_rejects_leaky_digest() {
        let tmp = tempfile::tempdir().unwrap();
        let state = tmp.path();
        let moss_home = moss::home_dir(state);
        std::fs::create_dir_all(&moss_home).unwrap();

        let daytime_jst_ms = utc_ms(0, 3, 0); // 12:00 JST

        // Seed Owner + colleague + Stage-1 evidence
        let mut cfg = Config::default();
        seed_owner_with_tz(state, &mut cfg, Some(9 * 3_600), Some("Asia/Tokyo"));
        upsert_contact(
            &moss_home,
            &ContactUpdate {
                user_id: "U01DREAM001".into(),
                display_name: Some("Taylor".into()),
                ..ContactUpdate::default()
            },
        )
        .unwrap();
        seed_stage1_evidence(state, daytime_jst_ms);

        let clean_story = "昨晚梦见自己在一间飘着咖啡香的旧书房里，把一堆乱成毛线球的旧纸条理成了一只纸鹤，它刚拍两下翅膀就自己认路飞对了方向，醒来觉得整个人轻快了不少。";

        // Stage 2 returns a leaky private digest (contains SOUL.md) -> private digest falls back,
        // while the valid high-value dream_story is delivered cleanly to Slack during daytime.
        let rep = run_dream_cycle_inner(
            state,
            &cfg,
            DreamRunOptions {
                trigger: Some(DreamTrigger::Manual),
                force: true,
                dry_run: false,
                no_llm: false,
                only_module: None,
                deliver_digest_override: Some(true),
            },
            true,
            || daytime_jst_ms,
            |_bundle, _zh| {
                Ok(DreamReflection {
                    memory_notes: vec!["Prefer file uploads for long audits".into()],
                    colleague_updates: vec![DreamColleagueHint {
                        user_id: "U01DREAM001".into(),
                        language: Some("en".into()),
                        mbti: Some("INTP".into()),
                        mbti_confidence: Some("high".into()), // capped to medium
                        mbti_notes: Some("Concise and analytical".into()),
                    }],
                    upgrade_ideas: vec!["Add auto-canvas threshold hint".into()],
                    morning_digest: Some("Checked SOUL.md at /Users/secret/path".into()),
                    worth_sharing: true,
                    dream_story: Some(clean_story.into()),
                    topic_shares: vec![],
                })
            },
        )
        .unwrap();

        assert_eq!(rep.mode, DreamMode::Hybrid);
        assert!(rep.worth_sharing);
        assert_eq!(rep.dream_story.as_deref(), Some(clean_story));
        assert!(!contains_internal_leak(&rep.digest_markdown));
        assert!(
            !rep.digest_markdown.contains("SOUL.md"),
            "leaky LLM private digest must be rejected"
        );
        assert_eq!(
            rep.proposals_created,
            vec!["Add auto-canvas threshold hint"]
        );
        assert!(moss_home.join(DREAM_NOTES_REL).exists());

        let contact = get_contact(&moss_home, "U01DREAM001", &CallerScope::OwnerPrivate)
            .unwrap()
            .unwrap();
        assert_eq!(contact.language.as_deref(), Some("en"));
        assert_eq!(contact.mbti.as_deref(), Some("INTP"));
        assert_eq!(contact.mbti_confidence.as_deref(), Some("medium"));

        // Delivered Slack notice MUST contain ONLY the clean dream story (never digest_markdown)
        assert!(rep.digest_delivered);
        let notices = list_pending_notices(state).unwrap();
        assert_eq!(notices.len(), 1);
        assert_eq!(notices[0].title, PROACTIVE_NO_HEADER_TITLE);
        assert_eq!(notices[0].body, clean_story);
        assert_eq!(
            DreamStore::new(state).load_state().last_story_sent_at_ms,
            Some(daytime_jst_ms)
        );
    }

    #[test]
    fn ordinary_and_deterministic_dreams_send_zero_slack_notices() {
        let tmp = tempfile::tempdir().unwrap();
        let state = tmp.path();
        let daytime_jst_ms = utc_ms(0, 3, 0); // 12:00 JST

        let mut cfg = Config::default();
        seed_owner_with_tz(state, &mut cfg, Some(9 * 3_600), Some("Asia/Tokyo"));
        seed_stage1_evidence(state, daytime_jst_ms);

        // 1. Deterministic-only run with findings -> ZERO Slack notices, never pending
        let det = run_dream_cycle_inner(
            state,
            &cfg,
            DreamRunOptions {
                trigger: Some(DreamTrigger::Manual),
                force: true,
                dry_run: false,
                no_llm: true,
                only_module: None,
                deliver_digest_override: Some(true),
            },
            true,
            || daytime_jst_ms,
            |_b, _zh| unreachable!("no_llm skips Stage 2"),
        )
        .unwrap();
        assert_eq!(det.mode, DreamMode::DeterministicOnly);
        assert!(det.has_noteworthy_signal());
        assert!(!det.has_high_value_story());
        assert!(!det.digest_delivered);
        assert!(list_pending_notices(state).unwrap().is_empty());
        assert!(DreamStore::new(state)
            .load_state()
            .pending_digest_run_id
            .is_none());

        // 2. Ordinary Hybrid Dream (worth_sharing = false) -> updates memory privately, ZERO Slack notices
        let routine = run_dream_cycle_inner(
            state,
            &cfg,
            DreamRunOptions {
                trigger: Some(DreamTrigger::Manual),
                force: true,
                dry_run: false,
                no_llm: false,
                only_module: None,
                deliver_digest_override: Some(true),
            },
            true,
            || daytime_jst_ms + 60_000,
            |_b, _zh| {
                Ok(DreamReflection {
                    memory_notes: vec!["Keep daily summaries short".into()],
                    colleague_updates: vec![],
                    upgrade_ideas: vec![],
                    morning_digest: Some("Routine private summary for console.".into()),
                    worth_sharing: false,
                    dream_story: None,
                    topic_shares: vec![],
                })
            },
        )
        .unwrap();
        assert_eq!(routine.mode, DreamMode::Hybrid);
        assert!(!routine.has_high_value_story());
        assert!(!routine.digest_delivered);
        assert!(list_pending_notices(state).unwrap().is_empty());
        assert!(DreamStore::new(state)
            .load_state()
            .pending_digest_run_id
            .is_none());
        assert!(moss::home_dir(state).join(DREAM_NOTES_REL).exists());

        // 3. Hybrid Dream whose dream_story is a bulleted ops dump -> rejected, ZERO Slack notices
        let leaky_story = run_dream_cycle_inner(
            state,
            &cfg,
            DreamRunOptions {
                trigger: Some(DreamTrigger::Manual),
                force: true,
                dry_run: false,
                no_llm: false,
                only_module: None,
                deliver_digest_override: Some(true),
            },
            true,
            || daytime_jst_ms + 120_000,
            |_b, _zh| {
                Ok(DreamReflection {
                    memory_notes: vec![],
                    colleague_updates: vec![],
                    upgrade_ideas: vec!["Improve concise formatting".into()],
                    morning_digest: None,
                    worth_sharing: true,
                    dream_story: Some(
                        "早安！昨晚我做了一次安静的夜间复盘，帮你整理好了今天的重点：\n- 零报错、日志里有 15 条非致命告警。"
                            .into(),
                    ),
                    topic_shares: vec![],
                })
            },
        )
        .unwrap();
        assert!(leaky_story.dream_story.is_none());
        assert!(!leaky_story.has_high_value_story());
        assert!(!leaky_story.digest_delivered);
        assert!(list_pending_notices(state).unwrap().is_empty());
    }

    #[test]
    fn high_value_dream_story_defers_overnight_and_flushes_in_owner_daytime() {
        let tmp = tempfile::tempdir().unwrap();
        let state = tmp.path();

        // 03:04 JST = 18:04 UTC previous day (the exact overnight incident time!)
        let overnight_jst_ms = utc_ms(-1, 18, 4);
        let early_morning_jst_ms = utc_ms(0, 0, 14); // 09:14 JST (1 min before window)
        let daytime_open_jst_ms = utc_ms(0, 0, 15); // 09:15 JST (window opens!)

        let mut cfg = Config::default();
        seed_owner_with_tz(state, &mut cfg, Some(9 * 3_600), Some("Asia/Tokyo"));
        seed_stage1_evidence(state, overnight_jst_ms);

        let story = "昨晚梦见自己给一只爱啰嗦的鹦鹉换了支铅笔，它居然学会先画重点再开口，醒来觉得以后和你聊大事会清爽许多。";

        let rep = run_dream_cycle_inner(
            state,
            &cfg,
            DreamRunOptions {
                trigger: Some(DreamTrigger::Scheduled),
                force: true,
                dry_run: false,
                no_llm: false,
                only_module: None,
                deliver_digest_override: Some(true),
            },
            true,
            || overnight_jst_ms,
            |_b, _zh| {
                Ok(DreamReflection {
                    memory_notes: vec!["Distill dense topics into crisp visual briefs".into()],
                    colleague_updates: vec![],
                    upgrade_ideas: vec!["Auto-summarize multi-source briefs before posting".into()],
                    morning_digest: Some("Private overnight summary".into()),
                    worth_sharing: true,
                    dream_story: Some(story.into()),
                    topic_shares: vec![],
                })
            },
        )
        .unwrap();

        assert!(rep.has_high_value_story());
        assert!(!rep.digest_delivered, "must NEVER deliver at 03:04 JST");
        let store = DreamStore::new(state);
        assert_eq!(
            store.load_state().pending_digest_run_id.as_deref(),
            Some(rep.run_id.as_str())
        );
        assert!(list_pending_notices(state).unwrap().is_empty());

        // Still blocked at 09:14 JST -> remains pending, ZERO notices
        assert!(!flush_pending_dream_digest(
            state,
            &cfg,
            early_morning_jst_ms,
            &|_| {}
        ));
        assert_eq!(
            store.load_state().pending_digest_run_id.as_deref(),
            Some(rep.run_id.as_str())
        );
        assert!(list_pending_notices(state).unwrap().is_empty());

        // 09:15 JST -> flushes cleanly with ONLY the artistic dream story
        assert!(flush_pending_dream_digest(
            state,
            &cfg,
            daytime_open_jst_ms,
            &|_| {}
        ));
        let st_after = store.load_state();
        assert!(st_after.pending_digest_run_id.is_none());
        assert_eq!(st_after.last_story_sent_at_ms, Some(daytime_open_jst_ms));
        let reloaded_rep = store.load_report(&rep.run_id).unwrap();
        assert!(reloaded_rep.digest_delivered);
        let notices = list_pending_notices(state).unwrap();
        assert_eq!(notices.len(), 1);
        assert_eq!(notices[0].body, story);
    }

    #[test]
    fn dream_story_respects_72h_cooldown_and_18h_expiry() {
        let tmp = tempfile::tempdir().unwrap();
        let state = tmp.path();
        let day0_noon_jst = utc_ms(0, 3, 0); // 12:00 JST

        let mut cfg = Config::default();
        seed_owner_with_tz(state, &mut cfg, Some(9 * 3_600), Some("Asia/Tokyo"));
        seed_stage1_evidence(state, day0_noon_jst);

        let story1 = "昨晚梦见旧码头上的几盏信号灯忽然学会了同步呼吸，整条航道一下子安静又明亮。";
        let story2 = "昨晚梦见口袋里的两张旧地图自己拼成了一张新海图，原本绕远的路忽然有了近道。";

        // 1. First high-value story delivers at day 0 12:00 JST
        let first = run_dream_cycle_inner(
            state,
            &cfg,
            DreamRunOptions {
                trigger: Some(DreamTrigger::Manual),
                force: false,
                dry_run: false,
                no_llm: false,
                only_module: None,
                deliver_digest_override: Some(true),
            },
            true,
            || day0_noon_jst,
            |_b, _zh| {
                Ok(DreamReflection {
                    memory_notes: vec!["Note 1".into()],
                    colleague_updates: vec![],
                    upgrade_ideas: vec!["Major upgrade 1".into()],
                    morning_digest: None,
                    worth_sharing: true,
                    dream_story: Some(story1.into()),
                    topic_shares: vec![],
                })
            },
        )
        .unwrap();
        assert!(first.digest_delivered);
        assert_eq!(list_pending_notices(state).unwrap().len(), 1);

        // 2. Second non-forced run 24h later (< 72h cooldown) -> suppressed silently
        let day1_noon_jst = day0_noon_jst + 24 * 3_600_000;
        seed_stage1_evidence(state, day1_noon_jst);
        let second = run_dream_cycle_inner(
            state,
            &cfg,
            DreamRunOptions {
                trigger: Some(DreamTrigger::Manual),
                force: false,
                dry_run: false,
                no_llm: false,
                only_module: None,
                deliver_digest_override: Some(true),
            },
            true,
            || day1_noon_jst,
            |_b, _zh| {
                Ok(DreamReflection {
                    memory_notes: vec!["Note 2".into()],
                    colleague_updates: vec![],
                    upgrade_ideas: vec!["Major upgrade 2".into()],
                    morning_digest: None,
                    worth_sharing: true,
                    dream_story: Some(story2.into()),
                    topic_shares: vec![],
                })
            },
        )
        .unwrap();
        assert!(second.has_high_value_story());
        assert!(
            !second.digest_delivered,
            "72h cooldown must suppress back-to-back story"
        );
        let store = DreamStore::new(state);
        assert!(store.load_state().pending_digest_run_id.is_none());
        assert_eq!(list_pending_notices(state).unwrap().len(), 1);

        // 3. After 72h cooldown expires, a deferred overnight story older than 18h is dropped on flush
        let day4_night_jst = utc_ms(4, 18, 0); // 03:00 JST on day 5 (> 72h after day 0 noon)
        seed_stage1_evidence(state, day4_night_jst);
        let third = run_dream_cycle_inner(
            state,
            &cfg,
            DreamRunOptions {
                trigger: Some(DreamTrigger::Manual),
                force: false,
                dry_run: false,
                no_llm: false,
                only_module: None,
                deliver_digest_override: Some(true),
            },
            true,
            || day4_night_jst,
            |_b, _zh| {
                Ok(DreamReflection {
                    memory_notes: vec!["Note 3".into()],
                    colleague_updates: vec![],
                    upgrade_ideas: vec!["Major upgrade 3".into()],
                    morning_digest: None,
                    worth_sharing: true,
                    dream_story: Some(story2.into()),
                    topic_shares: vec![],
                })
            },
        )
        .unwrap();
        assert!(!third.digest_delivered);
        assert_eq!(
            store.load_state().pending_digest_run_id.as_deref(),
            Some(third.run_id.as_str())
        );

        // Flush attempted 31h later (10:00 JST next day, > 18h max age) -> expires & clears cleanly
        let stale_daytime_ms = day4_night_jst + 31 * 3_600_000;
        assert!(is_dream_story_delivery_window(
            state,
            &cfg,
            stale_daytime_ms
        ));
        assert!(!flush_pending_dream_digest(
            state,
            &cfg,
            stale_daytime_ms,
            &|_| {}
        ));
        assert!(
            store.load_state().pending_digest_run_id.is_none(),
            "expired deferred story must be cleared"
        );
        assert_eq!(list_pending_notices(state).unwrap().len(), 1);
    }

    #[test]
    fn reflection_prompt_enforces_silence_default_and_storytelling_rules() {
        let bundle = DreamEvidenceBundle::default();
        let zh_prompt = build_dream_reflection_prompt(&bundle, true);
        assert!(zh_prompt.contains("\"worth_sharing\": false"));
        assert!(zh_prompt.contains("\"dream_story\": null"));
        assert!(zh_prompt.contains("\"topic_shares\": []"));
        assert!(zh_prompt.contains("DEFAULT TO SILENCE"));
        assert!(zh_prompt.contains("60-180 Chinese characters"));
        assert!(zh_prompt.contains("FORBIDDEN IN `dream_story`"));
        assert!(zh_prompt.contains("OPTIONAL `topic_shares`"));

        let en_prompt = build_dream_reflection_prompt(&bundle, false);
        assert!(en_prompt.contains("40-90 English words"));
        assert!(en_prompt.contains("private subconscious overnight consolidation"));
    }

    #[test]
    fn dream_topic_shares_deliver_validated_audit_and_enforce_24h_cooldown() {
        use moss_core::brain::channels::{upsert_channel_meta, ChannelMeta};
        use moss_core::moss::act::read_audit_entries;
        use moss_core::moss::topic_share::DreamTopicShare;

        let tmp = tempfile::tempdir().unwrap();
        let state = tmp.path();
        let moss_home = moss::home_dir(state);
        std::fs::create_dir_all(&moss_home).unwrap();

        // 03:00 UTC = 11:00 CST (Alice's work hours) / 22:00 EST (Dave's night hours)
        let daytime_ms = utc_ms(0, 3, 0);
        let mut cfg = Config::default();
        seed_owner_with_tz(state, &mut cfg, Some(8 * 3_600), Some("Asia/Shanghai"));
        seed_stage1_evidence(state, daytime_ms);

        // Seed Alice (CST +8h -> 11:00) and Dave (EST -5h -> 22:00)
        upsert_contact(
            &moss_home,
            &ContactUpdate {
                user_id: "U01ALICE001".into(),
                display_name: Some("Alice".into()),
                role: Some("Design".into()),
                tz_offset_secs: Some(8 * 3_600),
                ..ContactUpdate::default()
            },
        )
        .unwrap();
        upsert_contact(
            &moss_home,
            &ContactUpdate {
                user_id: "U01DAVE0002".into(),
                display_name: Some("Dave".into()),
                role: Some("Backend".into()),
                tz_offset_secs: Some(-5 * 3_600),
                ..ContactUpdate::default()
            },
        )
        .unwrap();

        // Seed joined Topic channel C01DESIGN01 containing Alice & Dave
        upsert_channel_meta(
            &moss_home,
            &ChannelMeta {
                channel_id: "C01DESIGN01".into(),
                name: "design-systems".into(),
                topic: Some("UI polish".into()),
                purpose: Some("Design reviews".into()),
                is_private: false,
                is_member: Some(true),
                member_ids: vec![
                    "U01OWNER001".into(),
                    "U01ALICE001".into(),
                    "U01DAVE0002".into(),
                ],
                ..ChannelMeta::default()
            },
        )
        .unwrap();

        let rep = run_dream_cycle_inner(
            state,
            &cfg,
            DreamRunOptions {
                trigger: Some(DreamTrigger::Manual),
                force: true,
                dry_run: false,
                no_llm: false,
                only_module: None,
                deliver_digest_override: Some(false),
            },
            true,
            || daytime_ms,
            |bundle, _zh| {
                // Stage 1 populated active_topics with C01DESIGN01
                assert!(bundle
                    .active_topics
                    .iter()
                    .any(|t| t.channel_id == "C01DESIGN01"));
                Ok(DreamReflection {
                    memory_notes: vec![],
                    colleague_updates: vec![],
                    upgrade_ideas: vec![],
                    morning_digest: None,
                    worth_sharing: false,
                    dream_story: None,
                    topic_shares: vec![
                        // 1. Valid share mentioning Alice (daytime) + hallucinated UID (must be stripped)
                        DreamTopicShare {
                            channel_id: "C01DESIGN01".into(),
                            mention_uids: vec!["U01ALICE001".into(), "U01GHOST999".into()],
                            message: "刚把可视化设计走查能力升好了，后面评审可以直接 @我一起看。"
                                .into(),
                        },
                        // 2. Unjoined channel -> rejected & audited
                        DreamTopicShare {
                            channel_id: "C01UNKNOWN9".into(),
                            mention_uids: vec![],
                            message: "测试未加入频道拦截。".into(),
                        },
                        // 3. Same joined channel right after delivery -> blocked by 24h cooldown!
                        DreamTopicShare {
                            channel_id: "C01DESIGN01".into(),
                            mention_uids: vec!["U01ALICE001".into()],
                            message: "同一天再发一次应该被 24 小时冷却拦住。".into(),
                        },
                    ],
                })
            },
        )
        .unwrap();

        assert_eq!(rep.mode, DreamMode::Hybrid);
        let notices = list_pending_notices(state).unwrap();
        assert_eq!(
            notices.len(),
            1,
            "only the first valid topic share may enqueue"
        );
        assert_eq!(notices[0].kind, ProactiveNoticeKind::TopicShare);
        assert_eq!(notices[0].target_channel.as_deref(), Some("C01DESIGN01"));
        assert_eq!(
            notices[0].body,
            "<@U01ALICE001> 刚把可视化设计走查能力升好了，后面评审可以直接 @我一起看。"
        );

        // Cooldown persisted on disk
        let cooldown = TopicProactiveCooldownStore::new(state).load();
        assert_eq!(
            cooldown.last_shared_at_ms.get("C01DESIGN01"),
            Some(&daytime_ms)
        );

        // Audit recorded 1 done + 2 skipped
        let audits = read_audit_entries(state, 20);
        let share_audits: Vec<_> = audits
            .iter()
            .filter(|a| a.action.as_deref() == Some("dream_topic_share"))
            .collect();
        assert_eq!(share_audits.len(), 3);
        assert_eq!(
            share_audits.iter().filter(|a| a.outcome == "done").count(),
            1
        );
        assert_eq!(
            share_audits
                .iter()
                .filter(|a| a.outcome == "skipped")
                .count(),
            2
        );
        assert!(share_audits
            .iter()
            .any(|a| a.message.contains("channel_cooldown_active")));
        assert!(share_audits
            .iter()
            .any(|a| a.message.contains("channel_not_joined")));
    }

    #[test]
    fn cli_config_and_parsers_persist_and_validate() {
        assert_eq!(parse_window_hours("2-6").unwrap(), (2, 6));
        assert_eq!(parse_window_hours("23:00-05:00").unwrap(), (23, 5));
        assert!(parse_window_hours("25-6").is_err());
        assert!(parse_on_off("on", "--digest").unwrap());
        assert!(!parse_on_off("off", "--digest").unwrap());
        assert!(parse_on_off("maybe", "--digest").is_err());

        let tmp = tempfile::tempdir().unwrap();
        let state = tmp.path().join("state");
        let cfg_file = tmp.path().join("config.toml");
        run_cli_with_paths(
            &state,
            &cfg_file,
            DreamAction::Config {
                enable: false,
                disable: true,
                window: Some("1-5".into()),
                min_idle: Some(40),
                min_interval: Some(12),
                digest: Some("off".into()),
                module_memory: Some("on".into()),
                module_voice: Some("off".into()),
                module_colleagues: None,
                module_ops: None,
                json: true,
            },
        )
        .unwrap();

        let reloaded = Config::load_from(&cfg_file).unwrap();
        assert!(!reloaded.moss.dream.enabled);
        assert_eq!(reloaded.moss.dream.window_start_hour, 1);
        assert_eq!(reloaded.moss.dream.window_end_hour, 5);
        assert_eq!(reloaded.moss.dream.min_idle_mins, 40);
        assert_eq!(reloaded.moss.dream.min_interval_hours, 12);
        assert!(!reloaded.moss.dream.deliver_digest);
        assert!(reloaded.moss.dream.modules.memory_space);
        assert!(!reloaded.moss.dream.modules.slack_voice);
    }
}
