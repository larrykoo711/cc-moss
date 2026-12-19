//! Durable Watchdog registry, fencing-token heartbeat state machine,
//! 3-strike circuit breaker, quiet-watchdog alert gate, and 0-Token
//! Dead-Man's Switch evaluator.
//!
//! Storage & security invariants:
//! - Persisted at `<state_dir>/watchdogs/registry.json` using symlink-safe
//!   (`O_NOFOLLOW`), private (`0o600` / `0o700`), `fsync` + atomic rename IO
//!   serialized via an exclusive advisory `flock` on `<state_dir>/watchdogs/.lock`.
//! - Every mutating operation accepts an explicit `now_ms: i64` clock for
//!   deterministic unit testing.
//! - Monotonic fencing tokens (`epoch`) mathematically reject stale/split-brain
//!   watchdogs after re-registration, handoff, or breaker reset.

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};

use crate::fs_atomic::{read_no_follow, with_exclusive_lock, write_atomic_private};
use crate::store_dir::NOT_ABSOLUTE;

/// JSON schema version for `<state_dir>/watchdogs/registry.json`.
pub const WATCHDOG_REGISTRY_SCHEMA: u32 = 1;
/// Subdirectory under `<state_dir>` storing watchdog state and lock files.
pub const WATCHDOGS_DIR: &str = "watchdogs";
/// Default heartbeat interval (5 minutes).
pub const DEFAULT_INTERVAL_SECS: u64 = 300;
/// Minimum allowed heartbeat interval (10 seconds).
pub const MIN_INTERVAL_SECS: u64 = 10;
/// Maximum allowed heartbeat interval (365 days, guards against `i64` ms overflow).
pub const MAX_INTERVAL_SECS: u64 = 365 * 86_400;
/// Default deadline grace multiplier (`deadline = interval * grace_multiplier`).
pub const DEFAULT_GRACE_MULTIPLIER: f64 = 2.5;
/// Minimum allowed grace multiplier.
pub const MIN_GRACE_MULTIPLIER: f64 = 1.2;
/// Maximum allowed grace multiplier.
pub const MAX_GRACE_MULTIPLIER: f64 = 10.0;
/// Default consecutive `Fail` strikes before tripping `CircuitOpen`.
pub const DEFAULT_MAX_STRIKES: u32 = 3;
/// Minimum allowed max strikes.
pub const MIN_MAX_STRIKES: u32 = 1;
/// Maximum allowed max strikes.
pub const MAX_MAX_STRIKES: u32 = 20;
/// Default alert deduplication cooldown for repeated `Warn`/`Fail` fingerprints (30 minutes).
pub const DEFAULT_COOLDOWN_SECS: u64 = 1_800;

const REGISTRY_FILENAME: &str = "registry.json";
const LOCK_FILENAME: &str = ".lock";
const MAX_ID_LEN: usize = 64;
const MAX_REGISTRY_BYTES: usize = 2 * 1024 * 1024;

/// Watchdog operating role/mode.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WatchdogMode {
    #[default]
    Fleet,
    Supervisor,
    Audit,
}

impl WatchdogMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Fleet => "fleet",
            Self::Supervisor => "supervisor",
            Self::Audit => "audit",
        }
    }
}

impl fmt::Display for WatchdogMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Lifecycle state of a registered watchdog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WatchdogStatus {
    Active,
    Paused,
    CircuitOpen,
    Stale,
    Completed,
}

impl WatchdogStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Paused => "paused",
            Self::CircuitOpen => "circuit_open",
            Self::Stale => "stale",
            Self::Completed => "completed",
        }
    }
}

impl fmt::Display for WatchdogStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Probe verdict reported by a watchdog heartbeat.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WatchdogVerdict {
    Ok,
    Warn,
    Fail,
    Recovered,
}

impl WatchdogVerdict {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Warn => "warn",
            Self::Fail => "fail",
            Self::Recovered => "recovered",
        }
    }
}

impl fmt::Display for WatchdogVerdict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Explicit error returned when a heartbeat presents an outdated fencing `epoch`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FencingMismatchError {
    pub id: String,
    pub expected_epoch: u64,
    pub current_epoch: u64,
}

impl fmt::Display for FencingMismatchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "fencing_rejected: watchdog `{}` epoch mismatch (expected {}, current {}); stale holder must stand down",
            self.id, self.expected_epoch, self.current_epoch
        )
    }
}

impl std::error::Error for FencingMismatchError {}

/// One persisted watchdog registration & heartbeat record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WatchdogRecord {
    pub id: String,
    #[serde(default)]
    pub mode: WatchdogMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slot_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slot_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probe_cmd: Option<String>,
    pub interval_secs: u64,
    pub grace_multiplier: f64,
    pub max_strikes: u32,
    pub status: WatchdogStatus,
    pub epoch: u64,
    pub holder_host: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_heartbeat_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_verdict: Option<WatchdogVerdict>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_summary: Option<String>,
    #[serde(default)]
    pub consecutive_failures: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_alert_fingerprint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_alert_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deadman_alerted_at_ms: Option<i64>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
}

impl WatchdogRecord {
    /// Deadline duration in whole seconds (`round(interval_secs * grace_multiplier)`).
    pub fn deadline_secs(&self) -> u64 {
        let secs = ((self.interval_secs as f64) * self.grace_multiplier)
            .round()
            .max(1.0);
        secs as u64
    }

    /// Deadline duration in milliseconds.
    pub fn deadline_ms(&self) -> i64 {
        (self.deadline_secs() as i64).saturating_mul(1_000)
    }

    /// Reference timestamp used for staleness computation (`last_heartbeat_ms` or `created_at_ms`).
    pub fn reference_ms(&self) -> i64 {
        self.last_heartbeat_ms.unwrap_or(self.created_at_ms)
    }

    /// Elapsed seconds since the last heartbeat (or registration), clamped at 0.
    pub fn age_secs(&self, now_ms: i64) -> i64 {
        now_ms.saturating_sub(self.reference_ms()).max(0) / 1_000
    }

    /// Whether an `Active` or `Stale` watchdog has exceeded its dead-man deadline.
    pub fn is_overdue(&self, now_ms: i64) -> bool {
        matches!(self.status, WatchdogStatus::Active | WatchdogStatus::Stale)
            && now_ms.saturating_sub(self.reference_ms()) > self.deadline_ms()
    }
}

/// On-disk JSON envelope stored at `<state_dir>/watchdogs/registry.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WatchdogRegistryFile {
    #[serde(default = "default_schema")]
    pub schema: u32,
    #[serde(default)]
    pub watchdogs: Vec<WatchdogRecord>,
}

fn default_schema() -> u32 {
    WATCHDOG_REGISTRY_SCHEMA
}

impl Default for WatchdogRegistryFile {
    fn default() -> Self {
        Self {
            schema: WATCHDOG_REGISTRY_SCHEMA,
            watchdogs: Vec::new(),
        }
    }
}

/// Parameters for [`register`].
#[derive(Debug, Clone)]
pub struct RegisterInput {
    pub id: String,
    pub mode: WatchdogMode,
    pub slot_id: Option<String>,
    pub slot_name: Option<String>,
    pub cwd: Option<String>,
    pub probe_cmd: Option<String>,
    pub interval_secs: u64,
    pub grace_multiplier: f64,
    pub max_strikes: u32,
    pub holder_host: String,
    pub notes: Option<String>,
    pub now_ms: i64,
}

/// Parameters for [`heartbeat`].
#[derive(Debug, Clone)]
pub struct HeartbeatInput {
    pub verdict: WatchdogVerdict,
    pub summary: Option<String>,
    pub fingerprint: Option<String>,
    pub cooldown_secs: u64,
    pub expected_epoch: Option<u64>,
    pub now_ms: i64,
}

/// Decision returned by [`heartbeat`] guiding alert routing and self-healing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HeartbeatOutcome {
    pub record: WatchdogRecord,
    pub should_alert: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suppress_reason: Option<String>,
    pub circuit_tripped: bool,
    pub allow_self_heal: bool,
}

/// Event emitted once per staleness episode by [`evaluate_deadman`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeadmanStaleEvent {
    pub id: String,
    pub mode: WatchdogMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slot_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slot_name: Option<String>,
    pub holder_host: String,
    pub epoch: u64,
    pub interval_secs: u64,
    pub deadline_secs: u64,
    pub age_secs: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_heartbeat_ms: Option<i64>,
}

/// `<state_dir>/watchdogs/registry.json`.
pub fn registry_path(state_dir: &Path) -> PathBuf {
    state_dir.join(WATCHDOGS_DIR).join(REGISTRY_FILENAME)
}

fn lock_path(state_dir: &Path) -> PathBuf {
    state_dir.join(WATCHDOGS_DIR).join(LOCK_FILENAME)
}

/// Validate a watchdog ID slug:
/// - length `1..=64`
/// - ASCII `[a-zA-Z0-9._-]` only
/// - must begin with ASCII alphanumeric (`[a-zA-Z0-9]`)
/// - must not contain `..` or path separators (`/` or `\`).
pub fn validate_id(raw: &str) -> Result<&str> {
    if raw.is_empty() || raw.len() > MAX_ID_LEN {
        bail!("invalid watchdog id `{raw}`: length must be 1..={MAX_ID_LEN}");
    }
    let bytes = raw.as_bytes();
    if !bytes[0].is_ascii_alphanumeric() {
        bail!("invalid watchdog id `{raw}`: must start with an ASCII letter or digit");
    }
    if raw.contains("..") || raw.contains('/') || raw.contains('\\') {
        bail!("invalid watchdog id `{raw}`: path traversal or separators are not allowed");
    }
    if !bytes
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        bail!("invalid watchdog id `{raw}`: only ASCII [a-zA-Z0-9._-] characters are allowed");
    }
    Ok(raw)
}

/// Parse a human duration string (`"10m"`, `"300s"`, `"1h"`, `"2d"`, `"1w"`, or bare
/// integer seconds `"300"`) into whole seconds.
pub fn parse_duration_secs(raw: &str) -> Result<u64> {
    let s = raw.trim().to_ascii_lowercase();
    if s.is_empty() {
        bail!("duration cannot be empty; expected e.g. 300s, 10m, 1h, or 300");
    }
    let (digits, mult): (&str, u64) = if let Some(d) = s.strip_suffix('s') {
        (d, 1)
    } else if let Some(d) = s.strip_suffix('m') {
        (d, 60)
    } else if let Some(d) = s.strip_suffix('h') {
        (d, 3_600)
    } else if let Some(d) = s.strip_suffix('d') {
        (d, 86_400)
    } else if let Some(d) = s.strip_suffix('w') {
        (d, 604_800)
    } else {
        (s.as_str(), 1)
    };

    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        bail!("invalid duration `{raw}`; expected e.g. 300s, 10m, 1h, or 300");
    }
    let count: u64 = digits
        .parse()
        .map_err(|_| anyhow!("duration `{raw}` overflows supported range"))?;
    count
        .checked_mul(mult)
        .ok_or_else(|| anyhow!("duration `{raw}` overflows supported range"))
}

fn require_absolute_state_dir(state_dir: &Path) -> Result<()> {
    if !state_dir.is_absolute() {
        bail!("{NOT_ABSOLUTE}");
    }
    Ok(())
}

fn read_registry_unlocked(state_dir: &Path) -> Result<WatchdogRegistryFile> {
    require_absolute_state_dir(state_dir)?;
    let path = registry_path(state_dir);
    let raw = match read_no_follow(&path, MAX_REGISTRY_BYTES) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(WatchdogRegistryFile::default()),
        Err(e) => {
            return Err(e).with_context(|| format!("read watchdog registry {}", path.display()))
        }
    };
    let mut reg: WatchdogRegistryFile = serde_json::from_slice(&raw)
        .with_context(|| format!("parse watchdog registry {}", path.display()))?;
    if reg.schema > WATCHDOG_REGISTRY_SCHEMA {
        bail!(
            "watchdog registry schema {} is newer than supported schema {}",
            reg.schema,
            WATCHDOG_REGISTRY_SCHEMA
        );
    }
    if reg.schema == 0 {
        reg.schema = WATCHDOG_REGISTRY_SCHEMA;
    }
    Ok(reg)
}

fn write_registry_unlocked(state_dir: &Path, reg: &WatchdogRegistryFile) -> Result<()> {
    require_absolute_state_dir(state_dir)?;
    let path = registry_path(state_dir);
    let mut text = serde_json::to_string_pretty(reg).context("serialize watchdog registry JSON")?;
    text.push('\n');
    write_atomic_private(&path, text.as_bytes())
        .with_context(|| format!("write watchdog registry {}", path.display()))?;
    Ok(())
}

fn mutate_locked<T>(
    state_dir: &Path,
    f: impl FnOnce(&mut WatchdogRegistryFile) -> Result<(T, bool)>,
) -> Result<T> {
    require_absolute_state_dir(state_dir)?;
    let lp = lock_path(state_dir);
    with_exclusive_lock(&lp, || {
        let mut reg = read_registry_unlocked(state_dir)?;
        let (out, dirty) = f(&mut reg)?;
        if dirty {
            reg.schema = WATCHDOG_REGISTRY_SCHEMA;
            write_registry_unlocked(state_dir, &reg)?;
        }
        Ok(out)
    })
}

fn normalize_opt(raw: Option<String>) -> Option<String> {
    raw.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

fn clamp_grace(raw: f64) -> f64 {
    if raw.is_finite() {
        raw.clamp(MIN_GRACE_MULTIPLIER, MAX_GRACE_MULTIPLIER)
    } else {
        DEFAULT_GRACE_MULTIPLIER
    }
}

/// Read all watchdog records (read-only; returns empty list if no registry exists yet).
pub fn list(state_dir: &Path) -> Result<Vec<WatchdogRecord>> {
    Ok(read_registry_unlocked(state_dir)?.watchdogs)
}

/// Look up a single watchdog record by ID (read-only).
pub fn get(state_dir: &Path, id: &str) -> Result<Option<WatchdogRecord>> {
    let valid = validate_id(id)?;
    Ok(read_registry_unlocked(state_dir)?
        .watchdogs
        .into_iter()
        .find(|w| w.id == valid))
}

/// Register a new watchdog (`epoch = 1`, `status = Active`, `last_heartbeat_ms = Some(now_ms)`)
/// or re-register an existing one (preserving `created_at_ms`, incrementing `epoch += 1`,
/// resetting `status = Active`, `consecutive_failures = 0`, and `deadman_alerted_at_ms = None`).
pub fn register(state_dir: &Path, input: RegisterInput) -> Result<WatchdogRecord> {
    let id = validate_id(&input.id)?.to_string();
    let interval_secs = input
        .interval_secs
        .clamp(MIN_INTERVAL_SECS, MAX_INTERVAL_SECS);
    let grace_multiplier = clamp_grace(input.grace_multiplier);
    let max_strikes = input.max_strikes.clamp(MIN_MAX_STRIKES, MAX_MAX_STRIKES);
    let holder_host = {
        let trimmed = input.holder_host.trim();
        if trimmed.is_empty() {
            "unknown".to_string()
        } else {
            trimmed.to_string()
        }
    };
    let slot_id = normalize_opt(input.slot_id);
    let slot_name = normalize_opt(input.slot_name);
    let cwd = normalize_opt(input.cwd);
    let probe_cmd = normalize_opt(input.probe_cmd);
    let notes = normalize_opt(input.notes);
    let now_ms = input.now_ms;

    mutate_locked(state_dir, |reg| {
        if let Some(existing) = reg.watchdogs.iter_mut().find(|w| w.id == id) {
            existing.mode = input.mode;
            existing.slot_id = slot_id;
            existing.slot_name = slot_name;
            existing.cwd = cwd;
            existing.probe_cmd = probe_cmd;
            existing.interval_secs = interval_secs;
            existing.grace_multiplier = grace_multiplier;
            existing.max_strikes = max_strikes;
            existing.status = WatchdogStatus::Active;
            existing.epoch = existing.epoch.saturating_add(1);
            existing.holder_host = holder_host;
            existing.last_heartbeat_ms = Some(now_ms);
            existing.last_verdict = None;
            existing.last_summary = None;
            existing.consecutive_failures = 0;
            existing.last_alert_fingerprint = None;
            existing.last_alert_ms = None;
            existing.deadman_alerted_at_ms = None;
            existing.updated_at_ms = now_ms;
            existing.notes = notes;
            return Ok((existing.clone(), true));
        }

        let record = WatchdogRecord {
            id,
            mode: input.mode,
            slot_id,
            slot_name,
            cwd,
            probe_cmd,
            interval_secs,
            grace_multiplier,
            max_strikes,
            status: WatchdogStatus::Active,
            epoch: 1,
            holder_host,
            last_heartbeat_ms: Some(now_ms),
            last_verdict: None,
            last_summary: None,
            consecutive_failures: 0,
            last_alert_fingerprint: None,
            last_alert_ms: None,
            deadman_alerted_at_ms: None,
            created_at_ms: now_ms,
            updated_at_ms: now_ms,
            notes,
        };
        reg.watchdogs.push(record.clone());
        Ok((record, true))
    })
}

/// Record a watchdog heartbeat, enforce fencing tokens, update the 3-strike
/// circuit breaker, and evaluate the Quiet-Watchdog alert gate.
pub fn heartbeat(state_dir: &Path, id: &str, input: HeartbeatInput) -> Result<HeartbeatOutcome> {
    let valid_id = validate_id(id)?;
    mutate_locked(state_dir, |reg| {
        let Some(rec) = reg.watchdogs.iter_mut().find(|w| w.id == valid_id) else {
            bail!("watchdog `{valid_id}` not found");
        };

        if let Some(expected) = input.expected_epoch {
            if expected != rec.epoch {
                return Err(anyhow::Error::new(FencingMismatchError {
                    id: rec.id.clone(),
                    expected_epoch: expected,
                    current_epoch: rec.epoch,
                }));
            }
        }

        match rec.status {
            WatchdogStatus::Completed => {
                bail!("watchdog `{valid_id}` is completed; re-register to start a new epoch");
            }
            WatchdogStatus::Paused => {
                bail!("watchdog `{valid_id}` is paused; resume it before sending heartbeats");
            }
            WatchdogStatus::Active | WatchdogStatus::Stale | WatchdogStatus::CircuitOpen => {}
        }

        let was_stale = rec.status == WatchdogStatus::Stale;
        let was_circuit_open = rec.status == WatchdogStatus::CircuitOpen;
        let prev_verdict = rec.last_verdict;

        if was_stale {
            rec.status = WatchdogStatus::Active;
            rec.deadman_alerted_at_ms = None;
        }

        rec.last_heartbeat_ms = Some(input.now_ms);
        rec.updated_at_ms = input.now_ms;
        rec.last_verdict = Some(input.verdict);
        if let Some(summary) = normalize_opt(input.summary) {
            rec.last_summary = Some(summary);
        }

        // 3-Strike Circuit Breaker state update.
        match input.verdict {
            WatchdogVerdict::Fail => {
                rec.consecutive_failures = rec.consecutive_failures.saturating_add(1);
                if rec.consecutive_failures >= rec.max_strikes {
                    rec.status = WatchdogStatus::CircuitOpen;
                }
            }
            WatchdogVerdict::Ok | WatchdogVerdict::Recovered => {
                rec.consecutive_failures = 0;
                // NOTE: If `was_circuit_open`, status intentionally remains `CircuitOpen`
                // until `resume --reset-breaker` so an agent cannot silently clear a tripped breaker.
            }
            WatchdogVerdict::Warn => {
                // Keep `consecutive_failures` unchanged (does not reset fail streak or trip breaker).
            }
        }

        let now_circuit_open = rec.status == WatchdogStatus::CircuitOpen;
        let circuit_tripped = !was_circuit_open && now_circuit_open;

        // Quiet-Watchdog Alert Gate.
        let (should_alert, suppress_reason) = if circuit_tripped {
            let fp = normalize_opt(input.fingerprint)
                .unwrap_or_else(|| input.verdict.as_str().to_string());
            rec.last_alert_fingerprint = Some(fp);
            rec.last_alert_ms = Some(input.now_ms);
            (true, None)
        } else if now_circuit_open {
            (false, Some("circuit_open".to_string()))
        } else {
            match input.verdict {
                WatchdogVerdict::Ok => {
                    let recovering = was_stale
                        || matches!(
                            prev_verdict,
                            Some(WatchdogVerdict::Fail | WatchdogVerdict::Warn)
                        );
                    if recovering {
                        rec.last_alert_fingerprint = None;
                        rec.last_alert_ms = Some(input.now_ms);
                        (true, None)
                    } else {
                        (false, Some("steady_state_ok".to_string()))
                    }
                }
                WatchdogVerdict::Recovered => {
                    rec.last_alert_fingerprint = None;
                    rec.last_alert_ms = Some(input.now_ms);
                    (true, None)
                }
                WatchdogVerdict::Warn | WatchdogVerdict::Fail => {
                    let fp = normalize_opt(input.fingerprint)
                        .unwrap_or_else(|| input.verdict.as_str().to_string());
                    let cooldown_ms = (input.cooldown_secs as i64).saturating_mul(1_000);
                    let in_cooldown = rec.last_alert_fingerprint.as_deref() == Some(fp.as_str())
                        && rec.last_alert_ms.is_some_and(|prev_ms| {
                            input.now_ms.saturating_sub(prev_ms) < cooldown_ms
                        });
                    if in_cooldown {
                        (false, Some("cooldown_dedup".to_string()))
                    } else {
                        rec.last_alert_fingerprint = Some(fp);
                        rec.last_alert_ms = Some(input.now_ms);
                        (true, None)
                    }
                }
            }
        };

        let allow_self_heal = rec.status == WatchdogStatus::Active;
        let outcome = HeartbeatOutcome {
            record: rec.clone(),
            should_alert,
            suppress_reason,
            circuit_tripped,
            allow_self_heal,
        };
        Ok((outcome, true))
    })
}

/// Atomically hand off watchdog ownership to a new slot, incrementing `epoch`,
/// refreshing `last_heartbeat_ms`, and clearing any prior dead-man alert marker.
pub fn handoff(
    state_dir: &Path,
    id: &str,
    new_slot_name: String,
    new_slot_id: Option<String>,
    now_ms: i64,
) -> Result<WatchdogRecord> {
    let valid_id = validate_id(id)?;
    let trimmed_slot = new_slot_name.trim().to_string();
    if trimmed_slot.is_empty() {
        bail!("handoff target slot name cannot be empty");
    }
    let clean_slot_id = normalize_opt(new_slot_id);

    mutate_locked(state_dir, |reg| {
        let Some(rec) = reg.watchdogs.iter_mut().find(|w| w.id == valid_id) else {
            bail!("watchdog `{valid_id}` not found");
        };
        if rec.status == WatchdogStatus::Completed {
            bail!("watchdog `{valid_id}` is completed and cannot be handed off");
        }
        rec.epoch = rec.epoch.saturating_add(1);
        rec.slot_name = Some(trimmed_slot);
        rec.slot_id = clean_slot_id;
        rec.last_heartbeat_ms = Some(now_ms);
        rec.updated_at_ms = now_ms;
        rec.deadman_alerted_at_ms = None;
        if rec.status == WatchdogStatus::Stale {
            rec.status = WatchdogStatus::Active;
        }
        Ok((rec.clone(), true))
    })
}

/// Pause an active/stale/circuit-open watchdog so the dead-man's switch ignores it.
pub fn pause(state_dir: &Path, id: &str, now_ms: i64) -> Result<WatchdogRecord> {
    let valid_id = validate_id(id)?;
    mutate_locked(state_dir, |reg| {
        let Some(rec) = reg.watchdogs.iter_mut().find(|w| w.id == valid_id) else {
            bail!("watchdog `{valid_id}` not found");
        };
        if rec.status == WatchdogStatus::Completed {
            bail!("watchdog `{valid_id}` is already completed");
        }
        rec.status = WatchdogStatus::Paused;
        rec.updated_at_ms = now_ms;
        Ok((rec.clone(), true))
    })
}

/// Resume a paused/stale/tripped watchdog, bumping `epoch += 1` and refreshing
/// `last_heartbeat_ms`. Requires `reset_breaker = true` when `status == CircuitOpen`.
pub fn resume(
    state_dir: &Path,
    id: &str,
    reset_breaker: bool,
    now_ms: i64,
) -> Result<WatchdogRecord> {
    let valid_id = validate_id(id)?;
    mutate_locked(state_dir, |reg| {
        let Some(rec) = reg.watchdogs.iter_mut().find(|w| w.id == valid_id) else {
            bail!("watchdog `{valid_id}` not found");
        };
        if rec.status == WatchdogStatus::Completed {
            bail!("watchdog `{valid_id}` is completed; re-register to start a new epoch");
        }
        if rec.status == WatchdogStatus::CircuitOpen && !reset_breaker {
            bail!(
                "watchdog `{valid_id}` circuit breaker is open; pass --reset-breaker to clear strikes and resume"
            );
        }
        rec.epoch = rec.epoch.saturating_add(1);
        if reset_breaker {
            rec.consecutive_failures = 0;
            rec.last_alert_fingerprint = None;
            rec.last_alert_ms = None;
        }
        rec.status = WatchdogStatus::Active;
        rec.last_heartbeat_ms = Some(now_ms);
        rec.deadman_alerted_at_ms = None;
        rec.updated_at_ms = now_ms;
        Ok((rec.clone(), true))
    })
}

/// Mark a watchdog as `Completed`, cleanly disarming the dead-man's switch.
pub fn complete(
    state_dir: &Path,
    id: &str,
    summary: Option<String>,
    now_ms: i64,
) -> Result<WatchdogRecord> {
    let valid_id = validate_id(id)?;
    let clean_summary = normalize_opt(summary);
    mutate_locked(state_dir, |reg| {
        let Some(rec) = reg.watchdogs.iter_mut().find(|w| w.id == valid_id) else {
            bail!("watchdog `{valid_id}` not found");
        };
        rec.status = WatchdogStatus::Completed;
        rec.updated_at_ms = now_ms;
        rec.deadman_alerted_at_ms = None;
        if let Some(s) = clean_summary {
            rec.last_summary = Some(s);
        }
        Ok((rec.clone(), true))
    })
}

/// Permanently remove a watchdog record from the registry.
/// Returns `Ok(true)` if removed, `Ok(false)` if not found.
pub fn remove(state_dir: &Path, id: &str) -> Result<bool> {
    let valid_id = validate_id(id)?;
    mutate_locked(state_dir, |reg| {
        let before = reg.watchdogs.len();
        reg.watchdogs.retain(|w| w.id != valid_id);
        let removed = reg.watchdogs.len() != before;
        Ok((removed, removed))
    })
}

/// 0-Token Dead-Man's Switch evaluator.
///
/// Scans `Active` and `Stale` watchdogs against `interval_secs * grace_multiplier`.
/// Transitions newly overdue watchdogs to `Stale` and emits at most ONE
/// [`DeadmanStaleEvent`] per staleness episode (tracked via `deadman_alerted_at_ms`).
///
/// Performs ZERO disk writes (and creates no directories/lock files) when no
/// registry exists or no watchdog state changes.
pub fn evaluate_deadman(state_dir: &Path, now_ms: i64) -> Result<Vec<DeadmanStaleEvent>> {
    require_absolute_state_dir(state_dir)?;
    let path = registry_path(state_dir);
    match fs::symlink_metadata(&path) {
        Ok(meta) if meta.file_type().is_symlink() => {
            bail!("refusing to follow symlink at {}", path.display());
        }
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => {
            return Err(e).with_context(|| format!("stat watchdog registry {}", path.display()));
        }
    }

    mutate_locked(state_dir, |reg| {
        let mut changed = false;
        let mut events = Vec::new();

        for rec in &mut reg.watchdogs {
            if !matches!(rec.status, WatchdogStatus::Active | WatchdogStatus::Stale) {
                continue;
            }
            let deadline_ms = rec.deadline_ms();
            let elapsed_ms = now_ms.saturating_sub(rec.reference_ms());
            if elapsed_ms > deadline_ms {
                if rec.status != WatchdogStatus::Stale {
                    rec.status = WatchdogStatus::Stale;
                    rec.updated_at_ms = now_ms;
                    changed = true;
                }
                if rec.deadman_alerted_at_ms.is_none() {
                    rec.deadman_alerted_at_ms = Some(now_ms);
                    rec.updated_at_ms = now_ms;
                    changed = true;
                    events.push(DeadmanStaleEvent {
                        id: rec.id.clone(),
                        mode: rec.mode,
                        slot_id: rec.slot_id.clone(),
                        slot_name: rec.slot_name.clone(),
                        holder_host: rec.holder_host.clone(),
                        epoch: rec.epoch,
                        interval_secs: rec.interval_secs,
                        deadline_secs: rec.deadline_secs(),
                        age_secs: elapsed_ms / 1_000,
                        last_heartbeat_ms: rec.last_heartbeat_ms,
                    });
                }
            }
        }

        Ok((events, changed))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{symlink, PermissionsExt};

    fn base_register(id: &str, now_ms: i64) -> RegisterInput {
        RegisterInput {
            id: id.to_string(),
            mode: WatchdogMode::Fleet,
            slot_id: Some("01JSLOTDEMO000000000000001".to_string()),
            slot_name: Some("demo-slot".to_string()),
            cwd: Some("/tmp/demo-work".to_string()),
            probe_cmd: Some("echo ok".to_string()),
            interval_secs: DEFAULT_INTERVAL_SECS,
            grace_multiplier: DEFAULT_GRACE_MULTIPLIER,
            max_strikes: DEFAULT_MAX_STRIKES,
            holder_host: "demo-host".to_string(),
            notes: Some("soak monitor".to_string()),
            now_ms,
        }
    }

    #[test]
    fn validate_id_accepts_valid_and_rejects_unsafe() {
        for ok in [
            "a",
            "1",
            "fleet-soak",
            "Fleet_01.prod-check",
            &"a".repeat(64),
        ] {
            assert_eq!(validate_id(ok).unwrap(), ok);
        }
        for bad in [
            "",
            &"a".repeat(65),
            "-leading-dash",
            ".leading-dot",
            "_leading-underscore",
            "a..b",
            "a/b",
            "a\\b",
            "has space",
            "bad:char",
            "中文",
        ] {
            assert!(validate_id(bad).is_err(), "expected `{bad}` to be rejected");
        }
    }

    #[test]
    fn parse_duration_secs_valid_and_invalid() {
        assert_eq!(parse_duration_secs("10m").unwrap(), 600);
        assert_eq!(parse_duration_secs("300s").unwrap(), 300);
        assert_eq!(parse_duration_secs("1h").unwrap(), 3_600);
        assert_eq!(parse_duration_secs("300").unwrap(), 300);
        assert_eq!(parse_duration_secs("2d").unwrap(), 172_800);
        assert_eq!(parse_duration_secs("1w").unwrap(), 604_800);
        assert_eq!(parse_duration_secs("0").unwrap(), 0);
        assert_eq!(parse_duration_secs("0s").unwrap(), 0);
        assert_eq!(parse_duration_secs(" 15M ").unwrap(), 900);

        for bad in [
            "",
            "   ",
            "abc",
            "-10s",
            "10x",
            "1.5m",
            "s",
            "99999999999999999999w",
        ] {
            assert!(
                parse_duration_secs(bad).is_err(),
                "expected `{bad}` to be rejected"
            );
        }
    }

    #[test]
    fn register_and_reregister_clamps_bounds_enforces_perms_and_bumps_epoch() {
        let tmp = tempfile::tempdir().unwrap();
        let state = tmp.path();

        let mut input = base_register("fleet-soak", 1_700_000_000_000);
        input.interval_secs = 2; // clamped to 10
        input.grace_multiplier = 0.5; // clamped to 1.2
        input.max_strikes = 0; // clamped to 1

        let rec = register(state, input).unwrap();
        assert_eq!(rec.id, "fleet-soak");
        assert_eq!(rec.epoch, 1);
        assert_eq!(rec.status, WatchdogStatus::Active);
        assert_eq!(rec.interval_secs, 10);
        assert!((rec.grace_multiplier - 1.2).abs() < f64::EPSILON);
        assert_eq!(rec.max_strikes, 1);
        assert_eq!(rec.created_at_ms, 1_700_000_000_000);
        assert_eq!(rec.last_heartbeat_ms, Some(1_700_000_000_000));

        // Verify private file and directory permissions.
        let path = registry_path(state);
        let dir_mode = fs::metadata(path.parent().unwrap())
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        let file_mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(dir_mode, 0o700);
        assert_eq!(file_mode, 0o600);

        // Trip breaker on epoch 1, then re-register to verify created_at preserved & state reset.
        let _ = heartbeat(
            state,
            "fleet-soak",
            HeartbeatInput {
                verdict: WatchdogVerdict::Fail,
                summary: Some("probe failed".into()),
                fingerprint: Some("err-1".into()),
                cooldown_secs: DEFAULT_COOLDOWN_SECS,
                expected_epoch: Some(1),
                now_ms: 1_700_000_005_000,
            },
        )
        .unwrap();
        assert_eq!(
            get(state, "fleet-soak").unwrap().unwrap().status,
            WatchdogStatus::CircuitOpen
        );

        let mut re = base_register("fleet-soak", 1_700_000_060_000);
        re.mode = WatchdogMode::Supervisor;
        re.grace_multiplier = 99.0; // clamped to 10.0
        re.max_strikes = 50; // clamped to 20
        let updated = register(state, re).unwrap();
        assert_eq!(updated.epoch, 2);
        assert_eq!(updated.mode, WatchdogMode::Supervisor);
        assert_eq!(updated.status, WatchdogStatus::Active);
        assert_eq!(updated.consecutive_failures, 0);
        assert_eq!(updated.deadman_alerted_at_ms, None);
        assert_eq!(updated.created_at_ms, 1_700_000_000_000);
        assert_eq!(updated.updated_at_ms, 1_700_000_060_000);
        assert!((updated.grace_multiplier - 10.0).abs() < f64::EPSILON);
        assert_eq!(updated.max_strikes, 20);
    }

    #[test]
    fn heartbeat_fencing_rejects_stale_epoch_without_mutating_state() {
        let tmp = tempfile::tempdir().unwrap();
        let state = tmp.path();
        let t0 = 1_700_000_000_000;

        let r1 = register(state, base_register("fleet-soak", t0)).unwrap();
        assert_eq!(r1.epoch, 1);

        let r2 = handoff(
            state,
            "fleet-soak",
            "replacement-slot".into(),
            Some("01JSLOTDEMO000000000000002".into()),
            t0 + 10_000,
        )
        .unwrap();
        assert_eq!(r2.epoch, 2);
        assert_eq!(r2.slot_name.as_deref(), Some("replacement-slot"));

        let err = heartbeat(
            state,
            "fleet-soak",
            HeartbeatInput {
                verdict: WatchdogVerdict::Ok,
                summary: Some("zombie".into()),
                fingerprint: None,
                cooldown_secs: DEFAULT_COOLDOWN_SECS,
                expected_epoch: Some(1),
                now_ms: t0 + 20_000,
            },
        )
        .unwrap_err();
        let fencing = err.downcast_ref::<FencingMismatchError>().unwrap();
        assert_eq!(fencing.expected_epoch, 1);
        assert_eq!(fencing.current_epoch, 2);
        assert!(err.to_string().contains("fencing_rejected"));

        // Verify zombie heartbeat did NOT overwrite timestamps or summary.
        let stored = get(state, "fleet-soak").unwrap().unwrap();
        assert_eq!(stored.last_heartbeat_ms, Some(t0 + 10_000));
        assert_eq!(stored.last_summary, None);

        // Matching epoch succeeds.
        let ok = heartbeat(
            state,
            "fleet-soak",
            HeartbeatInput {
                verdict: WatchdogVerdict::Ok,
                summary: Some("healthy".into()),
                fingerprint: None,
                cooldown_secs: DEFAULT_COOLDOWN_SECS,
                expected_epoch: Some(2),
                now_ms: t0 + 30_000,
            },
        )
        .unwrap();
        assert!(!ok.should_alert);
        assert_eq!(ok.suppress_reason.as_deref(), Some("steady_state_ok"));
        assert!(ok.allow_self_heal);
    }

    #[test]
    fn heartbeat_three_strike_breaker_and_quiet_watchdog_alert_gate() {
        let tmp = tempfile::tempdir().unwrap();
        let state = tmp.path();
        let t0 = 1_700_000_000_000;

        let _ = register(state, base_register("fleet-soak", t0)).unwrap();

        // Steady-state Ok is silent.
        let h1 = heartbeat(
            state,
            "fleet-soak",
            HeartbeatInput {
                verdict: WatchdogVerdict::Ok,
                summary: Some("all green".into()),
                fingerprint: None,
                cooldown_secs: 1_800,
                expected_epoch: Some(1),
                now_ms: t0 + 60_000,
            },
        )
        .unwrap();
        assert!(!h1.should_alert);
        assert_eq!(h1.suppress_reason.as_deref(), Some("steady_state_ok"));
        assert!(!h1.circuit_tripped);
        assert!(h1.allow_self_heal);

        // Strike 1 Fail alerts.
        let f1 = heartbeat(
            state,
            "fleet-soak",
            HeartbeatInput {
                verdict: WatchdogVerdict::Fail,
                summary: Some("dns timeout".into()),
                fingerprint: Some("dns-timeout".into()),
                cooldown_secs: 1_800,
                expected_epoch: Some(1),
                now_ms: t0 + 120_000,
            },
        )
        .unwrap();
        assert!(f1.should_alert);
        assert_eq!(f1.suppress_reason, None);
        assert!(!f1.circuit_tripped);
        assert!(f1.allow_self_heal);
        assert_eq!(f1.record.consecutive_failures, 1);

        // Warn keeps consecutive_failures at 1 (does not reset or trip).
        let w1 = heartbeat(
            state,
            "fleet-soak",
            HeartbeatInput {
                verdict: WatchdogVerdict::Warn,
                summary: Some("high latency".into()),
                fingerprint: Some("high-latency".into()),
                cooldown_secs: 1_800,
                expected_epoch: Some(1),
                now_ms: t0 + 180_000,
            },
        )
        .unwrap();
        assert!(w1.should_alert);
        assert_eq!(w1.record.consecutive_failures, 1);

        // Duplicate Warn fingerprint inside cooldown is suppressed.
        let w2 = heartbeat(
            state,
            "fleet-soak",
            HeartbeatInput {
                verdict: WatchdogVerdict::Warn,
                summary: Some("still high latency".into()),
                fingerprint: Some("high-latency".into()),
                cooldown_secs: 1_800,
                expected_epoch: Some(1),
                now_ms: t0 + 240_000,
            },
        )
        .unwrap();
        assert!(!w2.should_alert);
        assert_eq!(w2.suppress_reason.as_deref(), Some("cooldown_dedup"));
        assert_eq!(w2.record.consecutive_failures, 1);

        // Strike 2 Fail with new fingerprint alerts; Strike 3 with SAME fingerprint
        // inside cooldown STILL alerts because breaker tripped!
        let f2 = heartbeat(
            state,
            "fleet-soak",
            HeartbeatInput {
                verdict: WatchdogVerdict::Fail,
                summary: Some("dns timeout 2".into()),
                fingerprint: Some("dns-timeout".into()),
                cooldown_secs: 1_800,
                expected_epoch: Some(1),
                now_ms: t0 + 300_000,
            },
        )
        .unwrap();
        assert!(f2.should_alert);
        assert_eq!(f2.record.consecutive_failures, 2);
        assert_eq!(f2.record.status, WatchdogStatus::Active);

        let f3 = heartbeat(
            state,
            "fleet-soak",
            HeartbeatInput {
                verdict: WatchdogVerdict::Fail,
                summary: Some("dns timeout 3".into()),
                fingerprint: Some("dns-timeout".into()),
                cooldown_secs: 1_800,
                expected_epoch: Some(1),
                now_ms: t0 + 360_000,
            },
        )
        .unwrap();
        assert!(f3.circuit_tripped);
        assert!(f3.should_alert, "breaker trip must bypass cooldown dedup");
        assert_eq!(f3.suppress_reason, None);
        assert!(!f3.allow_self_heal);
        assert_eq!(f3.record.status, WatchdogStatus::CircuitOpen);
        assert_eq!(f3.record.consecutive_failures, 3);

        // Strike 4 while CircuitOpen is suppressed even with brand-new fingerprint.
        let f4 = heartbeat(
            state,
            "fleet-soak",
            HeartbeatInput {
                verdict: WatchdogVerdict::Fail,
                summary: Some("new error".into()),
                fingerprint: Some("brand-new".into()),
                cooldown_secs: 1_800,
                expected_epoch: Some(1),
                now_ms: t0 + 420_000,
            },
        )
        .unwrap();
        assert!(!f4.circuit_tripped);
        assert!(!f4.should_alert);
        assert_eq!(f4.suppress_reason.as_deref(), Some("circuit_open"));
        assert!(!f4.allow_self_heal);

        // Agent sending Ok/Recovered cannot silently clear CircuitOpen.
        let ok_blocked = heartbeat(
            state,
            "fleet-soak",
            HeartbeatInput {
                verdict: WatchdogVerdict::Ok,
                summary: Some("looks ok".into()),
                fingerprint: None,
                cooldown_secs: 1_800,
                expected_epoch: Some(1),
                now_ms: t0 + 480_000,
            },
        )
        .unwrap();
        assert_eq!(ok_blocked.record.status, WatchdogStatus::CircuitOpen);
        assert_eq!(ok_blocked.record.consecutive_failures, 0);
        assert!(!ok_blocked.should_alert);
        assert_eq!(ok_blocked.suppress_reason.as_deref(), Some("circuit_open"));
        assert!(!ok_blocked.allow_self_heal);

        // resume without --reset-breaker fails; with --reset-breaker restores Active & bumps epoch.
        assert!(resume(state, "fleet-soak", false, t0 + 500_000).is_err());
        let resumed = resume(state, "fleet-soak", true, t0 + 500_000).unwrap();
        assert_eq!(resumed.status, WatchdogStatus::Active);
        assert_eq!(resumed.epoch, 2);
        assert_eq!(resumed.consecutive_failures, 0);
    }

    #[test]
    fn heartbeat_closed_loop_recovery_clears_fingerprint_and_alerts_once() {
        let tmp = tempfile::tempdir().unwrap();
        let state = tmp.path();
        let t0 = 1_700_000_000_000;
        let _ = register(state, base_register("fleet-soak", t0)).unwrap();

        let fail = heartbeat(
            state,
            "fleet-soak",
            HeartbeatInput {
                verdict: WatchdogVerdict::Fail,
                summary: Some("down".into()),
                fingerprint: Some("svc-down".into()),
                cooldown_secs: 1_800,
                expected_epoch: Some(1),
                now_ms: t0 + 10_000,
            },
        )
        .unwrap();
        assert!(fail.should_alert);

        // Ok immediately after Fail emits closed-loop recovery alert & clears fingerprint.
        let recov = heartbeat(
            state,
            "fleet-soak",
            HeartbeatInput {
                verdict: WatchdogVerdict::Ok,
                summary: Some("back up".into()),
                fingerprint: None,
                cooldown_secs: 1_800,
                expected_epoch: Some(1),
                now_ms: t0 + 20_000,
            },
        )
        .unwrap();
        assert!(recov.should_alert);
        assert_eq!(recov.suppress_reason, None);
        assert_eq!(recov.record.last_alert_fingerprint, None);
        assert_eq!(recov.record.consecutive_failures, 0);

        // Subsequent Ok is silent steady state.
        let steady = heartbeat(
            state,
            "fleet-soak",
            HeartbeatInput {
                verdict: WatchdogVerdict::Ok,
                summary: Some("still up".into()),
                fingerprint: None,
                cooldown_secs: 1_800,
                expected_epoch: Some(1),
                now_ms: t0 + 30_000,
            },
        )
        .unwrap();
        assert!(!steady.should_alert);
        assert_eq!(steady.suppress_reason.as_deref(), Some("steady_state_ok"));

        // Same failure fingerprint alerts immediately after a clean recovery.
        let fail_again = heartbeat(
            state,
            "fleet-soak",
            HeartbeatInput {
                verdict: WatchdogVerdict::Fail,
                summary: Some("down again".into()),
                fingerprint: Some("svc-down".into()),
                cooldown_secs: 1_800,
                expected_epoch: Some(1),
                now_ms: t0 + 40_000,
            },
        )
        .unwrap();
        assert!(fail_again.should_alert);
    }

    #[test]
    fn pause_complete_remove_and_deadman_switch_lifecycle() {
        let tmp = tempfile::tempdir().unwrap();
        let state = tmp.path();
        let t0 = 1_700_000_000_000;

        // No registry yet -> 0 events, zero files created.
        assert!(evaluate_deadman(state, t0).unwrap().is_empty());
        assert!(!registry_path(state).exists());

        let mut input = base_register("fleet-soak", t0);
        input.interval_secs = 60;
        input.grace_multiplier = 2.5; // deadline = 150s = 150_000ms
        let _ = register(state, input).unwrap();

        // At +150s exact boundary -> not overdue (must strictly exceed deadline).
        assert!(evaluate_deadman(state, t0 + 150_000).unwrap().is_empty());

        // At +151s -> transitions to Stale and emits 1 event.
        let evs1 = evaluate_deadman(state, t0 + 151_000).unwrap();
        assert_eq!(evs1.len(), 1);
        assert_eq!(evs1[0].id, "fleet-soak");
        assert_eq!(evs1[0].age_secs, 151);
        assert_eq!(evs1[0].deadline_secs, 150);

        let stale_rec = get(state, "fleet-soak").unwrap().unwrap();
        assert_eq!(stale_rec.status, WatchdogStatus::Stale);
        assert_eq!(stale_rec.deadman_alerted_at_ms, Some(t0 + 151_000));

        // Repeat deadman evaluation suppresses duplicate alerts.
        assert!(evaluate_deadman(state, t0 + 300_000).unwrap().is_empty());

        // Fresh heartbeat recovers Stale -> Active, emits recovery alert, clears deadman marker.
        let hb = heartbeat(
            state,
            "fleet-soak",
            HeartbeatInput {
                verdict: WatchdogVerdict::Ok,
                summary: Some("back online".into()),
                fingerprint: None,
                cooldown_secs: 1_800,
                expected_epoch: Some(1),
                now_ms: t0 + 310_000,
            },
        )
        .unwrap();
        assert!(hb.should_alert);
        assert_eq!(hb.record.status, WatchdogStatus::Active);
        assert_eq!(hb.record.deadman_alerted_at_ms, None);

        // Overdue again in a new episode -> emits 1 event again!
        let evs2 = evaluate_deadman(state, t0 + 310_000 + 200_000).unwrap();
        assert_eq!(evs2.len(), 1);
        assert_eq!(evs2[0].age_secs, 200);

        // Pause -> rejects heartbeats and deadman ignores paused watchdogs.
        let paused = pause(state, "fleet-soak", t0 + 600_000).unwrap();
        assert_eq!(paused.status, WatchdogStatus::Paused);
        assert!(heartbeat(
            state,
            "fleet-soak",
            HeartbeatInput {
                verdict: WatchdogVerdict::Ok,
                summary: None,
                fingerprint: None,
                cooldown_secs: 1_800,
                expected_epoch: None,
                now_ms: t0 + 610_000,
            },
        )
        .is_err());
        assert!(evaluate_deadman(state, t0 + 999_000).unwrap().is_empty());

        // Resume -> bumps epoch to 2 and becomes Active.
        let resumed = resume(state, "fleet-soak", false, t0 + 1_000_000).unwrap();
        assert_eq!(resumed.epoch, 2);
        assert_eq!(resumed.status, WatchdogStatus::Active);

        // Complete -> rejects heartbeats & deadman ignores completed watchdogs.
        let done = complete(
            state,
            "fleet-soak",
            Some("finished soak".into()),
            t0 + 1_010_000,
        )
        .unwrap();
        assert_eq!(done.status, WatchdogStatus::Completed);
        assert_eq!(done.last_summary.as_deref(), Some("finished soak"));
        assert!(evaluate_deadman(state, t0 + 5_000_000).unwrap().is_empty());

        // Remove returns true once, then false.
        assert!(remove(state, "fleet-soak").unwrap());
        assert!(!remove(state, "fleet-soak").unwrap());
        assert!(list(state).unwrap().is_empty());
    }

    #[test]
    fn symlink_at_registry_path_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let state = tmp.path();
        let decoy = tmp.path().join("decoy.json");
        fs::write(&decoy, "{}").unwrap();
        let wdir = state.join(WATCHDOGS_DIR);
        fs::create_dir_all(&wdir).unwrap();
        symlink(&decoy, registry_path(state)).unwrap();

        assert!(list(state).is_err());
        assert!(evaluate_deadman(state, 1_700_000_000_000).is_err());
        assert!(register(state, base_register("fleet-soak", 1_700_000_000_000)).is_err());
    }
}
