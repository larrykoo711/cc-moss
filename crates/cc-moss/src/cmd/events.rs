//! `cc-moss events`: what just happened to the sessions, in order.
//!
//! Cheap and strictly read-only on purpose: it reads the event table without
//! touching `registry.changed` (no reconcile, no process checks), and with
//! `--follow` streams new events live via `PathWatcher`.

use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use moss_core::registry::{Registry, SessionEvent, CHANGED_FILE};
use moss_core::slot::rfc3339;
use moss_core::store_dir;
use moss_core::watch::{PathWatcher, WatchEvent};
use serde_json::{json, Value};

pub const JSON_SCHEMA: u32 = 1;

const FOLLOW_FALLBACK_TICK: Duration = Duration::from_secs(1);

pub struct EventsArgs {
    pub since: Option<i64>,
    pub limit: usize,
    pub json: bool,
    pub follow: bool,
    pub slot: Option<String>,
}

pub fn run(args: EventsArgs) -> Result<()> {
    if super::moss::is_worker_context() || super::moss::is_subtask_context() {
        anyhow::bail!("channel workers and subtasks cannot run `cc-moss events`");
    }

    let path = store_dir::registry_path();
    let slot_id = resolve_slot_filter(&path, args.slot.as_deref())?;

    if args.follow {
        return run_follow(&path, args, slot_id.as_deref());
    }

    let (events, last_seq) = if path.exists() {
        let registry = Registry::open_read_only(&path)?;
        let events = registry.events_filtered(args.since, slot_id.as_deref(), args.limit)?;
        // Where to continue from: the last event returned. With none, the
        // cursor never moves back: not behind the caller, not behind events
        // that were handed out and pruned since.
        let last = match events.last() {
            Some(e) => e.seq,
            None => args.since.unwrap_or(0).max(registry.last_event_seq()?),
        };
        (events, last)
    } else {
        (Vec::new(), args.since.unwrap_or(0).max(0))
    };

    let mut out = std::io::stdout().lock();
    if args.json {
        let events: Vec<Value> = events.iter().map(to_json).collect();
        let text = serde_json::to_string_pretty(&json!({
            "schema": JSON_SCHEMA,
            "events": events,
            "last_seq": last_seq,
        }))?;
        return write_line_or_broken_pipe(&mut out, &text);
    }
    if events.is_empty() {
        write_line_or_broken_pipe(&mut out, tr!("No events yet.", "还没有事件。"))?;
    }
    for e in &events {
        let line = format_plain(e);
        write_line_or_broken_pipe(&mut out, &line)?;
    }
    Ok(())
}

fn resolve_slot_filter(db_path: &Path, target: Option<&str>) -> Result<Option<String>> {
    let Some(target) = target else {
        return Ok(None);
    };
    if !db_path.exists() {
        super::resolve(&[], target)?;
        unreachable!("resolve on empty slice always returns Err");
    }
    let registry = Registry::open_read_only(db_path)?;
    let slots = registry.slots()?;
    let slot = super::resolve(&slots, target)?;
    Ok(Some(slot.slot_id.clone()))
}

fn run_follow(db_path: &Path, args: EventsArgs, slot_id: Option<&str>) -> Result<()> {
    let stop = Arc::new(AtomicBool::new(false));
    for sig in [signal_hook::consts::SIGINT, signal_hook::consts::SIGTERM] {
        let _ = signal_hook::flag::register(sig, Arc::clone(&stop));
    }

    let state_dir = store_dir::state_dir();
    let changed_path = state_dir.join(CHANGED_FILE);
    // Register the watcher BEFORE inspecting the initial cursor / backlog so no
    // event written concurrently with startup can slip between read and sleep.
    let mut watcher = PathWatcher::new(&[changed_path]);

    let mut cursor = match args.since {
        Some(since) => since.max(0),
        None => {
            if db_path.exists() {
                Registry::open_read_only(db_path)?.last_event_seq()?
            } else {
                0
            }
        }
    };

    let batch_limit = args.limit.max(1);

    loop {
        if stop.load(Ordering::Relaxed) || stdout_pipe_closed() {
            return Ok(());
        }

        if db_path.exists() {
            let registry = Registry::open_read_only(db_path)?;
            loop {
                if stop.load(Ordering::Relaxed) {
                    return Ok(());
                }
                let batch = registry.events_filtered(Some(cursor), slot_id, batch_limit)?;
                if batch.is_empty() {
                    break;
                }
                let count = batch.len();
                for e in &batch {
                    cursor = cursor.max(e.seq);
                    if !emit_follow_line(e, args.json)? {
                        return Ok(());
                    }
                }
                if count < batch_limit {
                    break;
                }
            }
        }

        if stop.load(Ordering::Relaxed) || stdout_pipe_closed() {
            return Ok(());
        }

        match watcher.wait_timeout(FOLLOW_FALLBACK_TICK, Some(&stop)) {
            WatchEvent::Interrupted => return Ok(()),
            WatchEvent::Changed | WatchEvent::Timeout => {}
        }
    }
}

/// Emit one follow line and flush immediately. Returns `Ok(false)` on `BrokenPipe`.
fn emit_follow_line(e: &SessionEvent, as_json: bool) -> Result<bool> {
    let line = if as_json {
        serde_json::to_string(&to_follow_json(e))?
    } else {
        format_plain(e)
    };
    let mut out = std::io::stdout().lock();
    if let Err(err) = writeln!(out, "{line}") {
        if err.kind() == std::io::ErrorKind::BrokenPipe {
            return Ok(false);
        }
        return Err(err.into());
    }
    if let Err(err) = out.flush() {
        if err.kind() == std::io::ErrorKind::BrokenPipe {
            return Ok(false);
        }
        return Err(err.into());
    }
    Ok(true)
}

fn write_line_or_broken_pipe(out: &mut impl Write, line: &str) -> Result<()> {
    if let Err(err) = writeln!(out, "{line}") {
        if err.kind() == std::io::ErrorKind::BrokenPipe {
            return Ok(());
        }
        return Err(err.into());
    }
    Ok(())
}

/// Detect a closed downstream pipe on stdout without writing bytes so
/// `cc-moss events --follow | head -n 1` exits cleanly even when idle.
fn stdout_pipe_closed() -> bool {
    let mut pfd = libc::pollfd {
        fd: libc::STDOUT_FILENO,
        events: 0,
        revents: 0,
    };
    // SAFETY: `&mut pfd` points to 1 initialized `pollfd` struct; timeout 0 is non-blocking.
    let rc = unsafe { libc::poll(&mut pfd, 1, 0) };
    rc > 0 && (pfd.revents & (libc::POLLERR | libc::POLLHUP)) != 0
}

fn format_plain(e: &SessionEvent) -> String {
    format!(
        "{:>6}  {}  {:<12} {}",
        e.seq,
        rfc3339(e.at_ms),
        e.kind,
        e.name.as_deref().unwrap_or(&e.slot_id)
    )
}

fn to_json(e: &SessionEvent) -> Value {
    json!({
        "seq": e.seq,
        "slot_id": e.slot_id,
        "name": e.name,
        "kind": e.kind,
        "detail": e.detail,
        "at": rfc3339(e.at_ms),
    })
}

fn to_follow_json(e: &SessionEvent) -> Value {
    json!({
        "schema": JSON_SCHEMA,
        "seq": e.seq,
        "slot_id": e.slot_id,
        "name": e.name,
        "kind": e.kind,
        "detail": e.detail,
        "at": rfc3339(e.at_ms),
    })
}
