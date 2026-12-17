//! `cc-moss hook <event>`: called by Claude Code on every session event.
//!
//! Contract with the agent: never fail, stay fast, and print nothing to stdout
//! except one `systemMessage` JSON on SessionStart outside tmux. Any error is
//! appended to `hook.log` and swallowed.
//!
//! `pre-tool-use` and `permission-request` are the exception to "stay fast":
//! they belong to answering questions from outside ([`super::ask_hook`]) and
//! only print a decision for an answer that arrived.

use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use anyhow::{anyhow, Result};
use moss_core::agent::agy::{self, AgyAgent};
use moss_core::agent::claude::ClaudeAgent;
use moss_core::agent::{Agent, AgentKind, HookKind};
use moss_core::config::Config;
use moss_core::event::{
    Context, Event, SlotHint, StartSource, TmuxLoc, SESSION_ID_ENV, SESSION_NAME_ENV, SLOT_ID_ENV,
};
use moss_core::fs_atomic::{ensure_private_dir, read_no_follow, write_atomic_private};
use moss_core::host::{BackendKind, HostBackend, HostEnv, HostHandle, TmuxBackend};
use moss_core::host_rex::RexBackend;
use moss_core::registry::Registry;
use moss_core::slot::{now_ms, rfc3339, Slot};
use moss_core::team::{LinkKind, ENV_TEAM_LAUNCH_TOKEN, MOSS_ROOT_ID};
use moss_core::tmux::Socket;
use moss_core::{launch_args, moss, naming, proc, store_dir};

const LOG_MAX_BYTES: u64 = 1 << 20;
const HOOK_SIGNALS_DIR: &str = "hook-signals";
const HOOK_SIGNAL_MAX_BYTES: usize = 32 * 1024;
const TOOL_DENIAL_RING_MAX: usize = 16;
const TOOL_DENIAL_RETENTION_MS: i64 = 10 * 60 * 1000;
const TURN_BLEED_RETENTION_MS: i64 = 15 * 60 * 1000;

/// Lightweight per-slot hook telemetry stored at `<state>/daemon/hook-signals/<slot_id>.json`
/// so the daemon's `OrgEventRouter` detects `ToolDeniedLoop` (>=3 denials in 2m),
/// `ContextAnomaly(TurnBleed)` (XML prompt-framing / forged envelope leaks at Stop), and
/// substantive `Stop` turns (busy duration >= 30s, Owner Decision D3) without bloating SQLite.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct HookSignalState {
    #[serde(default)]
    pub tool_denials_ms: Vec<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_denied_tool: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_busy_started_at_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_stop_at_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_stop_busy_duration_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_turn_bleed_at_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_turn_bleed_pattern: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub turn_bleed_window_ms: Vec<i64>,
}

fn hook_signal_path(state_dir: &Path, slot_id: &str) -> Option<PathBuf> {
    let clean = slot_id.trim();
    if clean.is_empty()
        || clean == "."
        || clean == ".."
        || clean.contains('/')
        || clean.contains('\\')
        || clean.contains('\0')
        || clean.starts_with('.')
    {
        return None;
    }
    Some(
        moss_core::daemon::Paths::new(state_dir)
            .dir
            .join(HOOK_SIGNALS_DIR)
            .join(format!("{clean}.json")),
    )
}

/// Read `<state>/daemon/hook-signals/<slot_id>.json` without following symlinks.
pub(crate) fn read_hook_signal(state_dir: &Path, slot_id: &str) -> Option<HookSignalState> {
    let path = hook_signal_path(state_dir, slot_id)?;
    let bytes = read_no_follow(&path, HOOK_SIGNAL_MAX_BYTES).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn mutate_hook_signal(state_dir: &Path, slot_id: &str, mutate: impl FnOnce(&mut HookSignalState)) {
    let Some(path) = hook_signal_path(state_dir, slot_id) else {
        return;
    };
    if let Some(parent) = path.parent() {
        if ensure_private_dir(parent).is_err() {
            return;
        }
    }
    let mut sig = read_hook_signal(state_dir, slot_id).unwrap_or_default();
    mutate(&mut sig);
    if let Ok(mut bytes) = serde_json::to_vec(&sig) {
        bytes.push(b'\n');
        let _ = write_atomic_private(&path, &bytes);
    }
}

pub(crate) fn record_busy_started(state_dir: &Path, slot_id: &str, now_ms: i64) {
    mutate_hook_signal(state_dir, slot_id, |sig| {
        if sig.last_busy_started_at_ms.is_none() {
            sig.last_busy_started_at_ms = Some(now_ms);
        }
    });
}

pub(crate) fn record_stop_signal(state_dir: &Path, slot_id: &str, now_ms: i64) {
    mutate_hook_signal(state_dir, slot_id, |sig| {
        let dur = sig
            .last_busy_started_at_ms
            .map(|started| now_ms.saturating_sub(started).max(0));
        sig.last_stop_at_ms = Some(now_ms);
        sig.last_stop_busy_duration_ms = dur;
        sig.last_busy_started_at_ms = None;
    });
}

/// Inspect the tail of a slot's transcript right when its `Stop` hook fires to catch
/// long-context turn-boundary bleed (raw `<USER_REQUEST>` XML framing or forged
/// `[cc-moss msg #...]` envelopes emitted inside model prose) within 1 second of turn end.
pub(crate) fn inspect_stop_turn_bleed(state_dir: &Path, slot: &Slot, now_ms: i64) {
    let Some(tp) = slot.transcript_path.as_deref() else {
        return;
    };
    let Some(hit) = moss_core::transcript::detect_recent_turn_bleed(Path::new(tp)) else {
        return;
    };
    let hit_ts = if hit.at_ms > 0 { hit.at_ms } else { now_ms };
    mutate_hook_signal(state_dir, &slot.slot_id, |sig| {
        if sig.last_turn_bleed_at_ms == Some(hit_ts) {
            return;
        }
        sig.last_turn_bleed_at_ms = Some(hit_ts);
        sig.last_turn_bleed_pattern = Some(hit.pattern.clone());
        let cutoff = now_ms.saturating_sub(TURN_BLEED_RETENTION_MS);
        sig.turn_bleed_window_ms.retain(|&ts| ts >= cutoff);
        sig.turn_bleed_window_ms.push(now_ms);
        if sig.turn_bleed_window_ms.len() > TOOL_DENIAL_RING_MAX {
            let drain = sig.turn_bleed_window_ms.len() - TOOL_DENIAL_RING_MAX;
            sig.turn_bleed_window_ms.drain(0..drain);
        }
    });
    if moss_core::debug::should_record(moss_core::debug::DebugLevel::Warn, "org") {
        moss_core::debug::DebugEvent::builder(
            moss_core::debug::DebugLevel::Warn,
            "org",
            "stop_hook_turn_bleed_detected",
        )
        .slot_id(slot.slot_id.clone())
        .decision("flag")
        .reason(hit.pattern)
        .emit();
    }
}

pub(crate) fn record_tool_denial(
    state_dir: &Path,
    slot_id: &str,
    tool_name: Option<&str>,
    now_ms: i64,
) {
    let clean_tool = tool_name.map(str::trim).filter(|s| !s.is_empty()).map(|s| {
        s.chars()
            .filter(|c| !c.is_control())
            .take(64)
            .collect::<String>()
    });
    mutate_hook_signal(state_dir, slot_id, |sig| {
        let cutoff = now_ms.saturating_sub(TOOL_DENIAL_RETENTION_MS);
        sig.tool_denials_ms.retain(|&ts| ts >= cutoff);
        sig.tool_denials_ms.push(now_ms);
        if sig.tool_denials_ms.len() > TOOL_DENIAL_RING_MAX {
            let excess = sig.tool_denials_ms.len() - TOOL_DENIAL_RING_MAX;
            sig.tool_denials_ms.drain(..excess);
        }
        if clean_tool.is_some() {
            sig.last_denied_tool = clean_tool;
        }
    });
}

/// Non-blocking bounded tail read of a slot's transcript to update `Slot.context_usage`
/// in `registry.db`. Preserves `tier_notified` while `pct >= 40` and resets it to `0`
/// when `pct < 40` (after compact or handoff).
pub(crate) fn refresh_slot_context_usage(
    registry: &Registry,
    slot: &Slot,
    transcript_override: Option<&str>,
    now_ms: i64,
) {
    let Some(tp) = transcript_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            slot.transcript_path
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
        })
    else {
        return;
    };
    let Some(mut fresh) = moss_core::transcript::latest_context_usage(Path::new(tp), now_ms) else {
        return;
    };
    let prev_tier = slot
        .context_usage
        .as_ref()
        .map_or(0, |prev| prev.tier_notified);
    fresh.tier_notified = if fresh.pct < 40 { 0 } else { prev_tier };
    let unchanged = slot.context_usage.as_ref().is_some_and(|prev| {
        prev.used_tokens == fresh.used_tokens
            && prev.window_tokens == fresh.window_tokens
            && prev.pct == fresh.pct
            && prev.tier_notified == fresh.tier_notified
    });
    if !unchanged {
        let _ = registry.set_context_usage(&slot.slot_id, &fresh);
    }
}

fn is_post_tool_use_failure_event(event: &str) -> bool {
    event.eq_ignore_ascii_case("post-tool-use-failure")
        || event.eq_ignore_ascii_case("PostToolUseFailure")
}

fn payload_indicates_tool_denial(payload: &str) -> bool {
    let lower = payload.to_ascii_lowercase();
    lower.contains("\"permissiondecision\":\"deny\"")
        || lower.contains("\"permissiondecision\": \"deny\"")
        || lower.contains("\"is_error\":true")
        || lower.contains("\"is_error\": true")
        || lower.contains("blocked by moss-guard")
        || lower.contains("permission denied")
}

fn handle_tool_failure_payload(payload: &str, now_ms: i64) -> Result<()> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(payload) else {
        return Ok(());
    };
    let Some(session_id) = v
        .get("session_id")
        .or_else(|| v.get("conversation_id"))
        .and_then(|s| s.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return Ok(());
    };
    let tool_name = v
        .get("tool_name")
        .or_else(|| v.get("toolName"))
        .and_then(|s| s.as_str());
    let transcript_override = v
        .get("transcript_path")
        .or_else(|| v.get("transcriptPath"))
        .and_then(|s| s.as_str());

    let state_dir = store_dir::state_dir();
    let registry = Registry::open(&store_dir::registry_path())?;
    if registry.newer_schema().is_some() {
        return Ok(());
    }
    let slots = registry.slots().unwrap_or_default();
    if let Some(slot) = slots
        .iter()
        .find(|s| s.session_id == session_id || s.session_ids.iter().any(|id| id == session_id))
    {
        record_tool_denial(&state_dir, &slot.slot_id, tool_name, now_ms);
        refresh_slot_context_usage(&registry, slot, transcript_override, now_ms);
    }
    Ok(())
}

#[allow(dead_code)]
pub fn run(event: &str) {
    run_for(AgentKind::Claude, event);
}

pub fn run_for(agent: AgentKind, event: &str) {
    // Hooks run for Moss too and record it: they write the registry.
    moss_core::registry::as_hook();
    // The default panic hook prints to stderr, which the agent may show.
    // The panic itself is logged below.
    std::panic::set_hook(Box::new(|_| {}));
    // Do not build with `panic = "abort"`: the hook relies on catch_unwind
    // to exit 0 whatever happens.
    let outcome = std::panic::catch_unwind(|| match agent {
        AgentKind::Claude => handle(event),
        AgentKind::Agy => handle_agy(event),
    });
    match outcome {
        Ok(Ok(())) => {}
        Ok(Err(e)) => log(event, &format!("error: {e:#}")),
        Err(_) => log(event, "error: panic"),
    }
}

fn handle_agy(event: &str) -> Result<()> {
    #[cfg(debug_assertions)]
    if env("CC_MOSS_HOOK_PANIC").is_some() {
        panic!("CC_MOSS_HOOK_PANIC is set");
    }
    if is_post_tool_use_failure_event(event) {
        let mut payload = String::new();
        std::io::stdin().read_to_string(&mut payload)?;
        let res = handle_tool_failure_payload(&payload, now_ms());
        let _ = std::io::stdout().write_all(b"{}\n");
        let _ = std::io::stdout().flush();
        return res;
    }
    let kind = HookKind::from_cli_name(event).ok_or_else(|| anyhow!("unknown hook event"))?;
    let res = handle_agy_inner(kind);
    // Security & protocol invariant (P1/P5 probe): PreToolUse MUST output 0 bytes
    // (`""`) on passthrough; all other AGY observation hooks output `"{}\n"` unless
    // returning an explicit `injectSteps` payload on SessionStart / PreInvocation(0).
    if kind == HookKind::PreToolUse {
        return res.map(|_| ());
    }
    match &res {
        Ok(Some(custom_json)) => {
            let mut line = custom_json.clone();
            line.push('\n');
            let _ = std::io::stdout().write_all(line.as_bytes());
            let _ = std::io::stdout().flush();
        }
        _ => {
            let out = AgyAgent::hook_stdout(kind);
            if !out.is_empty() {
                let _ = std::io::stdout().write_all(out.as_bytes());
                let _ = std::io::stdout().flush();
            }
        }
    }
    res.map(|_| ())
}

fn handle_agy_inner(kind: HookKind) -> Result<Option<String>> {
    let mut payload = String::new();
    std::io::stdin().read_to_string(&mut payload)?;

    let fast = kind == HookKind::PostToolUse;
    let pid = if fast { None } else { resolve_agy_pid() };
    if let Some(pid) = pid {
        if let Some(cmdline) = proc::command_args(pid) {
            if is_headless_agy_cmdline(&cmdline) {
                if !matches!(kind, HookKind::PreToolUse | HookKind::PostInvocation) {
                    log(kind.cli_name(), "skipped: non-interactive agy session");
                }
                return Ok(None);
            }
        }
    }

    let Some(parsed) = AgyAgent.parse_hook(kind, &payload)? else {
        return Ok(None);
    };

    let needs_session_meta = matches!(kind, HookKind::SessionStart | HookKind::PreInvocation);
    let tmux_loc = if needs_session_meta {
        locate_tmux_from_env()
    } else {
        None
    };
    let rex_handle = if needs_session_meta && tmux_loc.is_none() {
        locate_rex_from_env()
    } else {
        None
    };
    let ctx = Context {
        pid,
        pid_start: if fast {
            None
        } else {
            pid.and_then(proc::start_time)
        },
        tmux: tmux_loc,
        launch_args: if needs_session_meta {
            let extra = restore_extra_keep_flags();
            pid.map(|p| launch_args::agy_capture_with_extra_flags(p, &extra))
        } else {
            None
        },
        provider: None,
        now_ms: now_ms(),
    };

    let mut registry = Registry::open(&store_dir::registry_path())?;
    if let Some(found) = registry.newer_schema() {
        log_once(
            "newer-schema",
            kind.cli_name(),
            &format!(
                "skipped: the registry was written by a newer cc-moss (schema {found}); upgrade cc-moss"
            ),
        );
        return Ok(None);
    }

    let agy_summary = agy::data_dir()
        .map(|d| d.join("conversation_summaries.db"))
        .and_then(|db| agy::read_summary_by_id(&db, parsed.session_id()));
    if is_agy_subagent(&registry, parsed.session_id(), &ctx, agy_summary.as_ref()) {
        log(kind.cli_name(), "skipped: agy subagent");
        return Ok(None);
    }

    if kind == HookKind::PreInvocation {
        let mut injected = None;
        if let Event::Prompt {
            session_id, prompt, ..
        } = &parsed
        {
            let meta = AgyAgent::extract_resume_meta(&payload);
            let (cwd, transcript) = match &meta {
                Some((_, cwd, transcript)) => (Some(cwd.as_str()), transcript.as_deref()),
                None => (None, None),
            };
            registry.apply_agy_prompt_or_resume(
                session_id,
                cwd,
                transcript,
                prompt.as_deref(),
                &ctx,
                &proc::is_alive,
            )?;
            if let Some(slot) = registry.slot_for_event(session_id, &ctx)? {
                record_busy_started(&store_dir::state_dir(), &slot.slot_id, ctx.now_ms);
                if let Some(mut handle) = rex_handle.clone() {
                    if handle.session_name.is_none() {
                        handle.session_name = slot.name.clone().or_else(|| env(SESSION_NAME_ENV));
                    }
                    let _ = registry.set_host_handle(&slot.slot_id, Some(&handle));
                }
                if !slot.is_moss() && is_moss_agy_session(&slot.cwd) {
                    registry.set_role(&slot.slot_id, moss::ROLE)?;
                }
                if slot.restore_started_at_ms.is_some() {
                    let _ = registry.clear_restore_started(&slot.slot_id);
                }
                sync_agy_slot_name(&registry, &slot, agy_summary.as_ref(), kind);
            }
            if let Err(e) = sync_tmux_name(&registry, session_id, &ctx) {
                log(kind.cli_name(), &format!("tmux rename failed: {e:#}"));
            }
            if let Some(fresh_slot) = registry.slot_for_event(session_id, &ctx)? {
                let cfg = Config::load().unwrap_or_default();
                if let Some(charter) = maybe_inject_team_charter(&registry, &fresh_slot, &cfg) {
                    injected = Some(format_agy_inject_output(&charter));
                }
            }
        }
        return Ok(injected);
    }

    let hint = if kind == HookKind::SessionStart {
        slot_hint_from_env()
    } else {
        None
    };
    registry.apply_for_with_hint(
        AgentKind::Agy,
        &parsed,
        &ctx,
        &proc::is_alive,
        hint.as_ref(),
    )?;
    let mut injected = None;
    if kind == HookKind::PostToolUse && payload_indicates_tool_denial(&payload) {
        let _ = handle_tool_failure_payload(&payload, ctx.now_ms);
    }
    if matches!(
        kind,
        HookKind::SessionStart | HookKind::Stop | HookKind::SessionEnd | HookKind::Notification
    ) {
        let session_id = parsed.session_id();
        if let Some(slot) = registry.slot_for_event(session_id, &ctx)? {
            if kind == HookKind::Stop {
                let state = store_dir::state_dir();
                record_stop_signal(&state, &slot.slot_id, ctx.now_ms);
                refresh_slot_context_usage(&registry, &slot, None, ctx.now_ms);
                inspect_stop_turn_bleed(&state, &slot, ctx.now_ms);
            } else if matches!(kind, HookKind::SessionEnd | HookKind::Notification) {
                refresh_slot_context_usage(&registry, &slot, None, ctx.now_ms);
            }
            if matches!(kind, HookKind::SessionStart | HookKind::Stop) {
                if let Some(mut handle) = rex_handle {
                    if handle.session_name.is_none() {
                        handle.session_name = slot.name.clone().or_else(|| env(SESSION_NAME_ENV));
                    }
                    let _ = registry.set_host_handle(&slot.slot_id, Some(&handle));
                }
                if kind == HookKind::SessionStart
                    && !slot.is_moss()
                    && is_moss_agy_session(&slot.cwd)
                {
                    registry.set_role(&slot.slot_id, moss::ROLE)?;
                }
                sync_agy_slot_name(&registry, &slot, agy_summary.as_ref(), kind);
            }
        }
        if matches!(kind, HookKind::SessionStart | HookKind::Stop) {
            if let Err(e) = sync_tmux_name(&registry, session_id, &ctx) {
                log(kind.cli_name(), &format!("tmux rename failed: {e:#}"));
            }
        }
        if kind == HookKind::SessionStart {
            if let Some(fresh_slot) = registry.slot_for_event(session_id, &ctx)? {
                let cfg = Config::load().unwrap_or_default();
                if let Some(charter) = maybe_inject_team_charter(&registry, &fresh_slot, &cfg) {
                    injected = Some(format_agy_inject_output(&charter));
                }
            }
        }
    }
    Ok(injected)
}

/// Detect AGY in-process subagents (e.g. `invoke_subagent`) which share the
/// parent `antigravity` PID and `TMUX_PANE` but do NOT hold a `presence/<id>.lock`
/// file (and/or carry `parent_conversation_id` / `nesting_depth > 0`).
fn is_agy_subagent(
    registry: &Registry,
    session_id: &str,
    ctx: &Context,
    summary: Option<&agy::AgyConversationSummary>,
) -> bool {
    if summary.is_some_and(|s| s.is_subagent) {
        return true;
    }
    let Some(data_dir) = agy::data_dir() else {
        return false;
    };
    let presence_dir = data_dir.join("presence");
    if !presence_dir.is_dir() {
        return false;
    }
    // Top-level interactive conversations hold their own flock on presence/<id>.lock.
    let own_lock = agy::presence_lock_path(&data_dir, session_id);
    if agy::is_presence_locked(&own_lock) == Some(true) {
        return false;
    }
    // If another running AGY slot on the same PID or tmux pane still holds its
    // own presence lock (note: `/clear` releases the old lock before starting
    // the new conversation), this unlocked conversation ID is a subagent.
    let Ok(slots) = registry.slots() else {
        return false;
    };
    slots.iter().any(|s| {
        s.agent == "agy"
            && s.status == moss_core::slot::Status::Running
            && s.session_id != session_id
            && (ctx.pid.is_some_and(|p| s.pid == Some(p))
                || ctx.tmux.as_ref().is_some_and(|t| {
                    s.tmux
                        .as_ref()
                        .is_some_and(|st| st.socket == t.socket && st.pane_id == t.pane_id)
                }))
            && agy::is_presence_locked(&agy::presence_lock_path(&data_dir, &s.session_id))
                == Some(true)
    })
}

/// Keep a non-Moss AGY slot's name in sync with AGY's authoritative `/rename`
/// (`history.jsonl` + `annotations/<id>.pbtxt`), falling back to an auto-generated
/// summary title or `CC_MOSS_SESSION_NAME` ONLY when the slot is still unnamed.
/// Never overwrites a user-named slot with a stale/auto-generated summary title.
fn sync_agy_slot_name(
    registry: &Registry,
    slot: &moss_core::slot::Slot,
    summary: Option<&agy::AgyConversationSummary>,
    kind: HookKind,
) {
    if slot.is_moss() {
        return;
    }
    let has_name = slot.name.is_some();
    let candidate: Option<String> = summary
        .and_then(|s| s.effective_title(has_name).map(str::to_string))
        .or_else(|| {
            // Even before `conversation_summaries.db` has a row, an explicit
            // `/rename` in `history.jsonl` or `annotations/<id>.pbtxt` applies.
            let dir = agy::data_dir()?;
            if let Some(renamed) = agy::read_explicit_rename_for(&dir, &slot.session_id) {
                return Some(renamed);
            }
            if !has_name {
                return agy::read_annotation_title(&dir, &slot.session_id);
            }
            None
        });
    if let Some(raw_title) = candidate.as_deref() {
        let cleaned = naming::clean_name(raw_title);
        if !cleaned.is_empty() {
            let already_matches = slot
                .name
                .as_deref()
                .is_some_and(|cur| crate::reconcile::matches_name_or_collision(cur, &cleaned));
            if !already_matches {
                if let Err(e) = registry.take_name(&slot.slot_id, &cleaned) {
                    log(kind.cli_name(), &format!("take_name failed: {e:#}"));
                }
            }
        }
        return;
    }
    if slot.name.is_none() {
        if let Some(session_name) = env(SESSION_NAME_ENV) {
            if let Err(e) = registry.take_name(&slot.slot_id, &session_name) {
                log(kind.cli_name(), &format!("take_name failed: {e:#}"));
            }
        }
    }
}

/// Whether an AGY hook event belongs to the daemon's Moss session:
/// `CC_MOSS_ROLE=moss`, `CC_MOSS_MOSS_BACKEND=agy`, and the session's working
/// directory matches Moss's home directory (canonicalized).
fn is_moss_agy_session(cwd: &str) -> bool {
    if env(moss::ROLE_ENV).as_deref() != Some(moss::ROLE) {
        return false;
    }
    if env(moss::BACKEND_ENV).as_deref() != Some(AgentKind::Agy.as_str()) {
        return false;
    }
    let home = moss::home_dir(&store_dir::state_dir());
    let home_canon = std::fs::canonicalize(&home).unwrap_or(home);
    let cwd_path = std::path::Path::new(cwd);
    let cwd_canon = std::fs::canonicalize(cwd_path).unwrap_or_else(|_| cwd_path.to_path_buf());
    cwd_canon == home_canon
}

/// Locate the nearest owning `antigravity` / `agy` process PID (P2 probe):
/// `CC_MOSS_AGY_PID` (deterministic override), else walk up to 5 ancestors
/// from nearest to farthest, matching `ucomm == "antigravity" | "agy"` or
/// command argv[0]/argv[1] basename so a nearer `agy -p` always wins over any
/// outer `antigravity` ancestor.
fn resolve_agy_pid() -> Option<u32> {
    if let Some(pid) = env("CC_MOSS_AGY_PID").and_then(|p| p.parse::<u32>().ok()) {
        return Some(pid);
    }
    let ppid = std::os::unix::process::parent_id();
    for a in proc::ancestors(ppid, 5) {
        if matches!(a.ucomm.as_str(), "antigravity" | "agy") {
            return Some(a.pid);
        }
        if let Some(cmdline) = proc::command_args(a.pid) {
            let mut words = cmdline.split_whitespace();
            if let Some(first) = words.next() {
                if is_agy_word(first)
                    || words
                        .next()
                        .is_some_and(|w| !w.starts_with('-') && is_agy_word(w))
                {
                    return Some(a.pid);
                }
            }
        }
    }
    None
}

fn is_agy_word(word: &str) -> bool {
    std::path::Path::new(word)
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|base| matches!(base, "antigravity" | "agy"))
}

fn is_headless_agy_cmdline(cmdline: &str) -> bool {
    let words: Vec<String> = cmdline.split_whitespace().map(String::from).collect();
    if words.len() >= 2 && !is_agy_word(&words[0]) && is_agy_word(&words[1]) {
        agy::is_headless_argv(&words[1..])
    } else {
        agy::is_headless_argv(&words)
    }
}

fn handle(event: &str) -> Result<()> {
    // Lets the tests prove that a panic stays silent; debug builds only.
    #[cfg(debug_assertions)]
    if env("CC_MOSS_HOOK_PANIC").is_some() {
        panic!("CC_MOSS_HOOK_PANIC is set");
    }
    if is_post_tool_use_failure_event(event) {
        let mut payload = String::new();
        std::io::stdin().read_to_string(&mut payload)?;
        if caller() == Caller::Headless {
            return Ok(());
        }
        return handle_tool_failure_payload(&payload, now_ms());
    }
    let kind = HookKind::from_cli_name(event).ok_or_else(|| anyhow!("unknown hook event"))?;
    let mut payload = String::new();
    std::io::stdin().read_to_string(&mut payload)?;
    let caller = caller();
    if caller == Caller::Headless {
        // `claude -p` and SDK sessions fire the same hooks (F10) but are not
        // something a person would want restored. PostToolUse runs after
        // every tool call: logging those would flood the log.
        if !matches!(
            kind,
            HookKind::PostToolUse
                | HookKind::Notification
                | HookKind::PreToolUse
                | HookKind::PermissionRequest
        ) {
            log(kind.cli_name(), "skipped: non-interactive session");
        }
        return Ok(());
    }
    if matches!(kind, HookKind::PreToolUse | HookKind::PermissionRequest) {
        return super::ask_hook::handle(kind, &payload);
    }
    if let Err(e) = super::ask_hook::withdraw(kind, &payload) {
        log(
            kind.cli_name(),
            &format!("withdrawing questions failed: {e:#}"),
        );
    }
    let Some(event) = ClaudeAgent.parse_hook(kind, &payload)? else {
        // A notification cc-moss does not act on (idle reminder, completion).
        return Ok(());
    };

    let pid = env("CLAUDE_PID").and_then(|p| p.parse::<u32>().ok());
    if pid.is_none() && kind != HookKind::PostToolUse {
        log(
            kind.cli_name(),
            "warning: CLAUDE_PID missing; liveness checks are disabled for this session",
        );
    }
    let is_start = kind == HookKind::SessionStart;
    // A background session runs in Claude Code's supervisor, outside tmux
    // (whatever TMUX it inherited), and with the supervisor's arguments,
    // not the ones to bring it back with.
    let background = caller == Caller::Background;
    // PostToolUse runs after every tool call and only clears a mark by
    // session id: it skips the process lookup (a `ps` on macOS).
    let fast = kind == HookKind::PostToolUse;
    let tmux_loc = if is_start && !background {
        locate_tmux_from_env()
    } else {
        None
    };
    let rex_handle = if is_start && !background && tmux_loc.is_none() {
        locate_rex_from_env()
    } else {
        None
    };
    let ctx = Context {
        pid,
        // Every other event carries the start time so a lost SessionStart can be repaired.
        pid_start: if fast {
            None
        } else {
            pid.and_then(proc::start_time)
        },
        tmux: tmux_loc,
        launch_args: if is_start && !background {
            let extra = restore_extra_keep_flags();
            pid.map(|p| launch_args::capture_with_extra_flags(p, &extra))
        } else {
            None
        },
        provider: match &event {
            Event::Start { source, .. }
                if !background && matches!(source, StartSource::Startup | StartSource::Resume) =>
            {
                Some(started_provider(pid))
            }
            _ => None,
        },
        now_ms: now_ms(),
    };
    let mut registry = Registry::open(&store_dir::registry_path())?;
    if let Some(found) = registry.newer_schema() {
        // After a downgrade: leave the newer registry alone, and say so once
        // rather than on every prompt.
        log_once(
            "newer-schema",
            kind.cli_name(),
            &format!(
                "skipped: the registry was written by a newer cc-moss (schema {found}); upgrade cc-moss"
            ),
        );
        return Ok(());
    }
    let origin = if !background && matches!(event, Event::Start { .. } | Event::End { .. }) {
        ctx.pid
            .zip(ctx.pid_start.as_deref())
            .and_then(|(pid, start)| super::process_identity::hook_origin(pid, start))
    } else {
        None
    };
    // A terminal that handed its conversation to a background job is alive
    // but no longer holds it: the job takes the slot over.
    let hint = if is_start && !background {
        slot_hint_from_env()
    } else {
        None
    };
    let runs = &moss_core::agent::claude::runs_a_session;
    if let Some(origin) = origin {
        registry.apply_verified_with_hint(&event, &ctx, runs, &origin, hint.as_ref())?;
    } else {
        registry.apply_with_hint(&event, &ctx, runs, hint.as_ref())?;
    }
    if background {
        // Taken over from a terminal without a SessionStart: its old tmux
        // place belongs to someone else now.
        if let Some(slot) = registry.slot_for_event(event.session_id(), &ctx)? {
            if slot.tmux.is_some() && slot.pid == ctx.pid {
                registry.clear_tmux(&slot.slot_id)?;
            } else if slot.backend == BackendKind::Rex && slot.pid == ctx.pid {
                let _ = registry.set_host_handle(&slot.slot_id, None);
            }
        }
        // Born in the background (a fork): its name gives way to yours.
        if let Some(created) = registry.created_by_last_start().map(String::from) {
            registry.mark_background(&created)?;
        }
    }
    if let Some(mut handle) = rex_handle.clone() {
        if let Some(slot) = registry.slot_for_event(event.session_id(), &ctx)? {
            if handle.session_name.is_none() {
                handle.session_name = slot.name.clone().or_else(|| env(SESSION_NAME_ENV));
            }
            let _ = registry.set_host_handle(&slot.slot_id, Some(&handle));
        }
    }
    // Moss (started by the daemon) is recorded as such: only the session
    // the daemon started, by its id. Anything else that inherited the role
    // (a window opened in Moss's tmux, a tmux server Moss's shell started,
    // `claude --resume` of Moss's id elsewhere) stays an ordinary session.
    if let Event::Start { session_id, .. } = &event {
        if is_moss_start(
            env(moss::ROLE_ENV).as_deref(),
            env(moss::SESSION_ENV).as_deref(),
            session_id,
        ) {
            if let Some(slot) = registry.slot_for_event(session_id, &ctx)? {
                registry.set_role(&slot.slot_id, moss::ROLE)?;
            }
        }
    }

    // Side effects after the registry is committed; failures are only logged.
    match &event {
        Event::Start {
            source,
            session_id,
            title,
            transcript_path,
            ..
        } => {
            if title.is_none() {
                fill_name_from_transcript(&registry, session_id, &ctx, transcript_path.as_deref());
            }
            if let Err(e) = sync_tmux_name(&registry, session_id, &ctx) {
                log(kind.cli_name(), &format!("tmux rename failed: {e:#}"));
            }
            let fresh = matches!(source, StartSource::Startup | StartSource::Resume);
            let outside_msg = (fresh && !background && ctx.tmux.is_none() && rex_handle.is_none())
                .then(outside_tmux_message);
            let charter = if !background {
                let cfg = Config::load().unwrap_or_default();
                registry
                    .slot_for_event(session_id, &ctx)
                    .ok()
                    .flatten()
                    .and_then(|slot| maybe_inject_team_charter(&registry, &slot, &cfg))
            } else {
                None
            };
            if let Some(line) = format_claude_hook_output(
                "SessionStart",
                outside_msg.as_deref(),
                charter.as_deref(),
            ) {
                println!("{line}");
            }
        }
        Event::Prompt {
            session_id, title, ..
        } => {
            if let Ok(Some(slot)) = registry.slot_for_event(session_id, &ctx) {
                record_busy_started(&store_dir::state_dir(), &slot.slot_id, ctx.now_ms);
            }
            if let Err(e) = sync_tmux_name(&registry, session_id, &ctx) {
                log(kind.cli_name(), &format!("tmux rename failed: {e:#}"));
            }
            let name_msg = if let Some(name) = title.as_deref().filter(|t| !t.is_empty()) {
                name_taken_warning(&registry, session_id, &ctx, name)?
            } else {
                None
            };
            let charter = if !background {
                let cfg = Config::load().unwrap_or_default();
                registry
                    .slot_for_event(session_id, &ctx)
                    .ok()
                    .flatten()
                    .and_then(|slot| maybe_inject_team_charter(&registry, &slot, &cfg))
            } else {
                None
            };
            if let Some(line) = format_claude_hook_output(
                "UserPromptSubmit",
                name_msg.as_deref(),
                charter.as_deref(),
            ) {
                println!("{line}");
            }
        }
        Event::Stop { session_id } => {
            let state = store_dir::state_dir();
            if let Ok(Some(slot)) = registry.slot_for_event(session_id, &ctx) {
                record_stop_signal(&state, &slot.slot_id, ctx.now_ms);
                refresh_slot_context_usage(&registry, &slot, None, ctx.now_ms);
                inspect_stop_turn_bleed(&state, &slot, ctx.now_ms);
            }
        }
        Event::Attention { session_id, .. } => {
            if let Ok(Some(slot)) = registry.slot_for_event(session_id, &ctx) {
                refresh_slot_context_usage(&registry, &slot, None, ctx.now_ms);
            }
        }
        Event::ToolDone { .. } => {
            if payload_indicates_tool_denial(&payload) {
                let _ = handle_tool_failure_payload(&payload, ctx.now_ms);
            }
        }
        Event::End { session_id, .. } => {
            let state = store_dir::state_dir();
            if let Ok(Some(slot)) = registry.slot_for_event(session_id, &ctx) {
                refresh_slot_context_usage(&registry, &slot, None, ctx.now_ms);
                let _ =
                    moss_core::moss::grants::GrantStore::revoke_all_for_slot(&state, &slot.slot_id);
            } else if let Ok(slots) = registry.slots() {
                for slot in slots
                    .iter()
                    .filter(|s| s.session_id == *session_id || s.session_ids.contains(session_id))
                {
                    refresh_slot_context_usage(&registry, slot, None, ctx.now_ms);
                    let _ = moss_core::moss::grants::GrantStore::revoke_all_for_slot(
                        &state,
                        &slot.slot_id,
                    );
                }
            }
        }
    }
    Ok(())
}

/// The API provider this process starts with, from the settings Claude Code
/// itself reads (`CLAUDE_CONFIG_DIR`, else `~/.claude`): key names, host and
/// models only (T2.6).
fn started_provider(pid: Option<u32>) -> moss_core::event::StartedProvider {
    // 先采集来源；坏 settings 和缺失 HOME 都不能抹去启动证据。
    let launch_source =
        moss_core::provider::LaunchSource::capture(std::env::var_os("CLAUDE_CONFIG_DIR"));
    let argv = pid.and_then(super::process_identity::entry_arguments);
    let unreplayable_args = moss_core::provider::unreplayable_args(argv.as_deref());
    let home = env("HOME").map(std::path::PathBuf::from);
    let config_dir = std::env::var_os("CLAUDE_CONFIG_DIR").map(std::path::PathBuf::from);
    let path = moss_core::provider::settings_path(None, config_dir.as_deref(), home.as_deref());
    let read = path
        .as_deref()
        .and_then(moss_core::provider::Snapshot::read);
    let valid = read.is_some();
    let mut now = read.unwrap_or_default();
    now.settings_valid = Some(valid);
    now.source = path.map(|p| p.to_string_lossy().into_owned());
    now.launch_source = launch_source;
    now.unreplayable_args = unreplayable_args;
    moss_core::event::StartedProvider {
        started: now.to_json(),
        seen_keys: moss_core::provider::keys_json(&now.keys),
    }
}

/// A SessionStart from the Moss the daemon started: the role it was given,
/// and the session id it was started with is this one.
fn is_moss_start(role: Option<&str>, moss_session: Option<&str>, session_id: &str) -> bool {
    role == Some(moss::ROLE) && moss_session.is_some_and(|id| !id.is_empty() && id == session_id)
}

/// After `--resume` Claude Code omits the name from the payload; the
/// transcript still records the last `/rename`.
fn fill_name_from_transcript(
    registry: &Registry,
    session_id: &str,
    ctx: &Context,
    transcript: Option<&str>,
) {
    let Some(path) = transcript else { return };
    let Ok(Some(slot)) = registry.slot_for_event(session_id, ctx) else {
        return;
    };
    if slot.name.is_some() {
        return;
    }
    if let Some(name) = moss_core::transcript::last_custom_title(std::path::Path::new(path)) {
        if let Err(e) = registry.take_name(&slot.slot_id, &name) {
            log("session-start", &format!("error: {e:#}"));
        }
    }
}

/// Keep the tmux session name equal to `<prefix>_<Claude session name>`
/// (R7: the Claude name is the single source of truth). Only the primary
/// slot of a tmux session renames it, and only by session id.
fn sync_tmux_name(registry: &Registry, session_id: &str, ctx: &Context) -> Result<()> {
    let Some(slot) = registry.slot_for_event(session_id, ctx)? else {
        return Ok(());
    };
    sync_tmux_name_of(registry, &slot)
}

/// [`sync_tmux_name`] for a slot in hand (also after `reconcile` picks up a
/// `/rename` from the transcript).
pub(crate) fn sync_tmux_name_of(registry: &Registry, slot: &moss_core::slot::Slot) -> Result<()> {
    // Moss keeps the tmux name it was started with.
    if slot.is_moss()
        || crate::reconcile::slot_effective_status(slot) != moss_core::slot::Status::Running
    {
        return Ok(());
    }
    let (Some(loc), Some(name)) = (slot.tmux.as_ref(), slot.name.as_deref()) else {
        return Ok(());
    };
    let Some(tmux_id) = loc.session_id.as_deref() else {
        return Ok(());
    };
    // Only live slots compete to own the tmux session: dead slots left over
    // from before a tmux server restart must not block a live session that
    // reused the same `$N` session id.
    let live_primary = registry
        .slots()?
        .into_iter()
        .filter(|s| {
            !s.is_moss()
                && crate::reconcile::slot_effective_status(s) == moss_core::slot::Status::Running
                && s.tmux.as_ref().is_some_and(|t| {
                    t.socket == loc.socket && t.session_id.as_deref() == Some(tmux_id)
                })
        })
        .min_by(|a, b| (a.created_at_ms, &a.slot_id).cmp(&(b.created_at_ms, &b.slot_id)))
        .is_some_and(|first| first.slot_id == slot.slot_id);
    if !live_primary {
        return Ok(());
    }
    let config = Config::load().unwrap_or_else(|e| {
        log("config", &format!("error: {e:#}; using defaults"));
        Config::default()
    });
    let prefix = if config.naming.host_prefix {
        naming::cached_host_prefix(&store_dir::state_dir())
    } else {
        None
    };
    let backend = TmuxBackend::with_socket(Socket::Path(loc.socket.clone()));
    if !backend.capabilities().sync_name {
        return Ok(());
    }
    let tmux = backend.tmux();
    // One tmux call gives both our current name and every name in use.
    let sessions = tmux.sessions();
    let Some(current) = sessions
        .iter()
        .find(|(id, _)| id == tmux_id)
        .map(|(_, name)| name.clone())
    else {
        return Ok(());
    };
    let taken: Vec<String> = sessions.into_iter().map(|(_, name)| name).collect();
    let desired = naming::session_name(prefix.as_deref(), name);
    let target = naming::unique(&desired, &taken, Some(&current));
    // Its own name for terminal tabs, as written (spaces, Chinese and all).
    // Before the tmux name: whoever sees the new tmux name sees this one too,
    // and the tab shows the new name first.
    tmux.set_display_name(tmux_id, name)?;
    let _ = tmux.mark_managed(tmux_id);
    if target != current {
        tmux.rename_session(tmux_id, &target)?;
    }
    registry.set_tmux_session_name(&slot.slot_id, &target)
}

/// Names are unique (T1.5), but `/rename` cannot be stopped: return a warning text instead.
fn name_taken_warning(
    registry: &Registry,
    session_id: &str,
    ctx: &Context,
    name: &str,
) -> Result<Option<String>> {
    let Some(slot) = registry.slot_for_event(session_id, ctx)? else {
        return Ok(None);
    };
    // A fork that reports its parent's name keeps its numbered one: only a
    // name the slot really took can clash.
    let name = &moss_core::naming::clean_name(name);
    if slot.name.as_deref() == Some(name.as_str())
        && registry.name_taken_by_other(&slot.slot_id, name)?
    {
        return Ok(Some(tr!(
            format!("cc-moss: another session is already named `{name}`. Names are one of a kind: /rename this one."),
            format!("cc-moss：已经有另一个会话叫 `{name}` 了。名字不能重复，给这个会话 /rename 一下吧。")
        )));
    }
    Ok(None)
}

fn outside_tmux_message() -> String {
    tr!(
        "cc-moss: this session is not in tmux, so closing the terminal ends it. It is still recorded, \
         and `cc-moss restore` can bring it back. Start sessions with `cc-moss new` to keep them alive.",
        "cc-moss：这个会话不在 tmux 里，关掉终端它就结束了。不过它已经登记在案，`cc-moss restore` 能把它找回来。\
         用 `cc-moss new` 开会话，就不怕终端被关。"
    )
    .to_string()
}

/// Format Claude Code `SessionStart` / `UserPromptSubmit` stdout JSON, combining
/// `systemMessage` and `hookSpecificOutput.additionalContext` into a single JSON object.
fn format_claude_hook_output(
    event_name: &str,
    system_message: Option<&str>,
    additional_context: Option<&str>,
) -> Option<String> {
    if system_message.is_none() && additional_context.is_none() {
        return None;
    }
    let mut obj = serde_json::Map::new();
    if let Some(msg) = system_message {
        obj.insert(
            "systemMessage".to_string(),
            serde_json::Value::String(msg.to_string()),
        );
    }
    if let Some(ctx) = additional_context {
        obj.insert(
            "hookSpecificOutput".to_string(),
            serde_json::json!({
                "hookEventName": event_name,
                "additionalContext": ctx,
            }),
        );
    }
    Some(serde_json::Value::Object(obj).to_string())
}

/// Format Antigravity (`agy`) `SessionStart` / `PreInvocation(invocationNum == 0)` stdout JSON
/// using the official `injectSteps[].systemMessage.systemMessage` schema.
fn format_agy_inject_output(charter: &str) -> String {
    serde_json::json!({
        "injectSteps": [{
            "systemMessage": {
                "systemMessage": charter
            }
        }]
    })
    .to_string()
}

/// Auto-enroll (when a valid one-time `CC_MOSS_TEAM_LAUNCH_ID` intent exists in
/// `registry.db` or `config.team.auto_enroll` is enabled) and render the compact
/// `moss-team` org charter ONCE whenever `enrolled && org_rev > injected_rev`,
/// advancing `injected_rev` atomically.
///
/// Untrusted raw `CC_MOSS_TEAM_*` environment variables are NEVER trusted for org
/// placement or peer links.
fn maybe_inject_team_charter(registry: &Registry, slot: &Slot, config: &Config) -> Option<String> {
    maybe_inject_team_charter_with_token(
        registry,
        slot,
        config,
        &store_dir::state_dir(),
        env(ENV_TEAM_LAUNCH_TOKEN).as_deref(),
    )
}

fn maybe_inject_team_charter_with_token(
    registry: &Registry,
    slot: &Slot,
    config: &Config,
    state_dir: &std::path::Path,
    launch_token: Option<&str>,
) -> Option<String> {
    if slot.is_moss() || !config.is_moss_kube_enabled() {
        return None;
    }

    let existing = registry.team_member(&slot.slot_id).ok().flatten();
    if existing.is_none() {
        let now = now_ms();
        let consumed = launch_token
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .and_then(|tok| {
                registry
                    .team_consume_launch_intent(tok, &slot.slot_id, now)
                    .ok()
                    .flatten()
            });
        if let Some(intent) = consumed {
            let candidate_parent = intent.parent_slot_id.trim();
            let raw_parent = if candidate_parent.is_empty()
                || candidate_parent == slot.slot_id
                || candidate_parent == MOSS_ROOT_ID
            {
                MOSS_ROOT_ID
            } else {
                let parent_valid = registry
                    .team_member(candidate_parent)
                    .ok()
                    .flatten()
                    .is_some_and(|m| m.enrolled)
                    && registry.slots().ok().is_some_and(|slots| {
                        slots.iter().any(|s| {
                            s.slot_id == candidate_parent
                                && !s.is_moss()
                                && !s.is_archived()
                                && crate::reconcile::slot_effective_status(s)
                                    != moss_core::slot::Status::Closed
                        })
                    });
                if parent_valid {
                    candidate_parent
                } else {
                    MOSS_ROOT_ID
                }
            };
            let eff_group = intent
                .team_group
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .or_else(|| super::team::default_group_from_cwd(&slot.cwd));
            let _ = registry.team_enroll(
                &slot.slot_id,
                Some(raw_parent),
                intent.org_role.as_deref(),
                eff_group.as_deref(),
                now,
            );
            for peer_id in &intent.peers {
                let peer = peer_id.trim();
                if !peer.is_empty() && peer != slot.slot_id {
                    // `team_add_link` enforces peer is active, non-Moss, and enrolled.
                    let _ = registry.team_add_link(&slot.slot_id, peer, LinkKind::Peer, None, now);
                }
            }
        } else if config.team.auto_enroll {
            let fallback_group = super::team::default_group_from_cwd(&slot.cwd);
            let _ = registry.team_enroll(
                &slot.slot_id,
                Some(MOSS_ROOT_ID),
                None,
                fallback_group.as_deref(),
                now,
            );
        }
    }

    let member = registry.team_member(&slot.slot_id).ok().flatten()?;
    if !member.needs_injection() {
        return None;
    }
    let ctx = super::team::build_org_charter_context(registry, slot, &member, state_dir, config);
    let zh = crate::i18n::lang() == crate::i18n::Lang::Zh;
    let charter = moss_core::team::render_org_charter(&ctx, zh);
    let _ = registry.team_mark_injected(&slot.slot_id, member.org_rev);
    Some(charter)
}

/// Who fired a hook.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Caller {
    /// A session someone works in, in a terminal.
    Person,
    /// A session Claude Code's supervisor runs in the background (`/resume`
    /// and `claude agents` start them there, 2.1.314): unattended, yet a
    /// person's conversation, and it carries on there.
    Background,
    /// `claude -p` and SDK sessions: nothing anyone restores.
    Headless,
}

/// Interactive sessions have `CLAUDE_CODE_SESSION_ATTENDED=1`; `claude -p`
/// and SDK sessions have `0` (F10), and so do background sessions, told
/// apart by Claude Code's own record of the process (the hook's environment
/// does not say). Claude Code recomputes ATTENDED for every process, whereas
/// `CLAUDE_CODE_ENTRYPOINT` is inherited when already set (e.g. from a tmux
/// server first started by an agent), so the entry point is only consulted
/// when ATTENDED is missing. Unknown counts as interactive so a real session
/// is never dropped.
fn caller() -> Caller {
    match env("CLAUDE_CODE_SESSION_ATTENDED") {
        Some(attended) if attended == "0" => {
            if background_process() {
                Caller::Background
            } else {
                Caller::Headless
            }
        }
        Some(_) => Caller::Person,
        None if env("CLAUDE_CODE_ENTRYPOINT").is_none_or(|e| e == "cli") => Caller::Person,
        None => Caller::Headless,
    }
}

/// `CLAUDE_PID` is a process Claude Code records as a background session.
fn background_process() -> bool {
    let Some(pid) = env("CLAUDE_PID").and_then(|p| p.parse::<u32>().ok()) else {
        return false;
    };
    let start = proc::start_time(pid);
    moss_core::agent::claude::process_entry(pid, start.as_deref())
        .is_some_and(|e| e.is_background())
}

fn restore_extra_keep_flags() -> Vec<String> {
    Config::load()
        .map(|c| c.restore.extra_keep_flags)
        .unwrap_or_default()
}

fn locate_tmux_from_env() -> Option<TmuxLoc> {
    let host_env = HostEnv::from_process();
    let socket = host_env.tmux_socket()?;
    TmuxBackend::with_socket(socket)
        .locate_from_env(&host_env)
        .and_then(|handle| handle.to_tmux_loc())
}

fn rex_opt_in(config: &Config) -> bool {
    config.multiplexer.backend == BackendKind::Rex
        || env(moss_core::host::HOST_BACKEND_ENV).as_deref() == Some(BackendKind::Rex.as_str())
}

fn locate_rex_from_env() -> Option<HostHandle> {
    let host_env = HostEnv::from_process();
    if host_env.rex_block.is_none() && host_env.rex_session_id.is_none() {
        return None;
    }
    let config = Config::load().unwrap_or_default();
    if !rex_opt_in(&config) {
        return None;
    }
    RexBackend::with_timeout(
        config.multiplexer.rex_server,
        std::time::Duration::from_millis(500),
    )
    .locate_from_env(&host_env)
}

fn env(key: &str) -> Option<String> {
    std::env::var(key).ok().filter(|v| !v.is_empty())
}

fn slot_hint_from_env() -> Option<SlotHint> {
    let slot_id = env(SLOT_ID_ENV)?;
    let expected_session_id = env(SESSION_ID_ENV)?;
    Some(SlotHint {
        slot_id,
        expected_session_id,
    })
}

/// Log `message` only the first time `key` comes up; a marker file in the
/// state dir remembers it.
fn log_once(key: &str, event: &str, message: &str) {
    let marker = store_dir::state_dir().join(format!(".logged-{key}"));
    if marker.exists() || !marker.is_absolute() {
        return;
    }
    let _ = std::fs::write(&marker, b"");
    log(event, message);
}

fn log(event: &str, message: &str) {
    let path = store_dir::hook_log_path();
    // Without HOME the path is relative: there is nowhere sensible to
    // log, and the hook must stay silent (and never create relative dirs).
    if !path.is_absolute() {
        return;
    }
    if !message.starts_with("skipped:") {
        moss_core::debug::DebugEvent::builder(
            moss_core::debug::DebugLevel::Warn,
            "hook",
            format!("hook_error_{event}"),
        )
        .reason(message)
        .emit();
    }
    // One write per line so concurrent hooks do not interleave.
    let line = format!("{} {event} {message}\n", rfc3339(now_ms()));
    let _ = (|| -> std::io::Result<()> {
        // Without HOME the path is relative: there is nowhere sensible to
        // log, and the hook must stay silent.
        if let Some(dir) = path.parent() {
            store_dir::ensure_private_dir(dir)?;
        }
        if std::fs::metadata(&path)
            .map(|m| m.len() > LOG_MAX_BYTES)
            .unwrap_or(false)
        {
            std::fs::remove_file(&path)?;
        }
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(&path)?
            .write_all(line.as_bytes())
    })();
}

#[cfg(test)]
mod tests {
    use super::*;
    use moss_core::config::MossMode;

    #[test]
    fn claude_and_agy_hook_output_schemas_match_protocol_contracts() {
        // Claude: combined systemMessage + hookSpecificOutput in ONE JSON object.
        let both = format_claude_hook_output("SessionStart", Some("outside tmux"), Some("charter"))
            .unwrap();
        let v: serde_json::Value = serde_json::from_str(&both).unwrap();
        assert_eq!(v["systemMessage"], "outside tmux");
        assert_eq!(v["hookSpecificOutput"]["hookEventName"], "SessionStart");
        assert_eq!(v["hookSpecificOutput"]["additionalContext"], "charter");

        // Claude: charter only on UserPromptSubmit.
        let only = format_claude_hook_output("UserPromptSubmit", None, Some("charter")).unwrap();
        let v2: serde_json::Value = serde_json::from_str(&only).unwrap();
        assert!(v2.get("systemMessage").is_none());
        assert_eq!(
            v2["hookSpecificOutput"]["hookEventName"],
            "UserPromptSubmit"
        );
        assert_eq!(v2["hookSpecificOutput"]["additionalContext"], "charter");

        // Claude: neither -> None.
        assert!(format_claude_hook_output("SessionStart", None, None).is_none());

        // AGY: exact official `injectSteps[].systemMessage.systemMessage` schema.
        let agy_out = format_agy_inject_output("org charter");
        let av: serde_json::Value = serde_json::from_str(&agy_out).unwrap();
        assert_eq!(
            av["injectSteps"][0]["systemMessage"]["systemMessage"],
            "org charter"
        );
    }

    #[test]
    fn maybe_inject_team_charter_consumes_one_time_intent_and_rejects_forgery_and_replay() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path();
        let mut reg = Registry::open(&state.join("registry.db")).unwrap();
        let seed_slot = |reg: &mut Registry, sid: &str, name: &str| -> Slot {
            let ev = Event::Start {
                source: StartSource::Startup,
                session_id: sid.into(),
                cwd: "/tmp/work/demo".into(),
                title: Some(name.into()),
                transcript_path: None,
            };
            let ctx = Context {
                pid: None,
                pid_start: None,
                tmux: None,
                launch_args: None,
                provider: None,
                now_ms: now_ms(),
            };
            reg.apply_for(AgentKind::Agy, &ev, &ctx).unwrap();
            reg.slots()
                .unwrap()
                .into_iter()
                .find(|s| s.session_id == sid)
                .unwrap()
        };

        let slot = seed_slot(&mut reg, "sess-team-1", "worker-1");
        let enrolled_peer = seed_slot(&mut reg, "sess-peer-ok", "peer-ok");
        let orphan_peer = seed_slot(&mut reg, "sess-peer-orphan", "peer-orphan");
        let moss_slot = seed_slot(&mut reg, "sess-moss", "Moss");
        reg.set_role(&moss_slot.slot_id, moss::ROLE).unwrap();
        reg.team_enroll(
            &enrolled_peer.slot_id,
            Some(MOSS_ROOT_ID),
            Some("peer"),
            Some("core"),
            now_ms(),
        )
        .unwrap();

        let token = reg
            .team_create_launch_intent(
                None,
                MOSS_ROOT_ID,
                Some("worker"),
                Some("core"),
                &[
                    enrolled_peer.slot_id.clone(),
                    orphan_peer.slot_id.clone(),
                    moss_slot.slot_id.clone(),
                ],
                now_ms(),
            )
            .unwrap();

        // Steward mode: never consumes token or injects.
        let mut cfg = Config::default();
        cfg.moss.enabled = true;
        cfg.moss.mode = MossMode::Steward;
        assert!(
            maybe_inject_team_charter_with_token(&reg, &slot, &cfg, state, Some(&token)).is_none()
        );
        assert!(reg.team_member(&slot.slot_id).unwrap().is_none());

        // Host mode (`moss-kube`): forged/unknown token does NOT enroll.
        cfg.moss.mode = MossMode::Host;
        assert!(maybe_inject_team_charter_with_token(
            &reg,
            &slot,
            &cfg,
            state,
            Some("forged-token-deadbeef"),
        )
        .is_none());
        assert!(reg.team_member(&slot.slot_id).unwrap().is_none());

        // Valid one-time token enrolls slot, links ONLY valid enrolled non-Moss peer, and injects charter.
        let first = maybe_inject_team_charter_with_token(&reg, &slot, &cfg, state, Some(&token));
        assert!(first.is_some());
        assert!(first.unwrap().contains("peer-ok"));
        let links = reg.team_links().unwrap();
        assert_eq!(
            links.len(),
            1,
            "only enrolled non-Moss peer may be linked: {links:?}"
        );

        // Second call with unchanged org_rev -> None (zero redundant injection!).
        assert!(maybe_inject_team_charter_with_token(&reg, &slot, &cfg, state, None).is_none());

        // Replaying the same consumed token on a nested child session MUST NOT enroll it!
        let nested_child = seed_slot(&mut reg, "sess-nested-child", "nested");
        assert!(maybe_inject_team_charter_with_token(
            &reg,
            &nested_child,
            &cfg,
            state,
            Some(&token),
        )
        .is_none());
        assert!(reg.team_member(&nested_child.slot_id).unwrap().is_none());

        // Updating role bumps org_rev -> injects updated charter once.
        let rev_before = reg.team_member(&slot.slot_id).unwrap().unwrap().org_rev;
        reg.team_update_member(&slot.slot_id, None, Some("leader"), None, now_ms())
            .unwrap();
        let second = maybe_inject_team_charter_with_token(&reg, &slot, &cfg, state, None);
        assert!(second.is_some());
        let text = second.unwrap();
        assert!(text.contains(&format!("rev {}", rev_before + 1)), "{text}");
        assert!(text.contains("leader"), "{text}");
    }

    #[test]
    fn hook_signal_tracks_denial_ring_busy_duration_and_context_usage_tier_reset() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path();
        let slot_id = "01JSIGNAL00000000000000001";

        // Busy duration tracking for Owner Decision D3.
        record_busy_started(state, slot_id, 100_000);
        record_stop_signal(state, slot_id, 135_000);
        let sig = read_hook_signal(state, slot_id).unwrap();
        assert_eq!(sig.last_stop_at_ms, Some(135_000));
        assert_eq!(sig.last_stop_busy_duration_ms, Some(35_000));
        assert_eq!(sig.last_busy_started_at_ms, None);

        // Tool denial ring buffer (>=3 within 2m).
        record_tool_denial(state, slot_id, Some("Bash"), 200_000);
        record_tool_denial(state, slot_id, Some("Bash"), 210_000);
        record_tool_denial(state, slot_id, Some("Edit"), 220_000);
        let sig = read_hook_signal(state, slot_id).unwrap();
        assert_eq!(sig.tool_denials_ms, vec![200_000, 210_000, 220_000]);
        assert_eq!(sig.last_denied_tool.as_deref(), Some("Edit"));

        // Context usage refresh preserves tier_notified >= 40% and resets < 40%.
        let mut reg = Registry::open(&state.join("registry.db")).unwrap();
        let tp = state.join("t.jsonl");
        std::fs::write(
            &tp,
            "{\"type\":\"assistant\",\"message\":{\"model\":\"claude-sonnet-4-6\",\"usage\":{\"input_tokens\":120000,\"cache_read_input_tokens\":0,\"cache_creation_input_tokens\":0}}}\n",
        )
        .unwrap();
        let ctx = Context {
            pid: None,
            pid_start: None,
            tmux: None,
            launch_args: None,
            provider: None,
            now_ms: 100_000,
        };
        reg.apply(
            &Event::Start {
                source: StartSource::Startup,
                session_id: "sess-cu".into(),
                cwd: "/tmp/work".into(),
                title: Some("worker".into()),
                transcript_path: Some(tp.to_string_lossy().into_owned()),
            },
            &ctx,
        )
        .unwrap();
        let mut slot = reg.slots().unwrap().pop().unwrap();
        reg.set_context_usage(
            &slot.slot_id,
            &moss_core::slot::SlotContextUsage {
                used_tokens: 105_000,
                window_tokens: 200_000,
                pct: 52,
                tier_notified: 50,
                updated_at_ms: 100_000,
            },
        )
        .unwrap();
        slot = reg.slots().unwrap().pop().unwrap();
        refresh_slot_context_usage(&reg, &slot, None, 110_000);
        let after_high = reg.slots().unwrap().pop().unwrap().context_usage.unwrap();
        assert_eq!(after_high.pct, 60);
        assert_eq!(after_high.tier_notified, 50);

        // Post-compact transcript drops to 20% -> tier_notified resets to 0.
        std::fs::write(
            &tp,
            "{\"type\":\"assistant\",\"message\":{\"model\":\"claude-sonnet-4-6\",\"usage\":{\"input_tokens\":40000}}}\n",
        )
        .unwrap();
        slot = reg.slots().unwrap().pop().unwrap();
        refresh_slot_context_usage(&reg, &slot, None, 120_000);
        let after_compact = reg.slots().unwrap().pop().unwrap().context_usage.unwrap();
        assert_eq!(after_compact.pct, 20);
        assert_eq!(after_compact.tier_notified, 0);
    }
}
