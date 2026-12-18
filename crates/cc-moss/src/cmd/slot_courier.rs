//! Unified `SlotCourier` for reliable per-slot durable inbox delivery and
//! `CompactWatchdog` for detecting hung `/compact` turns (>90s).

use std::collections::HashMap;
use std::fs::{File, OpenOptions, Permissions};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{bail, Result};
use moss_core::fs_atomic::{
    ensure_private_dir, read_no_follow, with_exclusive_lock, write_atomic_private,
};
use moss_core::host::{
    AnyHostBackend, HostBackend, HostCaptureOptions, SendTextMode, SendTextOptions,
};
use moss_core::moss::inbox as moss_inbox;
use moss_core::moss::reply as moss_reply;
use moss_core::slot::{rfc3339, Slot, Status};
use moss_core::slot_inbox::{
    self, SenderRelation, SlotMessage, SlotMessageKind, SlotMessagePriority, SlotMessageStatus,
};
use moss_core::team::MOSS_ROOT_ID;
use serde::{Deserialize, Serialize};

/// Timeout for individual host-backend tmux operations.
const BACKEND_TIMEOUT: Duration = Duration::from_secs(5);

/// Maximum delivery attempts before a message transitions to `Failed`.
pub const MAX_ATTEMPTS: u32 = 5;

/// Exponential backoff schedule in seconds between failed delivery attempts.
pub const RETRY_BACKOFF_SECS: [u64; 5] = [2, 5, 15, 30, 60];

/// Watchdog timeout before a `/compact` turn is declared hung (90 seconds).
pub const COMPACT_WATCH_TIMEOUT_MS: i64 = 90_000;

/// Brief grace period after `/compact` dispatch before treating an idle slot as finished.
pub const COMPACT_SETTLE_GRACE_MS: i64 = 3_000;

/// Maximum bytes accepted when reading `compact-watches.json`.
const MAX_WATCHES_BYTES: usize = 256 * 1024;

/// Return retry backoff in milliseconds for the given 1-based attempt number.
pub fn retry_backoff_ms(attempt: u32) -> i64 {
    let idx = attempt
        .saturating_sub(1)
        .min((RETRY_BACKOFF_SECS.len() - 1) as u32) as usize;
    (RETRY_BACKOFF_SECS[idx] as i64) * 1000
}

/// Outcome of evaluating the 4 pre-delivery safety gates for a target slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GateVerdict {
    Ready,
    Defer(&'static str),
    FailTargetClosed(&'static str),
}

/// Summary counters returned by [`SlotCourier::tick`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CourierTickReport {
    pub delivered: usize,
    pub failed: usize,
    pub deferred: usize,
    pub expired: usize,
}

/// Terminal operations abstracted for deterministic unit testing of [`SlotCourier`].
pub trait SlotPaneOps {
    fn capture_screen(&self, slot: &Slot) -> Result<String>;
    fn send_text(&self, slot: &Slot, state_dir: &Path, text: &str) -> Result<()>;
    fn send_key(&self, slot: &Slot, key: &str) -> Result<()>;
    fn sleep(&self, dur: Duration);
    fn is_alive(&self, pid: u32, pid_start: Option<&str>) -> bool;
}

/// Live terminal backend adapter backed by [`AnyHostBackend`].
pub struct HostSlotPaneOps;

impl SlotPaneOps for HostSlotPaneOps {
    fn capture_screen(&self, slot: &Slot) -> Result<String> {
        let Some(handle) = slot.resolved_host_handle() else {
            bail!("slot `{}` has no managed host handle", slot.slot_id);
        };
        let backend = AnyHostBackend::for_handle(&handle, BACKEND_TIMEOUT)?;
        backend.capture(
            &handle,
            HostCaptureOptions {
                escape_sequences: true,
                tail_lines: Some(60),
            },
        )
    }

    fn send_text(&self, slot: &Slot, state_dir: &Path, text: &str) -> Result<()> {
        let Some(handle) = slot.resolved_host_handle() else {
            bail!("slot `{}` has no managed host handle", slot.slot_id);
        };
        let backend = AnyHostBackend::for_handle(&handle, BACKEND_TIMEOUT)?;
        let agy_slash = slot.agent == "agy" && text.trim_start().starts_with('/');
        let buffer = format!("cc-moss-courier-{}", std::process::id());
        let opts = if text.contains('\n') || agy_slash {
            SendTextOptions {
                mode: SendTextMode::BracketedPaste,
                scratch_dir: Some(state_dir),
                buffer_name: Some(&buffer),
            }
        } else {
            SendTextOptions {
                mode: SendTextMode::Literal,
                scratch_dir: None,
                buffer_name: None,
            }
        };
        backend.send_text(&handle, text, &opts)
    }

    fn send_key(&self, slot: &Slot, key: &str) -> Result<()> {
        let Some(handle) = slot.resolved_host_handle() else {
            bail!("slot `{}` has no managed host handle", slot.slot_id);
        };
        let backend = AnyHostBackend::for_handle(&handle, BACKEND_TIMEOUT)?;
        backend.send_key(&handle, key)
    }

    fn sleep(&self, dur: Duration) {
        std::thread::sleep(dur);
    }

    fn is_alive(&self, pid: u32, pid_start: Option<&str>) -> bool {
        moss_core::proc::is_alive(pid, pid_start)
    }
}

/// Evaluate the 4 safety gates before injecting any message into `slot`:
/// 1. `status == Running` (`Closed` or `is_archived()` -> `FailTargetClosed("target_closed")`;
///    `Interrupted` -> `Defer("target_interrupted")`);
/// 2. `slot.attention.is_none()` (never inject into an Ask/Permission modal);
/// 3. `!slot.busy` (target not actively generating a turn);
/// 4. Input box clean (defer if human draft or on-screen confirm/working state is detected;
///    never send `C-u` to wipe human typing).
pub fn evaluate_gates(slot: &Slot, ops: &dyn SlotPaneOps) -> GateVerdict {
    if slot.is_archived() {
        return GateVerdict::FailTargetClosed("target_closed");
    }
    let eff = slot.effective_status(|pid, start| ops.is_alive(pid, start));
    match eff {
        Status::Closed => return GateVerdict::FailTargetClosed("target_closed"),
        Status::Interrupted => return GateVerdict::Defer("target_interrupted"),
        Status::Running => {}
    }

    if slot.attention.is_some() {
        return GateVerdict::Defer("attention_modal_active");
    }
    if slot.busy {
        return GateVerdict::Defer("target_busy");
    }
    if slot.resolved_host_handle().is_none() {
        return GateVerdict::Defer("no_host_handle");
    }

    let Ok(screen) = ops.capture_screen(slot) else {
        return GateVerdict::Defer("capture_unavailable");
    };
    if moss_reply::confirm_prompt(&screen) {
        return GateVerdict::Defer("confirm_prompt_on_screen");
    }
    if moss_reply::working(&screen) {
        return GateVerdict::Defer("working_on_screen");
    }
    if moss_inbox::input_has_text(&screen) {
        return GateVerdict::Defer("human_draft_present");
    }

    GateVerdict::Ready
}

/// Compute the terminal text payload for `msg`.
///
/// Direct slash commands authorized by Owner/Superior (e.g. `/compact [focus]`)
/// are delivered raw so Claude Code / AGY execute the slash command; all other
/// messages carry the structured [`slot_inbox::format_delivery_envelope`] header.
pub fn payload_for_delivery(msg: &SlotMessage) -> String {
    let trimmed = msg.text.trim();
    if matches!(
        msg.from_relation,
        SenderRelation::Owner | SenderRelation::Superior
    ) && (trimmed == "/compact" || trimmed.starts_with("/compact "))
    {
        return trimmed.to_string();
    }
    slot_inbox::format_delivery_envelope(msg)
}

/// Verify that `payload` appeared in the terminal pane before pressing Enter.
///
/// Matches any of:
/// 1. The payload's tail appears in the input box or recent pane lines;
/// 2. Claude Code / AGY's collapsed paste marker (`[Pasted text ...]`) appears;
/// 3. The message's unique envelope tag (`[cc-moss msg #XXXX ...]` / `#XXXX`)
///    appears in the input box (for long multi-line pastes whose tail scrolled);
/// 4. The input box now holds non-empty text (Gate 4 verified the box was empty
///    immediately before `send_text`, so any landed text MUST be submitted and
///    never abandoned unsubmitted in the input box).
fn screen_confirms_paste(screen: &str, msg: &SlotMessage, payload: &str) -> bool {
    let tail = moss_inbox::tail(payload);
    if tail.is_empty() {
        return true;
    }
    if moss_inbox::shows(screen, &tail) {
        return true;
    }
    let tag = slot_inbox::envelope_tag(msg);
    let squeezed_tag = moss_inbox::squeeze(&tag);
    if !squeezed_tag.is_empty() && moss_inbox::shows(screen, &squeezed_tag) {
        return true;
    }
    let plain = moss_inbox::plain(screen);
    let recent: String = plain
        .lines()
        .rev()
        .take(20)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<Vec<_>>()
        .join("\n");
    let squeezed = moss_inbox::squeeze(&recent);
    if squeezed.contains(&tail)
        || squeezed.contains("[Pastedtext")
        || (!squeezed_tag.is_empty() && squeezed.contains(&squeezed_tag))
    {
        return true;
    }
    moss_inbox::input_has_text(screen)
}

/// Detect whether a paste has already been submitted by the target TUI (e.g.
/// the input box is now empty AND either the agent is already working on the
/// turn or the message's unique envelope tag already appears in non-input
/// scrollback above the input box).
///
/// CRITICAL: Never return `true` while `moss_inbox::input_has_text(screen)` is
/// `true` — if text is still sitting inside the input box, it was NOT submitted!
fn screen_shows_already_submitted(screen: &str, msg: &SlotMessage, payload: &str) -> bool {
    if moss_inbox::input_has_text(screen) {
        return false;
    }
    if moss_reply::working(screen) {
        return true;
    }
    let tag = slot_inbox::envelope_tag(msg);
    if !payload.starts_with(&tag) {
        return false;
    }
    let plain = moss_inbox::plain(screen);
    let lines: Vec<String> = plain.lines().map(String::from).collect();
    let Some(top) = moss_inbox::input_box_top(&lines) else {
        return false;
    };
    let scrollback = lines[..top].join("\n");
    moss_inbox::squeeze(&scrollback).contains(&moss_inbox::squeeze(&tag))
}

/// RAII guard releasing the per-slot non-blocking delivery `flock` on drop.
struct DeliverLockGuard {
    file: File,
}

impl Drop for DeliverLockGuard {
    fn drop(&mut self) {
        // SAFETY: `self.file` holds an open file descriptor owned by this guard.
        unsafe {
            libc::flock(self.file.as_raw_fd(), libc::LOCK_UN);
        }
    }
}

/// Try to acquire the non-blocking per-slot delivery lock
/// (`<state>/inboxes/<slot_id>/.deliver.lock`).
///
/// Returns `Ok(None)` when another process (e.g. CLI fast-path vs daemon tick)
/// is already delivering to this slot so the second caller can cleanly defer
/// instead of colliding on the tmux pane.
fn try_acquire_deliver_lock(state_dir: &Path, slot_id: &str) -> Result<Option<DeliverLockGuard>> {
    let lock_path = slot_inbox::deliver_lock_path(state_dir, slot_id)?;
    ensure_private_dir(&slot_inbox::inbox_root(state_dir))?;
    if let Some(parent) = lock_path.parent() {
        if !parent.as_os_str().is_empty() {
            ensure_private_dir(parent)?;
        }
    }

    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(&lock_path)?;
    file.set_permissions(Permissions::from_mode(0o600))?;

    let fd = file.as_raw_fd();
    loop {
        // SAFETY: `fd` is a valid open file descriptor for the duration of this call.
        let rc = unsafe { libc::flock(fd, libc::LOCK_EX | libc::LOCK_NB) };
        if rc == 0 {
            return Ok(Some(DeliverLockGuard { file }));
        }
        let err = io::Error::last_os_error();
        if err.kind() == io::ErrorKind::Interrupted {
            continue;
        }
        if err.kind() == io::ErrorKind::WouldBlock {
            return Ok(None);
        }
        return Err(err.into());
    }
}

/// Attempt to deliver a single already-claimed [`SlotMessage`] into `slot` using
/// `ops` (assuming the per-slot delivery lock is held, the 4 safety gates already
/// passed, and `msg` was atomically claimed via `slot_inbox::claim_*`).
/// Persists terminal/retry status transitions atomically.
fn deliver_claimed_message(
    state_dir: &Path,
    slot: &Slot,
    msg: &mut SlotMessage,
    now_ms: i64,
    ops: &dyn SlotPaneOps,
) -> Result<bool> {
    let payload = payload_for_delivery(msg);

    let started = std::time::Instant::now();
    let attempt_res = (|| -> Result<()> {
        ops.send_text(slot, state_dir, &payload)?;
        let settle = if payload.contains('\n')
            || payload.len() >= 200
            || (slot.agent == "agy" && payload.trim_start().starts_with('/'))
        {
            Duration::from_millis(280)
        } else {
            Duration::from_millis(90)
        };
        ops.sleep(settle);

        // Brief readback confirmation so we do not hit Enter on a dropped paste,
        // while recognizing pastes that already submitted so we never retry-paste duplicates.
        let mut confirmed = false;
        let mut already_submitted = false;
        if let Ok(screen) = ops.capture_screen(slot) {
            if screen_shows_already_submitted(&screen, msg, &payload) {
                already_submitted = true;
            } else if screen_confirms_paste(&screen, msg, &payload) {
                confirmed = true;
            } else {
                ops.sleep(Duration::from_millis(260));
                if let Ok(screen2) = ops.capture_screen(slot) {
                    if screen_shows_already_submitted(&screen2, msg, &payload) {
                        already_submitted = true;
                    } else if screen_confirms_paste(&screen2, msg, &payload) {
                        confirmed = true;
                    }
                }
            }
        }

        if already_submitted {
            if moss_core::debug::should_record(moss_core::debug::DebugLevel::Info, "courier") {
                moss_core::debug::DebugEvent::builder(
                    moss_core::debug::DebugLevel::Info,
                    "courier",
                    "paste_already_submitted",
                )
                .trace_id(msg.id.clone())
                .slot_id(slot.slot_id.clone())
                .decision("deliver")
                .emit();
            }
            return Ok(());
        }

        if !confirmed {
            bail!("paste_readback_unconfirmed");
        }

        // Submit with bounded post-Enter verification (up to 3 Enter presses spaced 250ms
        // apart, NEVER re-pasting): modern TUIs (AGY / Claude Code) occasionally swallow
        // the first Enter while exiting bracketed-paste mode on long multi-line payloads.
        const MAX_ENTER_TRIES: u8 = 3;
        for enter_try in 1..=MAX_ENTER_TRIES {
            ops.send_key(slot, "Enter")?;
            ops.sleep(Duration::from_millis(250));
            let Ok(after_enter) = ops.capture_screen(slot) else {
                break;
            };
            if !moss_inbox::input_has_text(&after_enter)
                || screen_shows_already_submitted(&after_enter, msg, &payload)
            {
                break;
            }
            if enter_try < MAX_ENTER_TRIES {
                if moss_core::debug::should_record(moss_core::debug::DebugLevel::Info, "courier") {
                    moss_core::debug::DebugEvent::builder(
                        moss_core::debug::DebugLevel::Info,
                        "courier",
                        "enter_retry",
                    )
                    .trace_id(msg.id.clone())
                    .slot_id(slot.slot_id.clone())
                    .decision("retry")
                    .data(serde_json::json!({ "attempt": enter_try + 1 }))
                    .emit();
                }
            } else if moss_core::debug::should_record(moss_core::debug::DebugLevel::Warn, "courier")
            {
                moss_core::debug::DebugEvent::builder(
                    moss_core::debug::DebugLevel::Warn,
                    "courier",
                    "enter_still_in_box",
                )
                .trace_id(msg.id.clone())
                .slot_id(slot.slot_id.clone())
                .decision("warn")
                .reason("input_box_still_populated_after_3_enters")
                .emit();
            }
        }
        Ok(())
    })();

    match attempt_res {
        Ok(()) => {
            let elapsed_ms = started.elapsed().as_millis() as u64;
            msg.status = SlotMessageStatus::Delivered;
            msg.delivering_since_ms = None;
            msg.delivered_at_ms = Some(now_ms);
            msg.last_error = None;
            slot_inbox::update_message(state_dir, msg)?;
            if moss_core::debug::should_record(moss_core::debug::DebugLevel::Info, "courier") {
                moss_core::debug::DebugEvent::builder(
                    moss_core::debug::DebugLevel::Info,
                    "courier",
                    "delivered",
                )
                .trace_id(msg.id.clone())
                .slot_id(slot.slot_id.clone())
                .decision("deliver")
                .duration_ms(elapsed_ms)
                .emit();
            }
            Ok(true)
        }
        Err(err) => {
            let elapsed_ms = started.elapsed().as_millis() as u64;
            let reason = err.to_string();
            msg.delivering_since_ms = None;
            if msg.attempts >= MAX_ATTEMPTS {
                msg.status = SlotMessageStatus::Failed;
                moss_core::debug::DebugEvent::builder(
                    moss_core::debug::DebugLevel::Error,
                    "courier",
                    "dead_letter",
                )
                .trace_id(msg.id.clone())
                .slot_id(slot.slot_id.clone())
                .decision("fail")
                .reason(reason.clone())
                .duration_ms(elapsed_ms)
                .emit();
            } else {
                msg.status = SlotMessageStatus::Queued;
                msg.next_attempt_at_ms = now_ms.saturating_add(retry_backoff_ms(msg.attempts));
            }
            msg.last_error = Some(reason);
            slot_inbox::update_message(state_dir, msg)?;
            Ok(false)
        }
    }
}

/// Fast-path single-message delivery attempt (used by `cc-moss send` / `interrupt` /
/// `compact` so idle targets receive messages with zero 500ms daemon tick latency).
pub fn try_deliver_one_now(
    state_dir: &Path,
    slot: &Slot,
    msg_id: &str,
    now_ms: i64,
) -> Result<SlotMessage> {
    try_deliver_one_with_ops(state_dir, slot, msg_id, now_ms, &HostSlotPaneOps)
}

/// Testable variant of [`try_deliver_one_now`] with injected [`SlotPaneOps`].
pub fn try_deliver_one_with_ops(
    state_dir: &Path,
    slot: &Slot,
    msg_id: &str,
    now_ms: i64,
    ops: &dyn SlotPaneOps,
) -> Result<SlotMessage> {
    let Some(_deliver_guard) = try_acquire_deliver_lock(state_dir, &slot.slot_id)? else {
        if moss_core::debug::should_record(moss_core::debug::DebugLevel::Debug, "courier") {
            moss_core::debug::DebugEvent::builder(
                moss_core::debug::DebugLevel::Debug,
                "courier",
                "gate_deferred",
            )
            .trace_id(msg_id.to_string())
            .slot_id(slot.slot_id.clone())
            .decision("defer")
            .reason("delivery_in_progress")
            .emit();
        }
        let Some(msg) = slot_inbox::get_message(state_dir, msg_id)? else {
            bail!("message `{msg_id}` not found");
        };
        return Ok(msg);
    };

    let Some(mut msg) = slot_inbox::get_message(state_dir, msg_id)? else {
        bail!("message `{msg_id}` not found");
    };
    if !msg.status.is_pending() {
        return Ok(msg);
    }
    if slot.agent == "agy"
        && moss_core::agy_quota::dispatch_paused(state_dir, &slot.slot_id, now_ms)
    {
        return Ok(msg);
    }
    match evaluate_gates(slot, ops) {
        GateVerdict::FailTargetClosed(reason) => {
            msg.status = SlotMessageStatus::Failed;
            msg.delivering_since_ms = None;
            msg.last_error = Some(reason.to_string());
            slot_inbox::update_message(state_dir, &msg)?;
            Ok(msg)
        }
        GateVerdict::Defer(_) => Ok(msg),
        GateVerdict::Ready => {
            let Some(mut claimed) =
                slot_inbox::claim_message_for_delivery(state_dir, &slot.slot_id, msg_id, now_ms)?
            else {
                return Ok(slot_inbox::get_message(state_dir, msg_id)?.unwrap_or(msg));
            };
            let _ = deliver_claimed_message(state_dir, slot, &mut claimed, now_ms, ops)?;
            Ok(claimed)
        }
    }
}

/// Stateful per-slot courier ticked from the daemon loop every ~500ms.
///
/// Guarantees strict single-message-per-slot-per-tick serialization and zero
/// blocking on unrelated slots.
pub struct SlotCourier {
    state_dir: PathBuf,
    paused_normal_until: HashMap<String, i64>,
}

impl SlotCourier {
    pub fn new(state_dir: PathBuf) -> Self {
        Self {
            state_dir,
            paused_normal_until: HashMap::new(),
        }
    }

    /// Temporarily pause `Normal`-priority messages for `slot_id` until `until_ms`
    /// (allowing `Urgent` / `Interrupt` messages to land first).
    #[allow(dead_code)]
    pub fn pause_normal(&mut self, slot_id: &str, until_ms: i64) {
        self.paused_normal_until
            .insert(slot_id.to_string(), until_ms);
    }

    /// Tick all slots that have pending durable inbox messages using the live
    /// host terminal backend.
    pub fn tick(&mut self, slots: &[Slot], now_ms: i64, log: &dyn Fn(&str)) -> CourierTickReport {
        self.tick_with_ops(slots, now_ms, &HostSlotPaneOps, log)
    }

    /// Testable tick implementation with injectable [`SlotPaneOps`].
    pub fn tick_with_ops(
        &mut self,
        slots: &[Slot],
        now_ms: i64,
        ops: &dyn SlotPaneOps,
        log: &dyn Fn(&str),
    ) -> CourierTickReport {
        let mut report = CourierTickReport::default();

        if let Ok(expired) = slot_inbox::prune_expired(&self.state_dir, now_ms) {
            report.expired = expired;
        }

        // Clean expired pause entries.
        self.paused_normal_until
            .retain(|_, &mut until| until > now_ms);

        let Ok(pending_slots) = slot_inbox::list_slots_with_pending(&self.state_dir) else {
            return report;
        };

        let slot_map: HashMap<&str, &Slot> =
            slots.iter().map(|s| (s.slot_id.as_str(), s)).collect();

        for slot_id in pending_slots {
            let Ok(pending_msgs) = slot_inbox::list_slot_messages(&self.state_dir, &slot_id, false)
            else {
                continue;
            };
            if pending_msgs.is_empty() {
                continue;
            }

            let Some(&slot) = slot_map.get(slot_id.as_str()) else {
                // Slot no longer exists in registry -> fail all queued messages immediately.
                for mut m in pending_msgs {
                    m.status = SlotMessageStatus::Failed;
                    m.delivering_since_ms = None;
                    m.last_error = Some("target_closed".to_string());
                    if slot_inbox::update_message(&self.state_dir, &m).is_ok() {
                        report.failed += 1;
                    }
                }
                continue;
            };

            let _deliver_guard = match try_acquire_deliver_lock(&self.state_dir, &slot_id) {
                Ok(Some(guard)) => guard,
                Ok(None) => {
                    report.deferred += 1;
                    if moss_core::debug::should_record(
                        moss_core::debug::DebugLevel::Debug,
                        "courier",
                    ) {
                        moss_core::debug::DebugEvent::builder(
                            moss_core::debug::DebugLevel::Debug,
                            "courier",
                            "gate_deferred",
                        )
                        .slot_id(slot_id.clone())
                        .decision("defer")
                        .reason("delivery_in_progress")
                        .emit();
                    }
                    continue;
                }
                Err(_) => {
                    report.deferred += 1;
                    continue;
                }
            };

            let normal_paused = self
                .paused_normal_until
                .get(&slot_id)
                .is_some_and(|&until| until > now_ms);

            if slot.agent == "agy"
                && moss_core::agy_quota::dispatch_paused(&self.state_dir, &slot_id, now_ms)
            {
                report.deferred += pending_msgs.len();
                continue;
            }
            match evaluate_gates(slot, ops) {
                GateVerdict::FailTargetClosed(reason) => {
                    for mut m in pending_msgs {
                        m.status = SlotMessageStatus::Failed;
                        m.delivering_since_ms = None;
                        m.last_error = Some(reason.to_string());
                        if slot_inbox::update_message(&self.state_dir, &m).is_ok() {
                            report.failed += 1;
                            moss_core::debug::DebugEvent::builder(
                                moss_core::debug::DebugLevel::Error,
                                "courier",
                                "dead_letter",
                            )
                            .trace_id(m.id.clone())
                            .slot_id(slot_id.clone())
                            .decision("fail")
                            .reason(reason)
                            .emit();
                        }
                    }
                    log(&format!(
                        "slot-courier: marked queued messages failed for closed slot {slot_id} ({reason})"
                    ));
                    continue;
                }
                GateVerdict::Defer(gate_reason) => {
                    report.deferred += 1;
                    if moss_core::debug::should_record(
                        moss_core::debug::DebugLevel::Debug,
                        "courier",
                    ) {
                        moss_core::debug::DebugEvent::builder(
                            moss_core::debug::DebugLevel::Debug,
                            "courier",
                            "gate_deferred",
                        )
                        .slot_id(slot_id.clone())
                        .decision("defer")
                        .reason(gate_reason)
                        .emit();
                    }
                    continue;
                }
                GateVerdict::Ready => {}
            }

            // Atomically claim strictly 1 eligible message (sorted Urgent first, FIFO within tier).
            let Ok(Some(mut candidate)) = slot_inbox::claim_next_deliverable(
                &self.state_dir,
                &slot_id,
                now_ms,
                normal_paused,
            ) else {
                report.deferred += 1;
                continue;
            };

            match deliver_claimed_message(&self.state_dir, slot, &mut candidate, now_ms, ops) {
                Ok(true) => {
                    report.delivered += 1;
                    log(&format!(
                        "slot-courier: delivered {} to {}",
                        candidate.id, slot_id
                    ));
                }
                Ok(false) => {
                    if candidate.status == SlotMessageStatus::Failed {
                        report.failed += 1;
                        log(&format!(
                            "slot-courier: message {} to {} failed permanently: {}",
                            candidate.id,
                            slot_id,
                            candidate.last_error.as_deref().unwrap_or("unknown")
                        ));
                    } else {
                        report.deferred += 1;
                    }
                }
                Err(e) => {
                    report.deferred += 1;
                    log(&format!(
                        "slot-courier: error persisting delivery for {}: {e}",
                        candidate.id
                    ));
                }
            }
        }

        report
    }
}

// ---------------------------------------------------------------- CompactWatchdog

/// Persistent watch record for an in-flight `/compact` command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompactWatch {
    pub slot_id: String,
    pub slot_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_slot_id: Option<String>,
    pub started_at_ms: i64,
    pub timeout_ms: i64,
}

/// Alert emitted when a watched `/compact` turn stays stuck/busy longer than 90s.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompactHungAlert {
    pub slot_id: String,
    pub slot_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_slot_id: Option<String>,
    pub elapsed_ms: i64,
    pub routed_to: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub msg_id: Option<String>,
}

/// Path to `<state>/daemon/compact-watches.json`.
pub fn compact_watches_path(state: &Path) -> PathBuf {
    state.join("daemon").join("compact-watches.json")
}

fn compact_watches_lock(state: &Path) -> PathBuf {
    state.join("daemon").join(".compact-watches.lock")
}

fn load_watches_unlocked(path: &Path) -> Vec<CompactWatch> {
    let Ok(bytes) = read_no_follow(path, MAX_WATCHES_BYTES) else {
        return Vec::new();
    };
    serde_json::from_slice(&bytes).unwrap_or_default()
}

fn save_watches_unlocked(path: &Path, watches: &[CompactWatch]) -> Result<()> {
    let mut bytes = serde_json::to_vec_pretty(watches)?;
    bytes.push(b'\n');
    write_atomic_private(path, &bytes)?;
    Ok(())
}

/// Register (or replace) a 90-second `/compact` watchdog entry for `slot_id`.
pub fn register_compact_watch(
    state: &Path,
    slot_id: &str,
    slot_name: &str,
    parent_slot_id: Option<&str>,
    now_ms: i64,
) -> Result<()> {
    ensure_private_dir(&state.join("daemon"))?;
    let path = compact_watches_path(state);
    with_exclusive_lock(&compact_watches_lock(state), || {
        let mut watches = load_watches_unlocked(&path);
        watches.retain(|w| w.slot_id != slot_id);
        watches.push(CompactWatch {
            slot_id: slot_id.to_string(),
            slot_name: slot_name.to_string(),
            parent_slot_id: parent_slot_id
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
            started_at_ms: now_ms,
            timeout_ms: COMPACT_WATCH_TIMEOUT_MS,
        });
        save_watches_unlocked(&path, &watches)
    })
}

/// Tick all active `/compact` watches against current `slots`:
/// - Clears watches whose slot returned idle/completed (or closed/archived).
/// - If a slot remains stuck/busy past `timeout_ms` (90s), emits a [`CompactHungAlert`]
///   and enqueues an urgent `HookEvent` into the parent's `slot_inbox` (or Moss's
///   durable inbox when parent is `"moss"` / `None`) suggesting `cc-moss team handoff`.
pub fn tick_compact_watches(state: &Path, slots: &[Slot], now_ms: i64) -> Vec<CompactHungAlert> {
    let path = compact_watches_path(state);
    if !path.exists() {
        return Vec::new();
    }
    let slot_map: HashMap<&str, &Slot> = slots.iter().map(|s| (s.slot_id.as_str(), s)).collect();

    let result = with_exclusive_lock(&compact_watches_lock(state), || {
        let watches = load_watches_unlocked(&path);
        if watches.is_empty() {
            return Ok(Vec::new());
        }

        let mut remaining = Vec::with_capacity(watches.len());
        let mut alerts = Vec::new();
        let mut changed = false;

        for w in watches {
            let elapsed_ms = now_ms.saturating_sub(w.started_at_ms);
            let Some(&slot) = slot_map.get(w.slot_id.as_str()) else {
                // Slot vanished -> stop watching.
                changed = true;
                continue;
            };
            if slot.is_archived() || slot.status == Status::Closed {
                changed = true;
                continue;
            }

            let is_stuck_or_busy =
                slot.busy || slot.attention.is_some() || slot.status == Status::Interrupted;

            if !is_stuck_or_busy && elapsed_ms >= COMPACT_SETTLE_GRACE_MS {
                // Compact finished cleanly and slot returned idle -> clear watch.
                changed = true;
                continue;
            }

            if is_stuck_or_busy && elapsed_ms >= w.timeout_ms {
                let alert = emit_compact_hung_alert(state, &w, elapsed_ms, now_ms);
                alerts.push(alert);
                changed = true;
                continue;
            }

            remaining.push(w);
        }

        if changed {
            let _ = save_watches_unlocked(&path, &remaining);
        }

        Ok(alerts)
    });

    result.unwrap_or_default()
}

fn emit_compact_hung_alert(
    state: &Path,
    watch: &CompactWatch,
    elapsed_ms: i64,
    now_ms: i64,
) -> CompactHungAlert {
    let elapsed_secs = elapsed_ms / 1000;
    let body = format!(
        "CompactHung: session `{}` ({}) has been stuck compacting for {}s (>90s). \
         Consider `cc-moss team handoff {}` or `cc-moss interrupt {}`.",
        watch.slot_name, watch.slot_id, elapsed_secs, watch.slot_name, watch.slot_name
    );

    let parent = watch
        .parent_slot_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let (routed_to, msg_id) = match parent {
        Some(parent_id) if parent_id != MOSS_ROOT_ID => {
            let msg = SlotMessage::new(
                parent_id,
                Some(watch.slot_id.clone()),
                "compact-watchdog",
                SenderRelation::SystemHook,
                SlotMessageKind::HookEvent,
                SlotMessagePriority::Urgent,
                body,
            )
            .with_dedup_key(format!(
                "compact-hung:{}:{}",
                watch.slot_id, watch.started_at_ms
            ));
            let id = slot_inbox::enqueue(state, msg).ok().map(|m| m.id);
            (parent_id.to_string(), id)
        }
        _ => {
            let moss_home = moss_core::moss::home_dir(state);
            let id = moss_inbox::new_id(now_ms);
            let msg = moss_inbox::Message {
                schema: 1,
                id: id.clone(),
                at: rfc3339(now_ms),
                from: "events".to_string(),
                text: body,
                kind: Some(moss_inbox::KIND_CALLBACK.to_string()),
                route_owner_dm: true,
                ..moss_inbox::Message::default()
            };
            let persisted = moss_inbox::put(&moss_home, &msg).ok().map(|_| id);
            (MOSS_ROOT_ID.to_string(), persisted)
        }
    };

    moss_core::debug::DebugEvent::builder(
        moss_core::debug::DebugLevel::Warn,
        "org",
        "compact_hung",
    )
    .slot_id(watch.slot_id.clone())
    .opt_trace_id(msg_id.clone())
    .decision("escalate")
    .reason(format!("stuck_compacting_{elapsed_secs}s"))
    .emit();

    CompactHungAlert {
        slot_id: watch.slot_id.clone(),
        slot_name: watch.slot_name.clone(),
        parent_slot_id: watch.parent_slot_id.clone(),
        elapsed_ms,
        routed_to,
        msg_id,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    use moss_core::event::TmuxLoc;
    use moss_core::host::BackendKind;
    use moss_core::slot::Notes;

    fn make_slot(slot_id: &str, status: Status, busy: bool, attention: Option<&str>) -> Slot {
        Slot {
            slot_id: slot_id.to_string(),
            agent: "claude".to_string(),
            session_id: format!("sess-{slot_id}"),
            session_ids: vec![format!("sess-{slot_id}")],
            name: Some(slot_id.to_string()),
            cwd: "/tmp/work".to_string(),
            pid: Some(4242),
            pid_start: Some("Mon Jan  1 00:00:00 2026".to_string()),
            tmux: Some(TmuxLoc {
                socket: "/tmp/tmux-test".to_string(),
                session_id: Some("$1".to_string()),
                session_name: Some(slot_id.to_string()),
                pane_id: "%1".to_string(),
            }),
            status,
            end_reason: None,
            notes: Notes::default(),
            launch_args: Vec::new(),
            transcript_path: None,
            busy,
            attention: attention.map(str::to_string),
            last_prompt: None,
            restore_started_at_ms: None,
            role: None,
            created_at_ms: 1_000,
            last_active_at_ms: 2_000,
            ended_at_ms: None,
            archived_at_ms: None,
            archived_by: None,
            provider_started: None,
            provider_seen_keys: None,
            osc_state: None,
            osc_updated_at_ms: None,
            backend: BackendKind::Tmux,
            host_handle: None,
            context_usage: None,
            stop_notify_muted: false,
        }
    }

    struct FakeOps {
        alive: bool,
        screen: RefCell<String>,
        sent_texts: RefCell<Vec<String>>,
        sent_keys: RefCell<Vec<String>>,
        echo_on_send: bool,
        swallow_enter: RefCell<u32>,
        auto_submit_working: bool,
        auto_submit_scrollback: bool,
    }

    impl FakeOps {
        fn idle() -> Self {
            Self {
                alive: true,
                screen: RefCell::new("──────────\n❯ \n──────────\n".to_string()),
                sent_texts: RefCell::new(Vec::new()),
                sent_keys: RefCell::new(Vec::new()),
                echo_on_send: true,
                swallow_enter: RefCell::new(0),
                auto_submit_working: false,
                auto_submit_scrollback: false,
            }
        }
    }

    impl SlotPaneOps for FakeOps {
        fn capture_screen(&self, _slot: &Slot) -> Result<String> {
            Ok(self.screen.borrow().clone())
        }

        fn send_text(&self, _slot: &Slot, _state_dir: &Path, text: &str) -> Result<()> {
            self.sent_texts.borrow_mut().push(text.to_string());
            if self.auto_submit_working {
                *self.screen.borrow_mut() = format!(
                    "> {text}\n✢ Working… (esc to interrupt)\n──────────\n❯ \n──────────\n"
                );
            } else if self.auto_submit_scrollback {
                *self.screen.borrow_mut() = format!("> {text}\n──────────\n❯ \n──────────\n");
            } else if self.echo_on_send {
                *self.screen.borrow_mut() = format!("──────────\n❯ {text}\n──────────\n");
            }
            Ok(())
        }

        fn send_key(&self, _slot: &Slot, key: &str) -> Result<()> {
            self.sent_keys.borrow_mut().push(key.to_string());
            if key == "Enter" {
                let mut sw = self.swallow_enter.borrow_mut();
                if *sw > 0 {
                    *sw -= 1;
                } else {
                    *self.screen.borrow_mut() = "──────────\n❯ \n──────────\n".to_string();
                }
            }
            Ok(())
        }

        fn sleep(&self, _dur: Duration) {}

        fn is_alive(&self, _pid: u32, _pid_start: Option<&str>) -> bool {
            self.alive
        }
    }

    #[test]
    fn evaluates_all_four_safety_gates_strictly() {
        let ops = FakeOps::idle();

        // Gate 1: Closed & Archived fail immediately; Interrupted defers.
        let closed = make_slot("s1", Status::Closed, false, None);
        assert_eq!(
            evaluate_gates(&closed, &ops),
            GateVerdict::FailTargetClosed("target_closed")
        );

        let mut archived = make_slot("s1", Status::Running, false, None);
        archived.archived_at_ms = Some(5_000);
        assert_eq!(
            evaluate_gates(&archived, &ops),
            GateVerdict::FailTargetClosed("target_closed")
        );

        let mut dead_ops = FakeOps::idle();
        dead_ops.alive = false;
        let interrupted = make_slot("s1", Status::Running, false, None);
        assert_eq!(
            evaluate_gates(&interrupted, &dead_ops),
            GateVerdict::Defer("target_interrupted")
        );

        // Gate 2: Active Ask/Permission attention modal defers.
        let attn = make_slot("s1", Status::Running, false, Some("permission"));
        assert_eq!(
            evaluate_gates(&attn, &ops),
            GateVerdict::Defer("attention_modal_active")
        );

        // Gate 3: Busy slot defers.
        let busy = make_slot("s1", Status::Running, true, None);
        assert_eq!(
            evaluate_gates(&busy, &ops),
            GateVerdict::Defer("target_busy")
        );

        // Gate 4: Human draft typed in input box defers (never wiped with C-u!).
        let draft_ops = FakeOps::idle();
        *draft_ops.screen.borrow_mut() =
            "──────────\n❯ human typing half a sentence\n──────────\n".to_string();
        let idle_slot = make_slot("s1", Status::Running, false, None);
        assert_eq!(
            evaluate_gates(&idle_slot, &draft_ops),
            GateVerdict::Defer("human_draft_present")
        );

        // All 4 gates pass when running, idle, no modal, empty input box.
        assert_eq!(evaluate_gates(&idle_slot, &ops), GateVerdict::Ready);
    }

    #[test]
    fn courier_delivers_one_message_per_tick_and_fails_closed_slots() {
        let tmp = tempfile::tempdir().unwrap();
        let m1 = slot_inbox::enqueue(
            tmp.path(),
            SlotMessage::new(
                "worker-a",
                Some("leader-a".into()),
                "leader-a",
                SenderRelation::Superior,
                SlotMessageKind::Chat,
                SlotMessagePriority::Normal,
                "first task",
            ),
        )
        .unwrap();
        let m2 = slot_inbox::enqueue(
            tmp.path(),
            SlotMessage::new(
                "worker-a",
                Some("leader-a".into()),
                "leader-a",
                SenderRelation::Superior,
                SlotMessageKind::Interrupt,
                SlotMessagePriority::Urgent,
                "urgent override",
            ),
        )
        .unwrap();
        let m_closed = slot_inbox::enqueue(
            tmp.path(),
            SlotMessage::new(
                "worker-closed",
                Some("leader-a".into()),
                "leader-a",
                SenderRelation::Superior,
                SlotMessageKind::Chat,
                SlotMessagePriority::Normal,
                "never arrives",
            ),
        )
        .unwrap();

        let now = moss_core::slot::now_ms();
        let slots = vec![
            make_slot("worker-a", Status::Running, false, None),
            make_slot("worker-closed", Status::Closed, false, None),
        ];
        let ops = FakeOps::idle();
        let mut courier = SlotCourier::new(tmp.path().to_path_buf());

        // Tick 1: delivers Urgent m2 to worker-a (strictly 1 msg per slot), fails m_closed.
        let r1 = courier.tick_with_ops(&slots, now + 10, &ops, &|_| {});
        assert_eq!(r1.delivered, 1);
        assert_eq!(r1.failed, 1);
        assert_eq!(
            slot_inbox::get_message(tmp.path(), &m2.id)
                .unwrap()
                .unwrap()
                .status,
            SlotMessageStatus::Delivered
        );
        assert_eq!(
            slot_inbox::get_message(tmp.path(), &m1.id)
                .unwrap()
                .unwrap()
                .status,
            SlotMessageStatus::Queued
        );
        assert_eq!(
            slot_inbox::get_message(tmp.path(), &m_closed.id)
                .unwrap()
                .unwrap()
                .last_error
                .as_deref(),
            Some("target_closed")
        );
        assert_eq!(ops.sent_keys.borrow().as_slice(), &["Enter"]);

        // Tick 2: reset fake screen to empty prompt -> delivers m1.
        *ops.screen.borrow_mut() = "──────────\n❯ \n──────────\n".to_string();
        let r2 = courier.tick_with_ops(&slots, now + 600, &ops, &|_| {});
        assert_eq!(r2.delivered, 1);
        assert_eq!(
            slot_inbox::get_message(tmp.path(), &m1.id)
                .unwrap()
                .unwrap()
                .status,
            SlotMessageStatus::Delivered
        );
    }

    #[test]
    fn compact_watchdog_clears_on_idle_and_alerts_parent_after_90s() {
        let tmp = tempfile::tempdir().unwrap();
        let t0 = 1_700_000_000_000i64;

        // Case 1: finishes cleanly after 10s -> watch cleared, no alert.
        register_compact_watch(tmp.path(), "worker-ok", "worker-ok", Some("leader-a"), t0).unwrap();
        let ok_slots = vec![make_slot("worker-ok", Status::Running, false, None)];
        let alerts = tick_compact_watches(tmp.path(), &ok_slots, t0 + 10_000);
        assert!(alerts.is_empty());
        // Still empty past 95s because watch was cleared.
        let busy_later = vec![make_slot("worker-ok", Status::Running, true, None)];
        assert!(tick_compact_watches(tmp.path(), &busy_later, t0 + 95_000).is_empty());

        // Case 2: stays busy past 90s -> emits CompactHungAlert + enqueues Urgent HookEvent to parent.
        register_compact_watch(
            tmp.path(),
            "worker-hung",
            "worker-hung",
            Some("leader-a"),
            t0,
        )
        .unwrap();
        let hung_slots = vec![make_slot("worker-hung", Status::Running, true, None)];
        assert!(tick_compact_watches(tmp.path(), &hung_slots, t0 + 89_000).is_empty());

        let alerts = tick_compact_watches(tmp.path(), &hung_slots, t0 + 91_000);
        assert_eq!(alerts.len(), 1);
        assert_eq!(alerts[0].slot_id, "worker-hung");
        assert_eq!(alerts[0].routed_to, "leader-a");
        let parent_msgs = slot_inbox::list_slot_messages(tmp.path(), "leader-a", false).unwrap();
        assert_eq!(parent_msgs.len(), 1);
        assert_eq!(parent_msgs[0].kind, SlotMessageKind::HookEvent);
        assert_eq!(parent_msgs[0].priority, SlotMessagePriority::Urgent);
        assert!(parent_msgs[0].text.contains("cc-moss team handoff"));

        // Case 3: parent is "moss" -> enqueues into Moss's durable inbox.
        register_compact_watch(tmp.path(), "lead-hung", "lead-hung", Some("moss"), t0).unwrap();
        let moss_child = vec![make_slot("lead-hung", Status::Running, true, None)];
        let alerts = tick_compact_watches(tmp.path(), &moss_child, t0 + 95_000);
        assert_eq!(alerts.len(), 1);
        assert_eq!(alerts[0].routed_to, "moss");
        let moss_waiting = moss_inbox::waiting(&moss_core::moss::home_dir(tmp.path()));
        assert_eq!(moss_waiting.len(), 1);
    }

    #[test]
    fn deliver_lock_defers_concurrent_tick_and_fast_path_without_double_delivery() {
        let tmp = tempfile::tempdir().unwrap();
        let msg = slot_inbox::enqueue(
            tmp.path(),
            SlotMessage::new(
                "worker-lock",
                Some("leader-a".into()),
                "leader-a",
                SenderRelation::Superior,
                SlotMessageKind::Chat,
                SlotMessagePriority::Normal,
                "single delivery only",
            ),
        )
        .unwrap();

        let now = moss_core::slot::now_ms();
        let slot = make_slot("worker-lock", Status::Running, false, None);
        let slots = vec![slot.clone()];
        let ops = FakeOps::idle();
        let mut courier = SlotCourier::new(tmp.path().to_path_buf());

        // Hold the per-slot delivery lock (simulating another process mid-delivery).
        let guard = try_acquire_deliver_lock(tmp.path(), "worker-lock")
            .unwrap()
            .expect("first lock acquisition succeeds");

        let report = courier.tick_with_ops(&slots, now + 10, &ops, &|_| {});
        assert_eq!(report.delivered, 0);
        assert_eq!(report.deferred, 1);
        assert!(ops.sent_texts.borrow().is_empty());

        let fast = try_deliver_one_with_ops(tmp.path(), &slot, &msg.id, now + 10, &ops).unwrap();
        assert_eq!(fast.status, SlotMessageStatus::Queued);
        assert!(ops.sent_texts.borrow().is_empty());

        // Release lock: fast-path delivers once; subsequent tick sees Delivered and sends nothing.
        drop(guard);
        let delivered =
            try_deliver_one_with_ops(tmp.path(), &slot, &msg.id, now + 20, &ops).unwrap();
        assert_eq!(delivered.status, SlotMessageStatus::Delivered);
        assert_eq!(delivered.delivering_since_ms, None);
        assert_eq!(delivered.attempts, 1);
        assert_eq!(ops.sent_texts.borrow().len(), 1);

        let r2 = courier.tick_with_ops(&slots, now + 50, &ops, &|_| {});
        assert_eq!(r2.delivered, 0);
        assert_eq!(ops.sent_texts.borrow().len(), 1);
    }

    #[test]
    fn swallowed_enter_retries_enter_once_without_repasting() {
        let tmp = tempfile::tempdir().unwrap();
        let msg = slot_inbox::enqueue(
            tmp.path(),
            SlotMessage::new(
                "worker-enter",
                Some("leader-a".into()),
                "leader-a",
                SenderRelation::Superior,
                SlotMessageKind::Chat,
                SlotMessagePriority::Normal,
                "line one\nline two",
            ),
        )
        .unwrap();

        let now = moss_core::slot::now_ms();
        let slot = make_slot("worker-enter", Status::Running, false, None);
        let ops = FakeOps::idle();
        *ops.swallow_enter.borrow_mut() = 1;

        let delivered =
            try_deliver_one_with_ops(tmp.path(), &slot, &msg.id, now + 10, &ops).unwrap();
        assert_eq!(delivered.status, SlotMessageStatus::Delivered);
        assert_eq!(ops.sent_texts.borrow().len(), 1);
        assert_eq!(ops.sent_keys.borrow().as_slice(), &["Enter", "Enter"]);
    }

    #[test]
    fn already_submitted_paste_marks_delivered_without_retry() {
        let tmp = tempfile::tempdir().unwrap();
        let now = moss_core::slot::now_ms();

        // Case 1: screen shows `working` right after paste -> Delivered, no Enter, no retry.
        let m_work = slot_inbox::enqueue(
            tmp.path(),
            SlotMessage::new(
                "worker-work",
                Some("leader-a".into()),
                "leader-a",
                SenderRelation::Superior,
                SlotMessageKind::Chat,
                SlotMessagePriority::Normal,
                "first\nsecond",
            ),
        )
        .unwrap();
        let slot_work = make_slot("worker-work", Status::Running, false, None);
        let mut ops_work = FakeOps::idle();
        ops_work.auto_submit_working = true;
        let res_work =
            try_deliver_one_with_ops(tmp.path(), &slot_work, &m_work.id, now + 10, &ops_work)
                .unwrap();
        assert_eq!(res_work.status, SlotMessageStatus::Delivered);
        assert_eq!(ops_work.sent_texts.borrow().len(), 1);
        assert!(ops_work.sent_keys.borrow().is_empty());

        // Case 2: non-input scrollback shows envelope tag above empty prompt -> Delivered, no retry.
        let m_scroll = slot_inbox::enqueue(
            tmp.path(),
            SlotMessage::new(
                "worker-scroll",
                Some("leader-a".into()),
                "leader-a",
                SenderRelation::Superior,
                SlotMessageKind::Chat,
                SlotMessagePriority::Normal,
                "alpha\nbeta",
            ),
        )
        .unwrap();
        let slot_scroll = make_slot("worker-scroll", Status::Running, false, None);
        let mut ops_scroll = FakeOps::idle();
        ops_scroll.auto_submit_scrollback = true;
        let res_scroll = try_deliver_one_with_ops(
            tmp.path(),
            &slot_scroll,
            &m_scroll.id,
            moss_core::slot::now_ms() + 10,
            &ops_scroll,
        )
        .unwrap();
        assert_eq!(res_scroll.status, SlotMessageStatus::Delivered);
        assert_eq!(ops_scroll.sent_texts.borrow().len(), 1);
        assert!(ops_scroll.sent_keys.borrow().is_empty());
    }

    #[test]
    fn input_still_populated_blocks_false_already_submitted_and_confirms_scrolled_multiline_paste()
    {
        let msg = SlotMessage::new(
            "worker-scroll-clip",
            Some("leader-a".into()),
            "leader-a",
            SenderRelation::Superior,
            SlotMessageKind::Chat,
            SlotMessagePriority::Normal,
            "line 1 header\nline 2 middle\nline 3 tail that scrolled out of viewport",
        );
        let payload = payload_for_delivery(&msg);
        let tag = slot_inbox::envelope_tag(&msg);

        // Even if a transient working spinner appears above the input box, a populated
        // input box MUST NOT be treated as already submitted!
        let screen_working_with_unsubmitted_box = format!(
            "✢ Working… (esc to interrupt)\n──────────\n> {tag}\n  line 1 header\n──────────\n"
        );
        assert!(
            !screen_shows_already_submitted(&screen_working_with_unsubmitted_box, &msg, &payload),
            "populated input box must never short-circuit as already_submitted"
        );
        // Clipped multi-line paste (tail scrolled out of view) still confirms via envelope tag / input_has_text.
        assert!(
            screen_confirms_paste(&screen_working_with_unsubmitted_box, &msg, &payload),
            "clipped multi-line paste must confirm so Enter is pressed instead of abandoning draft"
        );
    }
}
