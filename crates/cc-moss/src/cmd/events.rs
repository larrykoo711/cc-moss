//! `cc-moss events`: what just happened to the sessions, in order.
//!
//! Cheap and strictly read-only on purpose: it reads the event table without
//! touching `registry.changed` (no reconcile, no process checks), and with
//! `--follow` streams new events live via `PathWatcher`.

use std::io::Write;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use anyhow::Result;
use moss_core::registry::{Registry, SessionEvent, CHANGED_FILE};
use moss_core::slot::rfc3339;
use moss_core::store_dir;
use moss_core::watch::{PathWatcher, WatchEvent};
use serde_json::{json, Value};

pub const JSON_SCHEMA: u32 = 1;

const FOLLOW_FALLBACK_TICK: Duration = Duration::from_secs(1);
const SAFETY_RECHECK_INTERVAL: Duration = Duration::from_secs(15);
const NOISY_WAKE_DEBOUNCE: Duration = Duration::from_millis(120);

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
    let mut watcher = PathWatcher::new(std::slice::from_ref(&changed_path));

    let mut cached_reg: Option<(Option<(u64, u64)>, Registry)> = None;
    let mut cursor = match args.since {
        Some(since) => since.max(0),
        None => {
            if let Some(reg) = open_cached_registry(&mut cached_reg, db_path)? {
                reg.last_event_seq()?
            } else {
                0
            }
        }
    };

    let batch_limit = args.limit.max(1);
    let mut last_fp: Option<DbWatchFingerprint> = None;
    let mut last_query_at = Instant::now() - SAFETY_RECHECK_INTERVAL;

    loop {
        if stop.load(Ordering::Relaxed) || stdout_pipe_closed() {
            return Ok(());
        }

        let cur_fp = db_watch_fingerprint(&changed_path, db_path);
        let should_query =
            last_fp.as_ref() != Some(&cur_fp) || last_query_at.elapsed() >= SAFETY_RECHECK_INTERVAL;

        if should_query {
            last_fp = Some(cur_fp);
            last_query_at = Instant::now();
            if let Some(registry) = open_cached_registry(&mut cached_reg, db_path)? {
                loop {
                    if stop.load(Ordering::Relaxed) {
                        return Ok(());
                    }
                    let batch = match registry.events_filtered(Some(cursor), slot_id, batch_limit) {
                        Ok(b) => b,
                        Err(_) => {
                            // DB may have been atomically replaced; drop cached handle so next
                            // iteration reopens cleanly.
                            cached_reg = None;
                            break;
                        }
                    };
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
        }

        if stop.load(Ordering::Relaxed) || stdout_pipe_closed() {
            return Ok(());
        }

        match watcher.wait_timeout(FOLLOW_FALLBACK_TICK, Some(&stop)) {
            WatchEvent::Interrupted => return Ok(()),
            WatchEvent::Changed => {
                // PathWatcher watches the parent state dir, which also receives unrelated
                // daemon files (`request-scan.json`, `adopt.stamp`, etc.). If none of our
                // DB/changed files actually moved, debounce briefly to avoid busy-waking.
                let after_fp = db_watch_fingerprint(&changed_path, db_path);
                if last_fp.as_ref() == Some(&after_fp) {
                    std::thread::sleep(NOISY_WAKE_DEBOUNCE);
                }
            }
            WatchEvent::Timeout => {}
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct FileStamp {
    dev: u64,
    ino: u64,
    len: u64,
    mtime: Option<SystemTime>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct DbWatchFingerprint {
    changed: Option<FileStamp>,
    db: Option<FileStamp>,
    wal: Option<FileStamp>,
}

fn file_stamp(path: &Path) -> Option<FileStamp> {
    let meta = std::fs::metadata(path).ok()?;
    Some(FileStamp {
        dev: meta.dev(),
        ino: meta.ino(),
        len: meta.len(),
        mtime: meta.modified().ok(),
    })
}

fn wal_path_for(db_path: &Path) -> PathBuf {
    let mut os = db_path.as_os_str().to_os_string();
    os.push("-wal");
    PathBuf::from(os)
}

fn db_watch_fingerprint(changed_path: &Path, db_path: &Path) -> DbWatchFingerprint {
    DbWatchFingerprint {
        changed: file_stamp(changed_path),
        db: file_stamp(db_path),
        wal: file_stamp(&wal_path_for(db_path)),
    }
}

fn open_cached_registry<'a>(
    cache: &'a mut Option<(Option<(u64, u64)>, Registry)>,
    db_path: &Path,
) -> Result<Option<&'a Registry>> {
    let Some(meta) = std::fs::metadata(db_path).ok() else {
        *cache = None;
        return Ok(None);
    };
    let dev_ino = Some((meta.dev(), meta.ino()));
    let needs_open = match cache {
        Some((cached_id, _)) => *cached_id != dev_ino,
        None => true,
    };
    if needs_open {
        let reg = Registry::open_read_only(db_path)?;
        *cache = Some((dev_ino, reg));
    }
    Ok(cache.as_ref().map(|(_, r)| r))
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
/// `cc-moss events --follow | head -n 1` and GUI-owned `events --follow`
/// streams exit cleanly even when idle.
///
/// NOTE (macOS): `poll(2)` on the write end of a pipe with `events = 0` returns
/// `0` on XNU even after the read end closes. Passing `libc::POLLOUT` makes
/// macOS (and Linux) report `POLLHUP`/`POLLERR` immediately on closed pipes
/// while returning only `POLLOUT` on live pipes.
fn stdout_pipe_closed() -> bool {
    fd_write_pipe_closed(libc::STDOUT_FILENO)
}

fn fd_write_pipe_closed(fd: libc::c_int) -> bool {
    let mut pfd = libc::pollfd {
        fd,
        events: libc::POLLOUT,
        revents: 0,
    };
    // SAFETY: `&mut pfd` points to 1 initialized `pollfd` struct; timeout 0 is non-blocking.
    let rc = unsafe { libc::poll(&mut pfd, 1, 0) };
    rc > 0 && (pfd.revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL)) != 0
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fd_write_pipe_closed_detects_closed_read_end_on_unix() {
        let mut fds = [0 as libc::c_int; 2];
        // SAFETY: `fds` points to a 2-element `c_int` array for `pipe(2)`.
        assert_eq!(unsafe { libc::pipe(fds.as_mut_ptr()) }, 0);
        let read_fd = fds[0];
        let write_fd = fds[1];

        // While the read end is open, write-end pipe must report open (false).
        assert!(
            !fd_write_pipe_closed(write_fd),
            "open write pipe must not be reported as closed"
        );

        // Once the read end closes, write-end pipe must immediately report closed (true)
        // on both macOS (requires POLLOUT) and Linux.
        // SAFETY: `read_fd` is a valid open descriptor returned by `pipe(2)`.
        unsafe { libc::close(read_fd) };
        assert!(
            fd_write_pipe_closed(write_fd),
            "write pipe must report closed once read end closes"
        );

        // SAFETY: `write_fd` is a valid open descriptor returned by `pipe(2)`.
        unsafe { libc::close(write_fd) };
    }
}
