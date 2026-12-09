//! Atomic `restart-sentinel.json` handoff and sliding-window crash-loop
//! debounce for safe Moss self-restart and self-upgrade.
//!
//! Security & durability invariants:
//! - Both `<state>/daemon/restart-sentinel.json` and
//!   `<state>/daemon/restart-debounce.json` are written atomically via unique
//!   temp files opened with `O_CREAT | O_EXCL | O_NOFOLLOW` (`0o600`), synced,
//!   and renamed into place.
//! - Symlinks at `<state>/daemon` or either JSON file are refused via
//!   `symlink_metadata` + `O_NOFOLLOW`.
//! - Optional `channel_id` and `thread_ts` are validated with
//!   `crate::slack::routing::{validate_channel_id, validate_thread_ts}`.
//! - `reason` is redacted via `crate::slack::redact_text`, stripped of control
//!   characters, and capped at 300 characters.
//! - Sliding-window debounce enforces at least [`MIN_RESTART_SPACING_MS`] (30s)
//!   between restarts and at most [`MAX_RESTARTS_PER_WINDOW`] (3) restarts
//!   within [`DEBOUNCE_WINDOW_MS`] (5m), preventing macOS `launchd` crash-loop
//!   throttling.

use std::fs::OpenOptions;
use std::io::{self, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

use crate::slack::redact_text;
use crate::slack::routing::{validate_channel_id, validate_thread_ts};

/// File storing the active restart/upgrade handoff state under `<state>/daemon/`.
pub const SENTINEL_FILE: &str = "restart-sentinel.json";
/// File storing recent restart timestamps under `<state>/daemon/`.
pub const DEBOUNCE_FILE: &str = "restart-debounce.json";
/// Current JSON schema version for [`RestartSentinel`] and debounce records.
pub const SENTINEL_SCHEMA: u32 = 1;
/// Minimum spacing between two restarts (30 seconds).
pub const MIN_RESTART_SPACING_MS: i64 = 30_000;
/// Sliding window duration for restart rate limiting (5 minutes).
pub const DEBOUNCE_WINDOW_MS: i64 = 300_000;
/// Maximum number of restarts permitted inside [`DEBOUNCE_WINDOW_MS`].
pub const MAX_RESTARTS_PER_WINDOW: usize = 3;
/// Default drain timeout before forcing Moss restart (30 seconds).
pub const DEFAULT_DRAIN_TIMEOUT_SECS: u64 = 30;
/// Hard ceiling for drain timeout (120 seconds).
pub const MAX_DRAIN_TIMEOUT_SECS: u64 = 120;

const MAX_REASON_CHARS: usize = 300;
const MAX_ID_LEN: usize = 64;
const MAX_VERSION_LEN: usize = 64;
const MAX_FILE_BYTES: usize = 64 * 1024;

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Why this restart handoff was scheduled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SentinelKind {
    MossRestart,
    Upgrade,
}

/// Lifecycle phase of a restart sentinel handoff.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SentinelPhase {
    Pending,
    Draining,
    Restarted,
}

/// Persisted handoff metadata for a drained Moss restart or software upgrade.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestartSentinel {
    pub schema: u32,
    pub id: String,
    pub kind: SentinelKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_ts: Option<String>,
    #[serde(default)]
    pub reason: String,
    pub from_version: String,
    pub requested_at_ms: i64,
    pub drain_timeout_secs: u64,
    pub phase: SentinelPhase,
}

/// Result of checking the restart crash-loop debounce window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DebounceDecision {
    Allowed,
    Cooldown { wait_secs: u64 },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct DebounceRecord {
    #[serde(default = "default_schema")]
    schema: u32,
    #[serde(default)]
    timestamps_ms: Vec<i64>,
}

fn default_schema() -> u32 {
    SENTINEL_SCHEMA
}

impl Default for DebounceRecord {
    fn default() -> Self {
        Self {
            schema: SENTINEL_SCHEMA,
            timestamps_ms: Vec::new(),
        }
    }
}

/// Generate a unique sortable sentinel identifier.
pub fn new_id() -> String {
    ulid::Ulid::generate().to_string()
}

/// `<state>/daemon/restart-sentinel.json`.
pub fn sentinel_path(state: &Path) -> PathBuf {
    crate::daemon::Paths::new(state).dir.join(SENTINEL_FILE)
}

/// `<state>/daemon/restart-debounce.json`.
pub fn debounce_path(state: &Path) -> PathBuf {
    crate::daemon::Paths::new(state).dir.join(DEBOUNCE_FILE)
}

/// Redact credential material, strip control characters, and cap a restart
/// reason at 300 characters.
pub fn sanitize_reason(raw: &str) -> String {
    let redacted = redact_text(raw);
    let mut cleaned = String::with_capacity(redacted.len().min(MAX_REASON_CHARS));
    let mut prev_space = false;
    for ch in redacted.chars() {
        if ch == '\n' || ch == '\r' || ch == '\t' {
            if !prev_space && !cleaned.is_empty() {
                cleaned.push(' ');
                prev_space = true;
            }
            continue;
        }
        if ch.is_control() {
            continue;
        }
        cleaned.push(ch);
        prev_space = ch.is_whitespace();
    }
    cleaned.trim().chars().take(MAX_REASON_CHARS).collect()
}

fn sanitize_and_validate(sentinel: &RestartSentinel) -> Result<RestartSentinel> {
    if sentinel.schema != SENTINEL_SCHEMA {
        bail!(
            "unsupported restart sentinel schema {} (expected {SENTINEL_SCHEMA})",
            sentinel.schema
        );
    }

    let id = sentinel.id.trim();
    if id.is_empty()
        || id.len() > MAX_ID_LEN
        || id.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        bail!("invalid restart sentinel id `{id}`");
    }

    let channel_id = match sentinel.channel_id.as_deref() {
        Some(raw) => {
            let trimmed = raw.trim();
            validate_channel_id(trimmed)?;
            Some(trimmed.to_string())
        }
        None => None,
    };

    let thread_ts = match sentinel.thread_ts.as_deref() {
        Some(raw) => {
            let trimmed = raw.trim();
            validate_thread_ts(trimmed)?;
            Some(trimmed.to_string())
        }
        None => None,
    };

    let from_version = sentinel.from_version.trim();
    if from_version.is_empty()
        || from_version.len() > MAX_VERSION_LEN
        || from_version
            .chars()
            .any(|c| c.is_whitespace() || c.is_control())
    {
        bail!("invalid restart sentinel from_version `{from_version}`");
    }

    let drain_timeout_secs = if sentinel.drain_timeout_secs == 0 {
        DEFAULT_DRAIN_TIMEOUT_SECS
    } else {
        sentinel.drain_timeout_secs.clamp(1, MAX_DRAIN_TIMEOUT_SECS)
    };

    Ok(RestartSentinel {
        schema: SENTINEL_SCHEMA,
        id: id.to_string(),
        kind: sentinel.kind,
        channel_id,
        thread_ts,
        reason: sanitize_reason(&sentinel.reason),
        from_version: from_version.to_string(),
        requested_at_ms: sentinel.requested_at_ms,
        drain_timeout_secs,
        phase: sentinel.phase,
    })
}

fn refuse_symlink_at(path: &Path, expect_dir: bool) -> Result<bool> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                bail!("refusing to follow symbolic link at {}", path.display());
            }
            if expect_dir && !meta.file_type().is_dir() {
                bail!("expected directory at {}", path.display());
            }
            if !expect_dir && !meta.file_type().is_file() {
                bail!("expected regular file at {}", path.display());
            }
            Ok(true)
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e).with_context(|| format!("inspect {}", path.display())),
    }
}

fn ensure_daemon_dir_no_symlink(state: &Path) -> Result<PathBuf> {
    if !state.is_absolute() {
        bail!("{}", crate::store_dir::NOT_ABSOLUTE);
    }
    let _ = refuse_symlink_at(state, true)?;
    let dir = crate::daemon::Paths::new(state).dir;
    if !refuse_symlink_at(&dir, true)? {
        crate::store_dir::ensure_private_dir(&dir)
            .with_context(|| format!("create {}", dir.display()))?;
        let _ = refuse_symlink_at(&dir, true)?;
    } else {
        crate::store_dir::make_private(&dir, 0o700);
    }
    Ok(dir)
}

fn read_json_no_follow(state: &Path, filename: &str) -> Result<Option<String>> {
    if !state.is_absolute() {
        bail!("{}", crate::store_dir::NOT_ABSOLUTE);
    }
    if !refuse_symlink_at(state, true)? {
        return Ok(None);
    }
    let dir = crate::daemon::Paths::new(state).dir;
    if !refuse_symlink_at(&dir, true)? {
        return Ok(None);
    }
    let target = dir.join(filename);
    if !refuse_symlink_at(&target, false)? {
        return Ok(None);
    }
    let file = match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&target)
    {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e).with_context(|| format!("open {}", target.display())),
    };
    let meta = file
        .metadata()
        .with_context(|| format!("stat {}", target.display()))?;
    if !meta.file_type().is_file() {
        bail!("refusing non-regular file at {}", target.display());
    }
    let mut buf = String::new();
    file.take((MAX_FILE_BYTES + 1) as u64)
        .read_to_string(&mut buf)
        .with_context(|| format!("read {}", target.display()))?;
    if buf.len() > MAX_FILE_BYTES {
        bail!(
            "{} exceeds maximum allowed size ({MAX_FILE_BYTES} bytes)",
            target.display()
        );
    }
    Ok(Some(buf))
}

fn write_json_atomic_no_follow(state: &Path, filename: &str, content: &str) -> Result<()> {
    let dir = ensure_daemon_dir_no_symlink(state)?;
    let target = dir.join(filename);
    let _ = refuse_symlink_at(&target, false)?;

    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = dir.join(format!(".{filename}.{}.{seq}.tmp", std::process::id()));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .custom_flags(libc::O_NOFOLLOW)
        .mode(0o600)
        .open(&tmp)
        .with_context(|| format!("create temp file {}", tmp.display()))?;

    let write_res = file
        .write_all(content.as_bytes())
        .and_then(|()| file.sync_all());
    drop(file);
    if let Err(e) = write_res {
        let _ = std::fs::remove_file(&tmp);
        return Err(e).with_context(|| format!("write temp file {}", tmp.display()));
    }

    if let Err(e) = refuse_symlink_at(&target, false) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }

    if let Err(e) = std::fs::rename(&tmp, &target) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e).with_context(|| format!("rename {} -> {}", tmp.display(), target.display()));
    }
    Ok(())
}

/// Validate, sanitize, and atomically persist `<state>/daemon/restart-sentinel.json`
/// (`0o600`, `O_NOFOLLOW | O_EXCL` temp file + `fsync` + atomic rename).
pub fn write_sentinel(state: &Path, sentinel: &RestartSentinel) -> Result<()> {
    let clean = sanitize_and_validate(sentinel)?;
    let mut text =
        serde_json::to_string_pretty(&clean).context("serialize restart sentinel JSON")?;
    text.push('\n');
    write_json_atomic_no_follow(state, SENTINEL_FILE, &text)
}

/// Read and validate `<state>/daemon/restart-sentinel.json`, refusing symlinks.
/// Returns `Ok(None)` when the sentinel file does not exist.
pub fn read_sentinel(state: &Path) -> Result<Option<RestartSentinel>> {
    let Some(raw) = read_json_no_follow(state, SENTINEL_FILE)? else {
        return Ok(None);
    };
    let parsed: RestartSentinel =
        serde_json::from_str(&raw).context("parse restart-sentinel.json")?;
    Ok(Some(sanitize_and_validate(&parsed)?))
}

/// Unlink `<state>/daemon/restart-sentinel.json` without following symlinks.
pub fn clear_sentinel(state: &Path) -> Result<()> {
    if !state.is_absolute() {
        bail!("{}", crate::store_dir::NOT_ABSOLUTE);
    }
    if !refuse_symlink_at(state, true)? {
        return Ok(());
    }
    let dir = crate::daemon::Paths::new(state).dir;
    if !refuse_symlink_at(&dir, true)? {
        return Ok(());
    }
    let target = dir.join(SENTINEL_FILE);
    if !refuse_symlink_at(&target, false)? {
        return Ok(());
    }
    match std::fs::remove_file(&target) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e).with_context(|| format!("remove {}", target.display())),
    }
}

fn read_debounce_timestamps(state: &Path, now_ms: i64) -> Result<Vec<i64>> {
    let Some(raw) = read_json_no_follow(state, DEBOUNCE_FILE)? else {
        return Ok(Vec::new());
    };
    let parsed: DebounceRecord =
        serde_json::from_str(&raw).context("parse restart-debounce.json")?;
    let mut recent: Vec<i64> = parsed
        .timestamps_ms
        .into_iter()
        .filter(|&ts| ts <= now_ms && now_ms.saturating_sub(ts) < DEBOUNCE_WINDOW_MS)
        .collect();
    recent.sort_unstable();
    Ok(recent)
}

/// Evaluate whether a restart at `now_ms` is permitted by the crash-loop
/// debounce policy (`>= 30s` spacing and `<= 3` restarts per 5-minute window).
pub fn check_debounce(state: &Path, now_ms: i64) -> Result<DebounceDecision> {
    let recent = read_debounce_timestamps(state, now_ms)?;
    let mut wait_ms: i64 = 0;

    if let Some(&latest) = recent.last() {
        let elapsed = now_ms.saturating_sub(latest);
        if elapsed < MIN_RESTART_SPACING_MS {
            wait_ms = wait_ms.max(MIN_RESTART_SPACING_MS - elapsed);
        }
    }

    if recent.len() >= MAX_RESTARTS_PER_WINDOW {
        let blocking_idx = recent.len() - MAX_RESTARTS_PER_WINDOW;
        let oldest_blocking = recent[blocking_idx];
        let elapsed = now_ms.saturating_sub(oldest_blocking);
        if elapsed < DEBOUNCE_WINDOW_MS {
            wait_ms = wait_ms.max(DEBOUNCE_WINDOW_MS - elapsed);
        }
    }

    if wait_ms > 0 {
        let wait_secs = ((wait_ms.saturating_add(999)) / 1000).max(1) as u64;
        Ok(DebounceDecision::Cooldown { wait_secs })
    } else {
        Ok(DebounceDecision::Allowed)
    }
}

/// Record a restart attempt at `now_ms`, pruning timestamps older than
/// [`DEBOUNCE_WINDOW_MS`] and persisting atomically (`0o600`, `O_NOFOLLOW`).
pub fn record_restart_attempt(state: &Path, now_ms: i64) -> Result<()> {
    let mut recent = read_debounce_timestamps(state, now_ms)?;
    recent.push(now_ms);
    recent.sort_unstable();
    let record = DebounceRecord {
        schema: SENTINEL_SCHEMA,
        timestamps_ms: recent,
    };
    let mut text =
        serde_json::to_string_pretty(&record).context("serialize restart debounce JSON")?;
    text.push('\n');
    write_json_atomic_no_follow(state, DEBOUNCE_FILE, &text)
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::{symlink, PermissionsExt};

    use super::*;

    fn sample_sentinel() -> RestartSentinel {
        RestartSentinel {
            schema: SENTINEL_SCHEMA,
            id: "01JTESTSENTINEL0000000001".into(),
            kind: SentinelKind::MossRestart,
            channel_id: Some("C0123456789".into()),
            thread_ts: Some("1733000777.000100".into()),
            reason: concat!("apply update with xox", "b-1234567890-abcdef123456\nline2").into(),
            from_version: "0.5.0".into(),
            requested_at_ms: 1_733_000_000_000,
            drain_timeout_secs: DEFAULT_DRAIN_TIMEOUT_SECS,
            phase: SentinelPhase::Pending,
        }
    }

    #[test]
    fn sentinel_atomic_roundtrip_validation_and_symlink_refusal() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path();

        assert_eq!(read_sentinel(state).unwrap(), None);

        // 1. Atomic roundtrip + 0o600 permissions + reason redaction & 300-char cap.
        let mut s = sample_sentinel();
        s.reason = format!(
            concat!("rotate xox", "b-1234567890-abcdef123456 {}"),
            "a".repeat(400)
        );
        write_sentinel(state, &s).unwrap();

        let path = sentinel_path(state);
        let mode = std::fs::symlink_metadata(&path)
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600, "sentinel file must be 0600, got {mode:o}");

        let loaded = read_sentinel(state).unwrap().expect("sentinel must exist");
        assert_eq!(loaded.id, s.id);
        assert_eq!(loaded.kind, SentinelKind::MossRestart);
        assert_eq!(loaded.channel_id.as_deref(), Some("C0123456789"));
        assert_eq!(loaded.thread_ts.as_deref(), Some("1733000777.000100"));
        assert_eq!(loaded.phase, SentinelPhase::Pending);
        assert!(
            !loaded.reason.contains("xoxb-"),
            "token leaked: {}",
            loaded.reason
        );
        assert!(loaded.reason.contains("[REDACTED]"), "{}", loaded.reason);
        assert!(
            loaded.reason.chars().count() <= MAX_REASON_CHARS,
            "reason exceeded 300 chars: {}",
            loaded.reason.chars().count()
        );

        // 2. Reject invalid channel_id and thread_ts.
        let mut bad_ch = sample_sentinel();
        bad_ch.channel_id = Some("../etc/passwd".into());
        assert!(write_sentinel(state, &bad_ch).is_err());

        let mut bad_ts = sample_sentinel();
        bad_ts.thread_ts = Some("1733000777.000100\nINJECT".into());
        assert!(write_sentinel(state, &bad_ts).is_err());

        // 3. Clean unlink via clear_sentinel.
        clear_sentinel(state).unwrap();
        assert_eq!(read_sentinel(state).unwrap(), None);
        clear_sentinel(state).unwrap(); // idempotent when missing

        // 4. Refuse symlink at restart-sentinel.json.
        let decoy = dir.path().join("decoy.json");
        std::fs::write(&decoy, "{}\n").unwrap();
        symlink(&decoy, &path).unwrap();
        assert!(
            read_sentinel(state).is_err(),
            "read_sentinel must refuse symlink"
        );
        assert!(
            write_sentinel(state, &sample_sentinel()).is_err(),
            "write_sentinel must refuse symlink"
        );
        assert!(
            clear_sentinel(state).is_err(),
            "clear_sentinel must refuse symlink"
        );
        assert!(decoy.exists(), "decoy file must remain untouched");
        std::fs::remove_file(&path).unwrap();

        // 5. Refuse symlink at restart-debounce.json.
        let db_path = debounce_path(state);
        symlink(&decoy, &db_path).unwrap();
        assert!(check_debounce(state, 1_000_000).is_err());
        assert!(record_restart_attempt(state, 1_000_000).is_err());
        std::fs::remove_file(&db_path).unwrap();

        // 6. Refuse symlink at <state>/daemon directory itself.
        let dir2 = tempfile::tempdir().unwrap();
        let state2 = dir2.path().join("state");
        let real_outside = dir2.path().join("outside");
        std::fs::create_dir_all(&state2).unwrap();
        std::fs::create_dir_all(&real_outside).unwrap();
        symlink(&real_outside, state2.join("daemon")).unwrap();
        assert!(write_sentinel(&state2, &sample_sentinel()).is_err());
        assert!(read_sentinel(&state2).is_err());
        assert!(check_debounce(&state2, 1_000_000).is_err());
        assert!(record_restart_attempt(&state2, 1_000_000).is_err());
        assert!(clear_sentinel(&state2).is_err());
    }

    #[test]
    fn debounce_blocks_rapid_restart_loops() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path();
        let t0: i64 = 1_733_000_000_000;

        // Fresh state allows immediate restart.
        assert_eq!(
            check_debounce(state, t0).unwrap(),
            DebounceDecision::Allowed
        );

        // Record #1 at t0: blocked within 30s, allowed at t0 + 30s.
        record_restart_attempt(state, t0).unwrap();
        let db_mode = std::fs::symlink_metadata(debounce_path(state))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(db_mode, 0o600, "debounce file must be 0600");

        assert_eq!(
            check_debounce(state, t0 + 5_000).unwrap(),
            DebounceDecision::Cooldown { wait_secs: 25 }
        );
        assert_eq!(
            check_debounce(state, t0 + MIN_RESTART_SPACING_MS - 1).unwrap(),
            DebounceDecision::Cooldown { wait_secs: 1 }
        );
        assert_eq!(
            check_debounce(state, t0 + MIN_RESTART_SPACING_MS).unwrap(),
            DebounceDecision::Allowed
        );

        // Record #2 at t0 + 30s and #3 at t0 + 60s.
        record_restart_attempt(state, t0 + 30_000).unwrap();
        assert_eq!(
            check_debounce(state, t0 + 59_000).unwrap(),
            DebounceDecision::Cooldown { wait_secs: 1 }
        );
        assert_eq!(
            check_debounce(state, t0 + 60_000).unwrap(),
            DebounceDecision::Allowed
        );
        record_restart_attempt(state, t0 + 60_000).unwrap();

        // Now 3 restarts are inside the 5-minute window: even >30s after #3, a 4th is blocked
        // until #1 ages out of the 5-minute window (t0 + 300s).
        assert_eq!(
            check_debounce(state, t0 + 120_000).unwrap(),
            DebounceDecision::Cooldown { wait_secs: 180 }
        );
        assert_eq!(
            check_debounce(state, t0 + DEBOUNCE_WINDOW_MS - 1).unwrap(),
            DebounceDecision::Cooldown { wait_secs: 1 }
        );

        // Once t0 ages out of the 5-minute window, restart is allowed again!
        assert_eq!(
            check_debounce(state, t0 + DEBOUNCE_WINDOW_MS).unwrap(),
            DebounceDecision::Allowed
        );
    }
}
