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
use moss_core::config::{config_path, save_dream_config_to_path, Config};
use moss_core::moss::dream::{
    append_dream_notes, apply_safe_colleague_hint, contains_internal_leak,
    evaluate_dream_eligibility, parse_dream_reflection_json, render_deterministic_digest,
    run_stage1_collectors, sanitize_dream_snippet, DreamEvidenceBundle, DreamGateInput, DreamMode,
    DreamModuleId, DreamReflection, DreamReport, DreamStatus, DreamStore, DreamTrigger,
    MAX_RETAINED_RUNS,
};
use moss_core::moss::{self, chat, inbox, progress};
use moss_core::proactive::{
    enqueue_notice, new_notice_id, CronDateTime, ProactiveNotice, ProactiveNoticeKind, QuietHours,
    PROACTIVE_NOTICE_SCHEMA,
};
use moss_core::registry::Registry;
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

fn is_quiet_hours_now(cfg: &Config, ts_ms: i64) -> bool {
    let dt = CronDateTime::from_local_unix_ms(ts_ms);
    cfg.slack
        .quiet_hours
        .as_deref()
        .and_then(|raw| QuietHours::parse(raw).ok())
        .is_some_and(|qh| qh.contains_hhmm(dt.hour, dt.minute))
}

fn enqueue_dream_digest_notice(
    state_dir: &Path,
    cfg: &Config,
    report: &DreamReport,
    ts_ms: i64,
) -> Result<()> {
    let body = sanitize_outbound(report.digest_markdown.trim());
    if body.is_empty() {
        bail!("dream digest is empty after outbound sanitization");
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

/// Flush any queued Morning Digest deferred during quiet hours once quiet hours end.
/// Returns `true` when a pending digest was delivered to the Owner DM notice queue.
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
    let Some(mut report) = store.load_report(&run_id) else {
        state.pending_digest_run_id = None;
        let _ = store.save_state(&state);
        return false;
    };
    if report.digest_delivered || report.digest_markdown.trim().is_empty() {
        state.pending_digest_run_id = None;
        let _ = store.save_state(&state);
        return false;
    }
    match enqueue_dream_digest_notice(state_dir, cfg, &report, now_epoch_ms) {
        Ok(()) => {
            report.digest_delivered = true;
            let _ = store.save_report(&report);
            state.pending_digest_run_id = None;
            let _ = store.save_state(&state);
            say(&format!(
                "proactive: flushed pending Moss Dream morning digest ({run_id})"
            ));
            true
        }
        Err(e) => {
            say(&format!(
                "proactive: failed flushing pending Moss Dream digest ({run_id}): {e:#}"
            ));
            false
        }
    }
}

/// Run a complete Moss Dream cycle:
/// 1. Stage 1 deterministic collectors & safe hygiene across enabled modules.
/// 2. Optional Stage 2 isolated reflection pass (`!no_llm && !dry_run` + non-empty evidence).
/// 3. Report & state persistence (skipped in `dry_run`).
/// 4. Warm Morning Digest delivery (or deferral to `pending_digest_run_id` inside quiet hours).
pub fn run_dream_cycle(
    state_dir: &Path,
    cfg: &Config,
    opts: DreamRunOptions,
) -> Result<DreamReport> {
    let zh = crate::i18n::lang() == crate::i18n::Lang::Zh;
    run_dream_cycle_inner(state_dir, cfg, opts, zh, |bundle, lang_zh| {
        run_isolated_dream_reflection(cfg, bundle, lang_zh)
    })
}

fn run_dream_cycle_inner<F>(
    state_dir: &Path,
    cfg: &Config,
    opts: DreamRunOptions,
    zh: bool,
    reflect_fn: F,
) -> Result<DreamReport>
where
    F: FnOnce(&DreamEvidenceBundle, bool) -> Result<DreamReflection>,
{
    let started_at_ms = now_ms();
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
                    finished_at_ms: now_ms(),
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
                });
            }
        } else if is_owner_turn_active(state_dir) {
            return Ok(DreamReport {
                run_id,
                started_at_ms,
                finished_at_ms: now_ms(),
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

            // 4. Morning digest (accepted ONLY when non-empty and passes zero-leak hygiene check)
            if let Some(raw_digest) = reflection.morning_digest.as_deref() {
                let trimmed = raw_digest.trim();
                if !trimmed.is_empty() && !contains_internal_leak(trimmed) {
                    llm_digest = Some(trimmed.to_string());
                }
            }
        }
    }

    report.digest_markdown = llm_digest.unwrap_or_else(|| render_deterministic_digest(&report, zh));
    report.finished_at_ms = now_ms();

    // Persistence & Morning Digest delivery (skipped on dry-run)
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
        if deliver_digest && report.has_noteworthy_signal() && cfg.slack.enabled {
            if is_quiet_hours_now(cfg, report.finished_at_ms) {
                state.pending_digest_run_id = Some(report.run_id.clone());
            } else if enqueue_dream_digest_notice(state_dir, cfg, &report, report.finished_at_ms)
                .is_ok()
            {
                report.digest_delivered = true;
                state.pending_digest_run_id = None;
                let _ = store.save_report(&report);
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
    let lang_hint = if zh {
        "Write `morning_digest`, `memory_notes`, and `upgrade_ideas` in natural warm Chinese."
    } else {
        "Write `morning_digest`, `memory_notes`, and `upgrade_ideas` in natural warm English."
    };
    format!(
        "You are Moss running an isolated, read-only overnight consolidation pass.\n\
         Analyze the compact redacted Stage-1 evidence JSON below and respond ONLY with a single JSON object matching this schema:\n\
         {{\n\
           \"memory_notes\": [\"concise durable takeaway (max 3)\"],\n\
           \"colleague_updates\": [{{\"user_id\":\"U...\",\"language\":\"zh|en\",\"mbti\":\"INTJ\",\"mbti_confidence\":\"low|medium\",\"mbti_notes\":\"brief communication cue\"}}],\n\
           \"upgrade_ideas\": [\"high-impact self-upgrade proposal for Owner review (max 3)\"],\n\
           \"morning_digest\": \"warm first-person morning summary (<= 6 bullets)\"\n\
         }}\n\
         STRICT RULES:\n\
         - Do NOT modify any files or call any tools.\n\
         - NEVER include filesystem paths, config/prompt filenames (SOUL.md, USER.md, PERSONA_DIALS.md, config.toml), raw 26-char ULIDs, or internal codenames.\n\
         - NEVER suggest MBTI changes for colleagues marked `mbti_locked=true`.\n\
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

    #[test]
    fn stage2_reflection_applies_safe_updates_and_rejects_leaky_digest() {
        let tmp = tempfile::tempdir().unwrap();
        let state = tmp.path();
        let moss_home = moss::home_dir(state);
        std::fs::create_dir_all(&moss_home).unwrap();

        // Seed a contact and a long reply so Stage 1 emits evidence
        upsert_contact(
            &moss_home,
            &ContactUpdate {
                user_id: "U01DREAM001".into(),
                display_name: Some("Taylor".into()),
                ..ContactUpdate::default()
            },
        )
        .unwrap();
        let now_iso = rfc3339(now_ms());
        chat::append(
            &moss_home,
            &chat::Line::message("m1", &now_iso, chat::FROM_MOSS, &"a".repeat(1_500)),
        )
        .unwrap();

        let mut cfg = Config::default();
        cfg.slack.enabled = true;
        cfg.slack.home_channel_id = Some("D01OWNERDM".into());

        // Stage 2 returns a leaky digest (contains SOUL.md) -> MUST fall back to deterministic digest!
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
            false,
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
                })
            },
        )
        .unwrap();

        assert_eq!(rep.mode, DreamMode::Hybrid);
        assert!(!contains_internal_leak(&rep.digest_markdown));
        assert!(
            !rep.digest_markdown.contains("SOUL.md"),
            "leaky LLM digest must be rejected"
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

        // Morning digest delivered cleanly as a proactive notice
        assert!(rep.digest_delivered);
        let notices = list_pending_notices(state).unwrap();
        assert_eq!(notices.len(), 1);
        assert_eq!(notices[0].title, PROACTIVE_NO_HEADER_TITLE);
    }

    #[test]
    fn quiet_hours_defers_digest_and_flush_delivers_afterward() {
        let tmp = tempfile::tempdir().unwrap();
        let state = tmp.path();
        let moss_home = moss::home_dir(state);
        std::fs::create_dir_all(&moss_home).unwrap();
        let now_iso = rfc3339(now_ms());
        chat::append(
            &moss_home,
            &chat::Line::message("m1", &now_iso, chat::FROM_MOSS, "回「确认」"),
        )
        .unwrap();

        let mut cfg = Config::default();
        cfg.slack.enabled = true;
        cfg.slack.home_channel_id = Some("D01OWNERDM".into());
        // Full-day quiet hours so deferral triggers deterministically
        cfg.slack.quiet_hours = Some("00:00-23:59".into());

        let rep = run_dream_cycle(
            state,
            &cfg,
            DreamRunOptions {
                trigger: Some(DreamTrigger::Manual),
                force: true,
                dry_run: false,
                no_llm: true,
                only_module: Some(DreamModuleId::SlackVoice),
                deliver_digest_override: Some(true),
            },
        )
        .unwrap();
        assert!(!rep.digest_delivered);
        let store = DreamStore::new(state);
        assert_eq!(
            store.load_state().pending_digest_run_id.as_deref(),
            Some(rep.run_id.as_str())
        );
        assert!(list_pending_notices(state).unwrap().is_empty());

        // Quiet hours ended -> flush delivers it and clears pending_digest_run_id
        cfg.slack.quiet_hours = None;
        let flushed = flush_pending_dream_digest(state, &cfg, now_ms(), &|_| {});
        assert!(flushed);
        assert!(store.load_state().pending_digest_run_id.is_none());
        assert_eq!(list_pending_notices(state).unwrap().len(), 1);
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
