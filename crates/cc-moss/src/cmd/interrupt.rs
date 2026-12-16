//! Ancestor-only `cc-moss interrupt` and `cc-moss compact` commands.
//!
//! Security invariant: ONLY the Owner terminal, Host Moss (`CC_MOSS_ROLE=moss`),
//! or a direct/transitive ancestor in `team_members` may interrupt or trigger
//! `/compact` on a target session. Peers, subordinates, and unrelated branches
//! are strictly rejected with `"forbidden"`.

use std::path::Path;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use moss_core::event::SLOT_ID_ENV;
use moss_core::host::{AnyHostBackend, HostBackend, HostCaptureOptions};
use moss_core::moss::reply as moss_reply;
use moss_core::registry::Registry;
use moss_core::slot::{now_ms, Slot, Status};
use moss_core::slot_inbox::{
    self, SenderRelation, SlotMessage, SlotMessageKind, SlotMessagePriority,
};
use moss_core::team::{is_ancestor, TeamMember, MOSS_ROOT_ID};
use moss_core::{moss, proc, store_dir};
use serde_json::json;

use super::slot_courier;

/// Default bounded wait for a target session to drop to idle after `Escape`.
pub const DEFAULT_INTERRUPT_TIMEOUT_SECS: u64 = 8;

/// Delay before sending a second `Escape` if the target is still busy.
const SECOND_ESCAPE_DELAY: Duration = Duration::from_millis(1500);

/// Delay before sending optional single `C-c` when `--abort-shell` is requested.
const ABORT_SHELL_DELAY: Duration = Duration::from_millis(3000);

/// Watchdog timeout in seconds reported by `cc-moss compact`.
pub const COMPACT_WATCH_TIMEOUT_SECS: u64 = 90;

/// Timeout for individual host backend calls during interrupt.
const BACKEND_TIMEOUT: Duration = Duration::from_secs(5);

/// Verified caller identity for ancestor ACL checks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallerIdentity {
    /// Local human terminal outside any managed agent session or worker context.
    Owner,
    /// Host Moss (`CC_MOSS_ROLE=moss` or Moss's own slot).
    Moss,
    /// A managed non-Moss session (or fail-closed agent environment).
    Session { slot_id: String, name: String },
}

impl CallerIdentity {
    pub fn display_name(&self, state_dir: &Path) -> String {
        match self {
            CallerIdentity::Owner => "owner".to_string(),
            CallerIdentity::Moss => {
                let moss_home = moss::home_dir(state_dir);
                super::web::api_overview_todos::resolve_bot_display_name(
                    state_dir, &moss_home, None,
                )
            }
            CallerIdentity::Session { name, .. } => name.clone(),
        }
    }

    #[allow(clippy::wrong_self_convention)]
    pub fn from_slot_id(&self) -> Option<String> {
        match self {
            CallerIdentity::Owner => None,
            CallerIdentity::Moss => Some(MOSS_ROOT_ID.to_string()),
            CallerIdentity::Session { slot_id, .. } => Some(slot_id.clone()),
        }
    }

    pub fn sender_relation(&self) -> SenderRelation {
        match self {
            CallerIdentity::Owner => SenderRelation::Owner,
            CallerIdentity::Moss | CallerIdentity::Session { .. } => SenderRelation::Superior,
        }
    }
}

/// Detect the current process's [`CallerIdentity`] in fail-closed fashion:
/// - `CC_MOSS_ROLE=moss` -> `Moss`
/// - Verified managed slot via `whoami::resolve_self` -> `Moss` or `Session`
/// - Any agent slot/worker env var set (`CC_MOSS_SLOT_ID`, `CC_MOSS_SLOT`,
///   `CC_MOSS_WORKER_CHANNEL`) -> `Session` (never elevated to `Owner`)
/// - Otherwise -> `Owner`
pub fn detect_caller_identity(slots: &[Slot]) -> CallerIdentity {
    if std::env::var(moss::ROLE_ENV).ok().as_deref() == Some(moss::ROLE) {
        return CallerIdentity::Moss;
    }

    let probe = super::whoami::probe_current_process();
    if let Some((slot, _)) = super::whoami::resolve_self(slots, &probe, proc::is_alive) {
        if slot.is_moss() {
            return CallerIdentity::Moss;
        }
        return CallerIdentity::Session {
            slot_id: slot.slot_id.clone(),
            name: slot_label(slot),
        };
    }

    // Fail-closed: if agent environment variables are present even when pane/PID
    // resolution missed, never misclassify an agent process as Owner.
    if let Some(env_slot) = std::env::var(SLOT_ID_ENV)
        .or_else(|_| std::env::var("CC_MOSS_SLOT"))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
    {
        if let Some(slot) = slots
            .iter()
            .find(|s| s.slot_id == env_slot || s.name.as_deref() == Some(env_slot.as_str()))
        {
            if slot.is_moss() {
                return CallerIdentity::Moss;
            }
            return CallerIdentity::Session {
                slot_id: slot.slot_id.clone(),
                name: slot_label(slot),
            };
        }
        return CallerIdentity::Session {
            slot_id: env_slot.clone(),
            name: env_slot,
        };
    }

    if std::env::var("CC_MOSS_WORKER_CHANNEL")
        .ok()
        .is_some_and(|v| !v.trim().is_empty())
    {
        return CallerIdentity::Session {
            slot_id: "slack-worker".to_string(),
            name: "slack-worker".to_string(),
        };
    }

    CallerIdentity::Owner
}

/// Enforce the strict ancestor ACL:
/// - `Owner` -> allowed
/// - `Moss` -> allowed
/// - `Session` -> allowed ONLY if [`is_ancestor`] confirms `caller.slot_id` is a
///   direct or transitive superior of `target_slot_id`; peers, subordinates, self,
///   unenrolled slots, and unrelated branches return `Err("forbidden")`.
pub fn check_ancestor_acl(
    caller: &CallerIdentity,
    members: &[TeamMember],
    target_slot_id: &str,
) -> Result<(), String> {
    match caller {
        CallerIdentity::Owner | CallerIdentity::Moss => Ok(()),
        CallerIdentity::Session { slot_id, .. } => {
            if is_ancestor(members, slot_id, target_slot_id) {
                Ok(())
            } else {
                Err("forbidden".to_string())
            }
        }
    }
}

/// Build the `/compact` command string for an optional focus hint.
pub fn build_compact_command(focus: Option<&str>) -> String {
    match focus.map(str::trim).filter(|s| !s.is_empty()) {
        Some(f) => format!("/compact {f}"),
        None => "/compact".to_string(),
    }
}

fn slot_label(slot: &Slot) -> String {
    slot.name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| slot.slot_id.clone())
}

fn emit_json_error(json_out: bool, error_code: &str, reason: &str) -> ExitCode {
    if json_out {
        println!(
            "{}",
            json!({
                "ok": false,
                "error": error_code,
                "reason": reason,
            })
        );
    } else {
        eprintln!("cc-moss: {error_code}: {reason}");
    }
    ExitCode::FAILURE
}

/// Interrupt a running subordinate session (`Escape`, optional retry, optional
/// `--abort-shell` single `C-c`, bounded idle wait, and optional `--then`
/// high-priority directive).
pub fn run_interrupt(
    target: &str,
    then_directive: Option<&str>,
    abort_shell: bool,
    timeout_secs: u64,
    json: bool,
) -> ExitCode {
    let state_dir = store_dir::state_dir();
    let registry = match Registry::open(&store_dir::registry_path()) {
        Ok(r) => r,
        Err(e) => return emit_json_error(json, "registry_error", &e.to_string()),
    };
    let slots = match registry.slots() {
        Ok(s) => s,
        Err(e) => return emit_json_error(json, "registry_error", &e.to_string()),
    };
    let slot = match super::resolve(&slots, target) {
        Ok(s) => s.clone(),
        Err(e) => return emit_json_error(json, "not_found", &e.to_string()),
    };

    let members = registry.team_members().unwrap_or_default();
    let caller = detect_caller_identity(&slots);
    if let Err(code) = check_ancestor_acl(&caller, &members, &slot.slot_id) {
        return emit_json_error(
            json,
            &code,
            "only Owner, Moss, or a direct/transitive ancestor may interrupt this session",
        );
    }

    if slot.is_archived() || crate::reconcile::slot_effective_status(&slot) == Status::Closed {
        return emit_json_error(
            json,
            "target_closed",
            "target session is closed or archived",
        );
    }

    let Some(handle) = slot.resolved_host_handle() else {
        return emit_json_error(
            json,
            "no_host_handle",
            "target session is not running in a managed terminal backend",
        );
    };
    let backend = match AnyHostBackend::for_handle(&handle, BACKEND_TIMEOUT) {
        Ok(b) => b,
        Err(e) => return emit_json_error(json, "backend_error", &e.to_string()),
    };

    let directive = match then_directive {
        Some(raw) => match super::send::validate_text(raw) {
            Ok(v) => Some(v.to_string()),
            Err(e) => return emit_json_error(json, "invalid_text", &e.to_string()),
        },
        None => None,
    };

    let wait_budget = Duration::from_secs(if timeout_secs == 0 {
        DEFAULT_INTERRUPT_TIMEOUT_SECS
    } else {
        timeout_secs
    });
    let started = Instant::now();

    // Send initial Escape to abort active model generation / tool loop without killing the agent.
    if let Err(e) = backend.send_key(&handle, "Escape") {
        return emit_json_error(json, "send_key_failed", &e.to_string());
    }

    let mut retried_escape = false;
    let mut sent_ctrl_c = false;
    let mut interrupted = false;

    loop {
        let elapsed = started.elapsed();

        let reg_idle = registry
            .slots()
            .ok()
            .and_then(|list| list.into_iter().find(|s| s.slot_id == slot.slot_id))
            .is_none_or(|s| !s.busy);
        let screen_idle = backend
            .capture(
                &handle,
                HostCaptureOptions {
                    escape_sequences: true,
                    tail_lines: Some(40),
                },
            )
            .map(|s| !moss_reply::working(&s))
            .unwrap_or(reg_idle);

        if reg_idle && screen_idle {
            interrupted = true;
            break;
        }

        if elapsed >= wait_budget {
            break;
        }

        if !retried_escape && elapsed >= SECOND_ESCAPE_DELAY {
            let _ = backend.send_key(&handle, "Escape");
            retried_escape = true;
        }

        if abort_shell && !sent_ctrl_c && elapsed >= ABORT_SHELL_DELAY {
            let _ = backend.send_key(&handle, "C-c");
            sent_ctrl_c = true;
        }

        std::thread::sleep(Duration::from_millis(150));
    }

    let aborted_ms = started.elapsed().as_millis() as u64;
    let mut delivered_msg_id: Option<String> = None;

    if let Some(dir_text) = directive {
        let msg = SlotMessage::new(
            slot.slot_id.clone(),
            caller.from_slot_id(),
            caller.display_name(&state_dir),
            caller.sender_relation(),
            SlotMessageKind::Interrupt,
            SlotMessagePriority::Urgent,
            dir_text,
        );
        match slot_inbox::enqueue(&state_dir, msg) {
            Ok(queued) => {
                delivered_msg_id = Some(queued.id.clone());
                if interrupted {
                    let latest = registry
                        .slots()
                        .ok()
                        .and_then(|list| list.into_iter().find(|s| s.slot_id == slot.slot_id))
                        .unwrap_or_else(|| slot.clone());
                    let _ = slot_courier::try_deliver_one_now(
                        &state_dir,
                        &latest,
                        &queued.id,
                        now_ms(),
                    );
                }
            }
            Err(e) => return emit_json_error(json, "enqueue_failed", &e.to_string()),
        }
    }

    let reason = if interrupted {
        None
    } else {
        Some("still_busy_after_timeout")
    };

    let lvl = if interrupted {
        moss_core::debug::DebugLevel::Info
    } else {
        moss_core::debug::DebugLevel::Warn
    };
    if moss_core::debug::should_record(lvl, "org") {
        moss_core::debug::DebugEvent::builder(lvl, "org", "interrupt_dispatched")
            .slot_id(slot.slot_id.clone())
            .opt_trace_id(delivered_msg_id.clone())
            .decision(if interrupted { "allow" } else { "fail" })
            .opt_reason(reason.map(str::to_string))
            .duration_ms(aborted_ms)
            .emit();
    }

    if json {
        println!(
            "{}",
            json!({
                "ok": interrupted,
                "interrupted": interrupted,
                "aborted_ms": aborted_ms,
                "delivered_msg_id": delivered_msg_id,
                "reason": reason,
            })
        );
    } else if interrupted {
        let name = slot_label(&slot);
        match &delivered_msg_id {
            Some(id) => {
                println!("Interrupted `{name}` in {aborted_ms}ms and dispatched directive ({id}).")
            }
            None => println!("Interrupted `{name}` in {aborted_ms}ms."),
        }
    } else {
        eprintln!(
            "cc-moss: `{}` is still busy after {}ms (still_busy_after_timeout)",
            slot_label(&slot),
            aborted_ms
        );
    }

    if interrupted {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// Trigger `/compact [focus]` on a subordinate session via `SlotCourier` /
/// `slot_inbox` (`Urgent`) and arm the 90-second `CompactWatchdog`.
pub fn run_compact(target: &str, focus: Option<&str>, json: bool) -> ExitCode {
    let state_dir = store_dir::state_dir();
    let registry = match Registry::open(&store_dir::registry_path()) {
        Ok(r) => r,
        Err(e) => return emit_json_error(json, "registry_error", &e.to_string()),
    };
    let slots = match registry.slots() {
        Ok(s) => s,
        Err(e) => return emit_json_error(json, "registry_error", &e.to_string()),
    };
    let slot = match super::resolve(&slots, target) {
        Ok(s) => s.clone(),
        Err(e) => return emit_json_error(json, "not_found", &e.to_string()),
    };

    let members = registry.team_members().unwrap_or_default();
    let caller = detect_caller_identity(&slots);
    if let Err(code) = check_ancestor_acl(&caller, &members, &slot.slot_id) {
        return emit_json_error(
            json,
            &code,
            "only Owner, Moss, or a direct/transitive ancestor may compact this session",
        );
    }

    if slot.is_archived() || crate::reconcile::slot_effective_status(&slot) == Status::Closed {
        return emit_json_error(
            json,
            "target_closed",
            "target session is closed or archived",
        );
    }

    let compact_cmd = build_compact_command(focus);
    if let Err(e) = super::send::validate_text(&compact_cmd) {
        return emit_json_error(json, "invalid_text", &e.to_string());
    }

    let msg = SlotMessage::new(
        slot.slot_id.clone(),
        caller.from_slot_id(),
        caller.display_name(&state_dir),
        caller.sender_relation(),
        SlotMessageKind::Chat,
        SlotMessagePriority::Urgent,
        compact_cmd,
    );

    let queued = match slot_inbox::enqueue(&state_dir, msg) {
        Ok(m) => m,
        Err(e) => return emit_json_error(json, "enqueue_failed", &e.to_string()),
    };

    let now = now_ms();
    let _ = slot_courier::try_deliver_one_now(&state_dir, &slot, &queued.id, now);

    // Resolve parent slot id for watchdog alert routing (prefer org parent, else caller, else moss).
    let parent_slot_id = members
        .iter()
        .find(|m| m.slot_id == slot.slot_id && m.enrolled)
        .map(|m| m.effective_parent().to_string())
        .or_else(|| caller.from_slot_id())
        .or_else(|| Some(MOSS_ROOT_ID.to_string()));

    let name = slot_label(&slot);
    if let Err(e) = slot_courier::register_compact_watch(
        &state_dir,
        &slot.slot_id,
        &name,
        parent_slot_id.as_deref(),
        now,
    ) {
        return emit_json_error(json, "watchdog_error", &e.to_string());
    }

    if moss_core::debug::should_record(moss_core::debug::DebugLevel::Info, "org") {
        moss_core::debug::DebugEvent::builder(
            moss_core::debug::DebugLevel::Info,
            "org",
            "compact_dispatched",
        )
        .slot_id(slot.slot_id.clone())
        .trace_id(queued.id.clone())
        .decision("allow")
        .emit();
    }

    if json {
        println!(
            "{}",
            json!({
                "ok": true,
                "slot_id": slot.slot_id,
                "watch_timeout_secs": COMPACT_WATCH_TIMEOUT_SECS,
                "msg_id": queued.id,
            })
        );
    } else {
        println!(
            "Scheduled `/compact` for `{name}` (msg {}, 90s watchdog active).",
            queued.id
        );
    }

    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member(slot_id: &str, parent: Option<&str>, enrolled: bool) -> TeamMember {
        TeamMember {
            slot_id: slot_id.to_string(),
            parent_slot_id: parent.map(str::to_string),
            org_role: None,
            team_group: None,
            enrolled,
            org_rev: 1,
            injected_rev: 1,
            updated_at_ms: 0,
        }
    }

    #[test]
    fn ancestor_acl_allows_owner_moss_parent_grandparent_and_denies_peer_child_unrelated() {
        let members = vec![
            member("leader-a", Some("moss"), true),
            member("mid-lead", Some("leader-a"), true),
            member("worker-a", Some("mid-lead"), true),
            member("peer-b", Some("moss"), true),
            member("branch-b-worker", Some("peer-b"), true),
        ];

        // Owner & Moss are always allowed
        assert!(check_ancestor_acl(&CallerIdentity::Owner, &members, "worker-a").is_ok());
        assert!(check_ancestor_acl(&CallerIdentity::Moss, &members, "worker-a").is_ok());

        // Direct parent allowed
        let mid = CallerIdentity::Session {
            slot_id: "mid-lead".into(),
            name: "mid-lead".into(),
        };
        assert!(check_ancestor_acl(&mid, &members, "worker-a").is_ok());

        // Grandparent allowed
        let leader = CallerIdentity::Session {
            slot_id: "leader-a".into(),
            name: "leader-a".into(),
        };
        assert!(check_ancestor_acl(&leader, &members, "worker-a").is_ok());

        // Peer DENIED
        let peer = CallerIdentity::Session {
            slot_id: "peer-b".into(),
            name: "peer-b".into(),
        };
        assert_eq!(
            check_ancestor_acl(&peer, &members, "leader-a").unwrap_err(),
            "forbidden"
        );
        assert_eq!(
            check_ancestor_acl(&peer, &members, "worker-a").unwrap_err(),
            "forbidden"
        );

        // Child (subordinate) DENIED
        let worker = CallerIdentity::Session {
            slot_id: "worker-a".into(),
            name: "worker-a".into(),
        };
        assert_eq!(
            check_ancestor_acl(&worker, &members, "mid-lead").unwrap_err(),
            "forbidden"
        );
        assert_eq!(
            check_ancestor_acl(&worker, &members, "leader-a").unwrap_err(),
            "forbidden"
        );

        // Unrelated branch DENIED
        let other_worker = CallerIdentity::Session {
            slot_id: "branch-b-worker".into(),
            name: "branch-b-worker".into(),
        };
        assert_eq!(
            check_ancestor_acl(&other_worker, &members, "worker-a").unwrap_err(),
            "forbidden"
        );

        // Self DENIED
        assert_eq!(
            check_ancestor_acl(&leader, &members, "leader-a").unwrap_err(),
            "forbidden"
        );
    }

    #[test]
    fn build_compact_command_formats_optional_focus() {
        assert_eq!(build_compact_command(None), "/compact");
        assert_eq!(build_compact_command(Some("   ")), "/compact");
        assert_eq!(
            build_compact_command(Some(" keep CI regression root cause ")),
            "/compact keep CI regression root cause"
        );
    }
}
