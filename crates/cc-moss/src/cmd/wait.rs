//! `cc-moss wait`: block until a session reaches idle, stopped, attention, or any of them.
//!
//! Always opens the registry read-only so waiting never touches `registry.changed`,
//! and registers its filesystem watcher before the initial state check to close
//! check-then-wait races.

use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Result};
use clap::ValueEnum;
use moss_core::registry::{Registry, CHANGED_FILE};
use moss_core::slot::{Slot, Status};
use moss_core::store_dir;
use moss_core::watch::{PathWatcher, WatchEvent};
use serde_json::json;

pub const JSON_SCHEMA: u32 = 1;
pub const TIMEOUT_EXIT_CODE: u8 = 124;

/// Fallback tick so silent process exits (no hook) and missed filesystem events
/// are still noticed within 1 second.
const FALLBACK_TICK: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum WaitUntil {
    Idle,
    Stopped,
    Attention,
    Any,
}

impl WaitUntil {
    pub fn as_str(self) -> &'static str {
        match self {
            WaitUntil::Idle => "idle",
            WaitUntil::Stopped => "stopped",
            WaitUntil::Attention => "attention",
            WaitUntil::Any => "any",
        }
    }
}

pub struct WaitArgs {
    pub target: String,
    pub until: WaitUntil,
    pub timeout: Option<String>,
    pub json: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaitOutcome {
    Matched,
    TimedOut,
}

/// Parse a CLI duration string (`ms`, `s`, `m`, `h`, or bare non-negative integer seconds).
pub fn parse_duration(raw: &str) -> Result<Duration> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        bail!("invalid duration `{raw}`: expected e.g. 500ms, 30s, 2m, 1h, or 60");
    }

    let (digits, unit) = if let Some(d) = trimmed.strip_suffix("ms") {
        (d, "ms")
    } else if let Some(d) = trimmed.strip_suffix('s') {
        (d, "s")
    } else if let Some(d) = trimmed.strip_suffix('m') {
        (d, "m")
    } else if let Some(d) = trimmed.strip_suffix('h') {
        (d, "h")
    } else {
        (trimmed, "")
    };

    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        bail!("invalid duration `{raw}`: expected e.g. 500ms, 30s, 2m, 1h, or 60");
    }

    let value: u64 = digits
        .parse()
        .map_err(|_| anyhow!("duration `{raw}` overflows supported range"))?;

    match unit {
        "ms" => Ok(Duration::from_millis(value)),
        "s" | "" => Ok(Duration::from_secs(value)),
        "m" => value
            .checked_mul(60)
            .map(Duration::from_secs)
            .ok_or_else(|| anyhow!("duration `{raw}` overflows supported range")),
        "h" => value
            .checked_mul(3600)
            .map(Duration::from_secs)
            .ok_or_else(|| anyhow!("duration `{raw}` overflows supported range")),
        _ => bail!("invalid duration `{raw}`: unknown unit `{unit}`"),
    }
}

/// Combine hook/transcript `in_turn` with protocol-first `activity` so a fresh
/// OSC 7501 `working` signal keeps the slot in-turn while a fresh OSC 7501
/// `idle`/`done` signal (e.g. overriding a stale `Hook::Working` > 120s)
/// immediately clears `in_turn`.
fn effective_in_turn(
    status: Status,
    in_turn: bool,
    activity: moss_core::status::ResolvedActivity,
) -> bool {
    if status == Status::Running && activity.source == moss_core::status::StatusSource::Osc7501 {
        match activity.state {
            moss_core::status::ActivityState::Working => return true,
            moss_core::status::ActivityState::Idle | moss_core::status::ActivityState::Done => {
                return false;
            }
            _ => {}
        }
    }
    in_turn
}

/// Pure condition evaluator for `cc-moss wait --until`.
///
/// Returns `Some(matched_reason)` (`"idle" | "stopped" | "attention"`) when
/// the condition is satisfied, or `None` when the session is still working.
pub fn evaluate_condition(
    until: WaitUntil,
    status: Status,
    in_turn: bool,
    attention: Option<&str>,
) -> Option<&'static str> {
    let is_stopped = matches!(status, Status::Closed | Status::Interrupted);
    let is_attention = status == Status::Running && attention.is_some();
    let is_idle = status == Status::Running && !in_turn && attention.is_none();

    match until {
        WaitUntil::Idle => is_idle.then_some("idle"),
        WaitUntil::Stopped => is_stopped.then_some("stopped"),
        WaitUntil::Attention => is_attention.then_some("attention"),
        WaitUntil::Any => {
            if is_stopped {
                Some("stopped")
            } else if is_attention {
                Some("attention")
            } else if is_idle {
                Some("idle")
            } else {
                None
            }
        }
    }
}

pub fn run(args: WaitArgs) -> Result<WaitOutcome> {
    if super::moss::is_worker_context() || super::moss::is_subtask_context() {
        bail!("channel workers and subtasks cannot run `cc-moss wait`");
    }

    let timeout = args.timeout.as_deref().map(parse_duration).transpose()?;
    let started = Instant::now();
    let deadline = match timeout {
        Some(dur) => Some(
            started
                .checked_add(dur)
                .ok_or_else(|| anyhow!("timeout duration is too large"))?,
        ),
        None => None,
    };

    let db_path = store_dir::registry_path();
    if !db_path.exists() {
        bail!(tr!(
            format!("no session registry yet; cannot find `{}`", args.target),
            format!("还没有会话记录，找不到 `{}`", args.target)
        ));
    }

    let (slot_id, initial_transcript) = {
        let registry = Registry::open_read_only(&db_path)?;
        let slots = registry.slots()?;
        let slot = super::resolve(&slots, &args.target)?;
        (slot.slot_id.clone(), slot.transcript_path.clone())
    };

    let stop = Arc::new(AtomicBool::new(false));
    for sig in [signal_hook::consts::SIGINT, signal_hook::consts::SIGTERM] {
        let _ = signal_hook::flag::register(sig, Arc::clone(&stop));
    }

    // Register filesystem watches BEFORE the first state check so any change
    // occurring concurrently with our read is captured without a race window.
    let state_dir = store_dir::state_dir();
    let mut watch_paths = vec![state_dir.join(CHANGED_FILE)];
    maybe_push_transcript(&mut watch_paths, initial_transcript.as_deref());
    let mut watcher = PathWatcher::new(&watch_paths);

    loop {
        if stop.load(Ordering::Relaxed) {
            bail!(tr!("wait interrupted by signal", "等待被信号中断"));
        }

        let slot = {
            let registry = Registry::open_read_only(&db_path)?;
            registry
                .slots()?
                .into_iter()
                .find(|s| s.slot_id == slot_id)
                .ok_or_else(|| {
                    anyhow!(tr!(
                        format!("session `{}` is no longer in the registry", args.target),
                        format!("会话 `{}` 已不在记录中", args.target)
                    ))
                })?
        };

        if maybe_push_transcript(&mut watch_paths, slot.transcript_path.as_deref()) {
            watcher = PathWatcher::new(&watch_paths);
            continue;
        }

        let status = crate::reconcile::slot_effective_status(&slot);
        let in_turn = super::provider::in_turn(&slot);
        let activity =
            crate::reconcile::resolve_slot_activity(&slot, status, moss_core::slot::now_ms());
        let attention = slot
            .attention
            .as_deref()
            .filter(|_| status == Status::Running)
            .or_else(|| match activity.state {
                moss_core::status::ActivityState::Blocked(reason) if status == Status::Running => {
                    Some(reason.as_str())
                }
                _ => None,
            });
        let effective_in_turn = effective_in_turn(status, in_turn, activity);

        if let Some(reason) = evaluate_condition(args.until, status, effective_in_turn, attention) {
            let elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
            emit_result(
                args.json,
                true,
                false,
                args.until,
                Some(reason),
                elapsed_ms,
                &slot,
                status,
                effective_in_turn,
                attention,
                activity,
            )?;
            return Ok(WaitOutcome::Matched);
        }

        let wait_for = match deadline {
            Some(dl) => {
                let now = Instant::now();
                if now >= dl {
                    let elapsed_ms =
                        u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
                    emit_result(
                        args.json,
                        false,
                        true,
                        args.until,
                        None,
                        elapsed_ms,
                        &slot,
                        status,
                        effective_in_turn,
                        attention,
                        activity,
                    )?;
                    return Ok(WaitOutcome::TimedOut);
                }
                dl.saturating_duration_since(now).min(FALLBACK_TICK)
            }
            None => FALLBACK_TICK,
        };

        match watcher.wait_timeout(wait_for, Some(&stop)) {
            WatchEvent::Interrupted => bail!(tr!("wait interrupted by signal", "等待被信号中断")),
            WatchEvent::Changed | WatchEvent::Timeout => {}
        }
    }
}

fn maybe_push_transcript(watch_paths: &mut Vec<PathBuf>, transcript: Option<&str>) -> bool {
    let Some(raw) = transcript else {
        return false;
    };
    let path = PathBuf::from(raw);
    if watch_paths.contains(&path) {
        return false;
    }
    if path.parent().is_some_and(|p| p.exists()) {
        watch_paths.push(path);
        return true;
    }
    false
}

#[allow(clippy::too_many_arguments)]
fn emit_result(
    as_json: bool,
    matched: bool,
    timed_out: bool,
    until: WaitUntil,
    matched_reason: Option<&'static str>,
    elapsed_ms: u64,
    slot: &Slot,
    status: Status,
    in_turn: bool,
    attention: Option<&str>,
    activity: moss_core::status::ResolvedActivity,
) -> Result<()> {
    if as_json {
        let payload = json!({
            "schema": JSON_SCHEMA,
            "matched": matched,
            "timed_out": timed_out,
            "until": until.as_str(),
            "matched_reason": matched_reason,
            "elapsed_ms": elapsed_ms,
            "slot_id": slot.slot_id,
            "name": slot.name,
            "status": status.as_str(),
            "busy": slot.busy,
            "in_turn": in_turn,
            "attention": attention,
            "activity": activity,
        });
        let mut out = std::io::stdout().lock();
        if let Err(e) = writeln!(out, "{}", serde_json::to_string_pretty(&payload)?) {
            if e.kind() == std::io::ErrorKind::BrokenPipe {
                return Ok(());
            }
            return Err(e.into());
        }
        if let Err(e) = out.flush() {
            if e.kind() == std::io::ErrorKind::BrokenPipe {
                return Ok(());
            }
            return Err(e.into());
        }
        return Ok(());
    }

    let label = slot.name.as_deref().unwrap_or(&slot.slot_id);
    if matched {
        let reason = matched_reason.unwrap_or(until.as_str());
        let mut out = std::io::stdout().lock();
        let line = tr!(
            format!("{label}: {reason} ({elapsed_ms}ms)"),
            format!("{label} 已进入 {reason} 状态（{elapsed_ms}ms）")
        );
        if let Err(e) = writeln!(out, "{line}") {
            if e.kind() == std::io::ErrorKind::BrokenPipe {
                return Ok(());
            }
            return Err(e.into());
        }
    } else {
        eprintln!(
            "{}",
            tr!(
                format!(
                    "timed out waiting for `{label}` to reach {} ({elapsed_ms}ms)",
                    until.as_str()
                ),
                format!(
                    "等待 `{label}` 进入 {} 状态超时（{elapsed_ms}ms）",
                    until.as_str()
                )
            )
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_duration_valid_and_invalid_cases() {
        assert_eq!(parse_duration("0").unwrap(), Duration::ZERO);
        assert_eq!(parse_duration("0s").unwrap(), Duration::ZERO);
        assert_eq!(parse_duration("0ms").unwrap(), Duration::ZERO);
        assert_eq!(parse_duration("500ms").unwrap(), Duration::from_millis(500));
        assert_eq!(parse_duration("30s").unwrap(), Duration::from_secs(30));
        assert_eq!(parse_duration("2m").unwrap(), Duration::from_secs(120));
        assert_eq!(parse_duration("1h").unwrap(), Duration::from_secs(3600));
        assert_eq!(parse_duration("60").unwrap(), Duration::from_secs(60));
        assert_eq!(parse_duration(" 15s ").unwrap(), Duration::from_secs(15));

        for invalid in [
            "",
            "   ",
            "-1s",
            "-5",
            "+5s",
            "abc",
            "10x",
            "10d",
            "s",
            "ms",
            "1.5s",
            "10 s",
            "999999999999999999999999s",
            "18446744073709551615h",
            "18446744073709551615m",
        ] {
            assert!(
                parse_duration(invalid).is_err(),
                "expected `{invalid}` to be rejected"
            );
        }
    }

    #[test]
    fn evaluate_condition_matrix() {
        // Running + idle (in_turn=false, attention=None)
        assert_eq!(
            evaluate_condition(WaitUntil::Idle, Status::Running, false, None),
            Some("idle")
        );
        assert_eq!(
            evaluate_condition(WaitUntil::Stopped, Status::Running, false, None),
            None
        );
        assert_eq!(
            evaluate_condition(WaitUntil::Attention, Status::Running, false, None),
            None
        );
        assert_eq!(
            evaluate_condition(WaitUntil::Any, Status::Running, false, None),
            Some("idle")
        );

        // Running + working (in_turn=true, attention=None)
        assert_eq!(
            evaluate_condition(WaitUntil::Idle, Status::Running, true, None),
            None
        );
        assert_eq!(
            evaluate_condition(WaitUntil::Stopped, Status::Running, true, None),
            None
        );
        assert_eq!(
            evaluate_condition(WaitUntil::Attention, Status::Running, true, None),
            None
        );
        assert_eq!(
            evaluate_condition(WaitUntil::Any, Status::Running, true, None),
            None
        );

        // Running + attention=Some (even if in_turn=false, MUST NOT count as idle!)
        for in_turn in [false, true] {
            assert_eq!(
                evaluate_condition(
                    WaitUntil::Idle,
                    Status::Running,
                    in_turn,
                    Some("permission")
                ),
                None
            );
            assert_eq!(
                evaluate_condition(
                    WaitUntil::Stopped,
                    Status::Running,
                    in_turn,
                    Some("permission")
                ),
                None
            );
            assert_eq!(
                evaluate_condition(
                    WaitUntil::Attention,
                    Status::Running,
                    in_turn,
                    Some("permission")
                ),
                Some("attention")
            );
            assert_eq!(
                evaluate_condition(WaitUntil::Any, Status::Running, in_turn, Some("permission")),
                Some("attention")
            );
        }

        // Stopped states (Closed & Interrupted): never idle or attention; `any` reports "stopped".
        for status in [Status::Interrupted, Status::Closed] {
            for in_turn in [false, true] {
                for attn in [None, Some("permission")] {
                    assert_eq!(
                        evaluate_condition(WaitUntil::Idle, status, in_turn, attn),
                        None
                    );
                    assert_eq!(
                        evaluate_condition(WaitUntil::Attention, status, in_turn, attn),
                        None
                    );
                    assert_eq!(
                        evaluate_condition(WaitUntil::Stopped, status, in_turn, attn),
                        Some("stopped")
                    );
                    assert_eq!(
                        evaluate_condition(WaitUntil::Any, status, in_turn, attn),
                        Some("stopped")
                    );
                }
            }
        }
    }

    #[test]
    fn effective_in_turn_clears_stale_hook_working_on_fresh_osc7501_idle_or_done() {
        use moss_core::status::{ActivityState, ResolvedActivity, StatusSource};

        let osc_idle = ResolvedActivity {
            state: ActivityState::Idle,
            source: StatusSource::Osc7501,
        };
        let osc_done = ResolvedActivity {
            state: ActivityState::Done,
            source: StatusSource::Osc7501,
        };
        let osc_working = ResolvedActivity {
            state: ActivityState::Working,
            source: StatusSource::Osc7501,
        };
        let hook_working = ResolvedActivity {
            state: ActivityState::Working,
            source: StatusSource::Hook,
        };

        // Stale Hook::Working (in_turn = true) overridden by fresh Osc7501 Idle/Done -> idle matches immediately.
        assert!(!effective_in_turn(Status::Running, true, osc_idle));
        assert_eq!(
            evaluate_condition(
                WaitUntil::Idle,
                Status::Running,
                effective_in_turn(Status::Running, true, osc_idle),
                None
            ),
            Some("idle")
        );
        assert!(!effective_in_turn(Status::Running, true, osc_done));
        assert_eq!(
            evaluate_condition(
                WaitUntil::Idle,
                Status::Running,
                effective_in_turn(Status::Running, true, osc_done),
                None
            ),
            Some("idle")
        );

        // Fresh Osc7501 Working forces in_turn = true even if hook in_turn = false.
        assert!(effective_in_turn(Status::Running, false, osc_working));
        assert_eq!(
            evaluate_condition(
                WaitUntil::Idle,
                Status::Running,
                effective_in_turn(Status::Running, false, osc_working),
                None
            ),
            None
        );

        // Hook Working preserves in_turn = true.
        assert!(effective_in_turn(Status::Running, true, hook_working));
    }
}
