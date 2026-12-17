//! Turn taint ledger (`<state>/daemon/turn-taint.json`) and single-turn Step-Up
//! approval state machine (`<state>/daemon/step-up/<id>.json`) (T4.3).
//!
//! Security & durability invariants:
//! - Both `turn-taint.json` and `step-up/<id>.json` live strictly under
//!   `<state>/daemon/` (outside Moss's home directory) so agents and workers
//!   can never forge approvals or clear turn taint.
//! - Every directory check and file operation uses `symlink_metadata` +
//!   `O_NOFOLLOW` + `0o600` files / `0o700` dirs; symlinks at any component are
//!   refused fail-closed.
//! - State transitions under `<state>/daemon/step-up/` are serialized with an
//!   exclusive advisory `flock` on `<state>/daemon/step-up/.lock` and persisted
//!   atomically via `O_CREAT | O_EXCL | O_NOFOLLOW` temp files + `sync_all` +
//!   `rename`.
//! - Approval requires an exact configured Owner match, pending status,
//!   unexpired 300-second window (`STEP_UP_TIMEOUT_SECS = 300`), and optional
//!   cryptographic action-digest prefix verification (>= 16 hex chars).
//! - Consumption (`consume_approved_for_action`) matches exact `turn_id`,
//!   `action_kind`, and full SHA-256 `action_digest`, flipping `Approved` to
//!   `Consumed` atomically so every approval is strictly single-use.

use std::fmt;
use std::fs::{DirBuilder, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

use crate::slack::policy::sanitize_outbound;
use crate::slack::routing::{validate_channel_id, validate_thread_ts};

/// Fail-closed lifetime of a pending/approved Step-Up request (5 minutes).
pub const STEP_UP_TIMEOUT_SECS: i64 = 300;
/// Fail-closed lifetime of a Step-Up request in milliseconds.
pub const STEP_UP_TIMEOUT_MS: i64 = STEP_UP_TIMEOUT_SECS * 1000;
/// Default retention window (24 hours) before terminal/expired `step-up/*.json`
/// records are pruned from disk.
pub const STEP_UP_TERMINAL_RETENTION_MS: i64 = 24 * 60 * 60 * 1000;
/// Subdirectory under `<state>/daemon/` holding Step-Up approval records.
pub const STEP_UP_DIR: &str = "step-up";
/// Subdirectory under `<state>/daemon/` holding per-plane turn taint ledgers.
pub const TURN_TAINT_DIR: &str = "taint";
/// Legacy single-file turn taint ledger under `<state>/daemon/` (read/cleared as
/// fallback for [`OWNER_MAIN_PLANE`]).
pub const TURN_TAINT_FILE: &str = "turn-taint.json";
/// Canonical plane slug for Plane A (`OwnerMain`).
pub const OWNER_MAIN_PLANE: &str = "owner-main";
/// Minimum hex prefix length verified on Slack interactive Step-Up payloads.
pub const STEP_UP_DIGEST_PREFIX_LEN: usize = 16;

const STEP_UP_LOCK_FILENAME: &str = ".lock";
const MAX_SUMMARY_CHARS: usize = 240;
const MAX_REASON_CHARS: usize = 240;
const MAX_SOURCE_CHARS: usize = 160;
const MAX_TAINT_SOURCES: usize = 16;
const MAX_ID_LEN: usize = 64;
const MAX_TURN_ID_LEN: usize = 128;
const MAX_PLANE_LEN: usize = 96;
const MAX_FILE_BYTES: usize = 64 * 1024;

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

// ---------------------------------------------------------------- Turn taint ledger

/// Persisted daemon record indicating untrusted content entered the current turn.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnTaint {
    pub turn_id: String,
    pub plane: String,
    pub tainted_at_ms: i64,
    #[serde(default)]
    pub sources: Vec<String>,
}

/// Derive the isolated turn-taint plane slug for a Moss home directory.
///
/// - Plane B channel worker homes (`<...>/workers/<cid>`) map to `"channel-<sanitized_cid>"`.
/// - Plane A (`OwnerMain`) and all other paths map to [`OWNER_MAIN_PLANE`] (`"owner-main"`).
pub fn plane_slug_for_home(home: &Path) -> String {
    let mut parts: Vec<String> = Vec::new();
    for comp in home.components() {
        match comp {
            std::path::Component::Normal(s) => {
                parts.push(s.to_string_lossy().into_owned());
            }
            std::path::Component::ParentDir => {
                parts.pop();
            }
            _ => {}
        }
    }
    if parts.len() >= 2 && parts[parts.len() - 2].eq_ignore_ascii_case("workers") {
        let sanitized = sanitize_plane_slug_component(&parts[parts.len() - 1]);
        if !sanitized.is_empty() {
            return format!("channel-{sanitized}");
        }
    }
    if let Some(cid) = parts
        .windows(3)
        .find(|w| w[0].eq_ignore_ascii_case("moss") && w[1].eq_ignore_ascii_case("workers"))
        .map(|w| &w[2])
    {
        let sanitized = sanitize_plane_slug_component(cid);
        if !sanitized.is_empty() {
            return format!("channel-{sanitized}");
        }
    }
    OWNER_MAIN_PLANE.to_string()
}

/// `<state>/daemon/taint/`.
pub fn turn_taint_dir(state_dir: &Path) -> PathBuf {
    crate::daemon::Paths::new(state_dir)
        .dir
        .join(TURN_TAINT_DIR)
}

/// `<state>/daemon/taint/<plane_slug>.json`.
pub fn turn_taint_path_for_plane(state_dir: &Path, plane_slug: &str) -> Result<PathBuf> {
    let slug = validate_plane_slug(plane_slug)?;
    Ok(turn_taint_dir(state_dir).join(format!("{slug}.json")))
}

/// `<state>/daemon/taint/owner-main.json` (the OwnerMain turn taint ledger).
pub fn turn_taint_path(state_dir: &Path) -> PathBuf {
    turn_taint_dir(state_dir).join(format!("{OWNER_MAIN_PLANE}.json"))
}

fn legacy_turn_taint_path(state_dir: &Path) -> PathBuf {
    crate::daemon::Paths::new(state_dir)
        .dir
        .join(TURN_TAINT_FILE)
}

/// `<state>/daemon/step-up/`.
pub fn step_up_dir(state_dir: &Path) -> PathBuf {
    crate::daemon::Paths::new(state_dir).dir.join(STEP_UP_DIR)
}

/// Atomically persist `<state>/daemon/taint/<plane_slug>.json` (`0o600`,
/// `O_NOFOLLOW`), sanitizing source labels and refusing symlinks at every
/// path component.
pub fn record_turn_taint_for_plane(
    state_dir: &Path,
    plane_slug: &str,
    taint: &TurnTaint,
) -> Result<()> {
    let slug = validate_plane_slug(plane_slug)?;
    let clean = sanitize_turn_taint(taint)?;
    let taint_dir = ensure_taint_dir_no_symlink(state_dir)?;
    if slug == OWNER_MAIN_PLANE {
        let _ = refuse_symlink_at(&legacy_turn_taint_path(state_dir), false)?;
    }
    let mut text = serde_json::to_string_pretty(&clean).context("serialize turn taint JSON")?;
    text.push('\n');
    write_atomic_no_follow(&taint_dir, &format!("{slug}.json"), text.as_bytes())
}

/// Atomically persist the OwnerMain turn taint ledger (`0o600`, `O_NOFOLLOW`).
pub fn record_turn_taint(state_dir: &Path, taint: &TurnTaint) -> Result<()> {
    record_turn_taint_for_plane(state_dir, OWNER_MAIN_PLANE, taint)
}

/// Read `<state>/daemon/taint/<plane_slug>.json` strictly with `O_NOFOLLOW`.
///
/// For [`OWNER_MAIN_PLANE`], falls back to the legacy `<state>/daemon/turn-taint.json`
/// if the per-plane file does not exist (refusing symlinks on both paths).
/// Returns `Ok(None)` when no taint record exists for `plane_slug`.
pub fn read_turn_taint_for_plane(state_dir: &Path, plane_slug: &str) -> Result<Option<TurnTaint>> {
    let slug = validate_plane_slug(plane_slug)?;
    if !state_dir.is_absolute() {
        bail!("{}", crate::store_dir::NOT_ABSOLUTE);
    }
    if !refuse_symlink_at(state_dir, true)? {
        return Ok(None);
    }
    let daemon_dir = crate::daemon::Paths::new(state_dir).dir;
    if !refuse_symlink_at(&daemon_dir, true)? {
        return Ok(None);
    }
    let taint_dir = daemon_dir.join(TURN_TAINT_DIR);
    if refuse_symlink_at(&taint_dir, true)? {
        let target = taint_dir.join(format!("{slug}.json"));
        if let Some(raw) = read_file_no_follow(&target, MAX_FILE_BYTES)? {
            let parsed: TurnTaint =
                serde_json::from_str(&raw).with_context(|| format!("parse {slug}.json"))?;
            if slug == OWNER_MAIN_PLANE {
                let _ = refuse_symlink_at(&daemon_dir.join(TURN_TAINT_FILE), false)?;
            }
            return Ok(Some(sanitize_turn_taint(&parsed)?));
        }
    }
    if slug == OWNER_MAIN_PLANE {
        let legacy = daemon_dir.join(TURN_TAINT_FILE);
        if let Some(raw) = read_file_no_follow(&legacy, MAX_FILE_BYTES)? {
            let parsed: TurnTaint =
                serde_json::from_str(&raw).context("parse legacy turn-taint.json")?;
            return Ok(Some(sanitize_turn_taint(&parsed)?));
        }
    }
    Ok(None)
}

/// Read the OwnerMain turn taint ledger strictly with `O_NOFOLLOW`.
/// Returns `Ok(None)` when the taint file does not exist.
pub fn read_turn_taint(state_dir: &Path) -> Result<Option<TurnTaint>> {
    read_turn_taint_for_plane(state_dir, OWNER_MAIN_PLANE)
}

/// Daemon-only clear of `<state>/daemon/taint/<plane_slug>.json` on genuine turn end.
///
/// For [`OWNER_MAIN_PLANE`], clears both matching `<state>/daemon/taint/owner-main.json`
/// and any matching legacy `<state>/daemon/turn-taint.json`. Refuses symlinks at every
/// path component.
pub fn clear_turn_taint_for_plane(
    state_dir: &Path,
    plane_slug: &str,
    expected_turn_id: Option<&str>,
) -> Result<bool> {
    let slug = validate_plane_slug(plane_slug)?;
    if !state_dir.is_absolute() {
        bail!("{}", crate::store_dir::NOT_ABSOLUTE);
    }
    if !refuse_symlink_at(state_dir, true)? {
        return Ok(false);
    }
    let daemon_dir = crate::daemon::Paths::new(state_dir).dir;
    if !refuse_symlink_at(&daemon_dir, true)? {
        return Ok(false);
    }
    let mut removed = false;
    let taint_dir = daemon_dir.join(TURN_TAINT_DIR);
    if refuse_symlink_at(&taint_dir, true)? {
        let target = taint_dir.join(format!("{slug}.json"));
        if clear_single_taint_file(&target, expected_turn_id)? {
            removed = true;
        }
    }
    if slug == OWNER_MAIN_PLANE {
        let legacy = daemon_dir.join(TURN_TAINT_FILE);
        if clear_single_taint_file(&legacy, expected_turn_id)? {
            removed = true;
        }
    }
    Ok(removed)
}

/// Daemon-only clear of the OwnerMain turn taint ledger on genuine turn end.
pub fn clear_turn_taint(state_dir: &Path, expected_turn_id: Option<&str>) -> Result<bool> {
    clear_turn_taint_for_plane(state_dir, OWNER_MAIN_PLANE, expected_turn_id)
}

/// Returns `true` if a turn taint record is active for `plane_slug` (or
/// fail-closed `true` if its taint file is tampered/corrupted/symlinked).
pub fn is_turn_tainted_for_plane(state_dir: &Path, plane_slug: &str) -> bool {
    matches!(
        read_turn_taint_for_plane(state_dir, plane_slug),
        Ok(Some(_)) | Err(_)
    )
}

/// Returns `true` if an OwnerMain turn taint record is active (or fail-closed
/// `true` if tampered/corrupted/symlinked).
pub fn is_turn_tainted(state_dir: &Path) -> bool {
    is_turn_tainted_for_plane(state_dir, OWNER_MAIN_PLANE)
}

fn clear_single_taint_file(target: &Path, expected_turn_id: Option<&str>) -> Result<bool> {
    if !refuse_symlink_at(target, false)? {
        return Ok(false);
    }
    if let Some(expected) = expected_turn_id {
        let Some(raw) = read_file_no_follow(target, MAX_FILE_BYTES)? else {
            return Ok(false);
        };
        let parsed: TurnTaint =
            serde_json::from_str(&raw).with_context(|| format!("parse {}", target.display()))?;
        if parsed.turn_id != expected.trim() {
            return Ok(false);
        }
    }
    if !refuse_symlink_at(target, false)? {
        return Ok(false);
    }
    match std::fs::remove_file(target) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e).with_context(|| format!("remove {}", target.display())),
    }
}

// ---------------------------------------------------------------- Step-Up types

/// Sensitive action category guarded by single-turn Step-Up approval.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepUpActionKind {
    SensitiveWrite,
    PrivilegedShell,
    MossAct,
    ExternalDelivery,
    SessionGrant,
}

impl StepUpActionKind {
    pub fn as_str(self) -> &'static str {
        match self {
            StepUpActionKind::SensitiveWrite => "sensitive_write",
            StepUpActionKind::PrivilegedShell => "privileged_shell",
            StepUpActionKind::MossAct => "moss_act",
            StepUpActionKind::ExternalDelivery => "external_delivery",
            StepUpActionKind::SessionGrant => "session_grant",
        }
    }

    /// Human-readable Chinese label for Slack Step-Up Block Kit cards.
    pub fn label_zh(self) -> &'static str {
        match self {
            StepUpActionKind::SensitiveWrite => "敏感文件写入",
            StepUpActionKind::PrivilegedShell => "高权限命令",
            StepUpActionKind::MossAct => "会话控制操作",
            StepUpActionKind::ExternalDelivery => "对外消息投递",
            StepUpActionKind::SessionGrant => "会话临时授权",
        }
    }

    /// Human-readable English label for Slack Step-Up Block Kit cards.
    pub fn label_en(self) -> &'static str {
        match self {
            StepUpActionKind::SensitiveWrite => "sensitive file change",
            StepUpActionKind::PrivilegedShell => "privileged terminal command",
            StepUpActionKind::MossAct => "session control action",
            StepUpActionKind::ExternalDelivery => "external message delivery",
            StepUpActionKind::SessionGrant => "temporary session grant",
        }
    }

    /// Localized human-readable label for Slack Step-Up Block Kit cards.
    pub fn label(self, zh: bool) -> &'static str {
        if zh {
            self.label_zh()
        } else {
            self.label_en()
        }
    }
}

impl fmt::Display for StepUpActionKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Lifecycle state of a [`StepUpRequest`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepUpStatus {
    Pending,
    Approved,
    Denied,
    Expired,
    Consumed,
}

impl StepUpStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            StepUpStatus::Pending => "pending",
            StepUpStatus::Approved => "approved",
            StepUpStatus::Denied => "denied",
            StepUpStatus::Expired => "expired",
            StepUpStatus::Consumed => "consumed",
        }
    }
}

/// High-level evaluation outcome for a [`StepUpRequest`] at a given timestamp.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "decision", rename_all = "snake_case")]
pub enum StepUpDecision {
    Pending {
        request_id: String,
        expires_at_ms: i64,
    },
    Approved {
        request_id: String,
        decided_by: String,
        decided_at_ms: i64,
    },
    Denied {
        request_id: String,
        decided_by: String,
        reason: String,
    },
    Expired {
        request_id: String,
        expires_at_ms: i64,
    },
    Consumed {
        request_id: String,
        decided_by: Option<String>,
    },
}

/// Persisted Step-Up approval request stored at `<state>/daemon/step-up/<id>.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepUpRequest {
    pub id: String,
    pub turn_id: String,
    pub action_kind: StepUpActionKind,
    pub action_summary: String,
    pub action_digest: String,
    #[serde(default)]
    pub taint_sources: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin_channel: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin_thread_ts: Option<String>,
    pub created_at_ms: i64,
    pub expires_at_ms: i64,
    pub status: StepUpStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decided_by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decided_at_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decision_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pushed_message_ts: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pushed_channel_id: Option<String>,
    /// Parent thread timestamp where the Step-Up card was posted (e.g. Owner's active
    /// Assistant DM thread), or `None` when posted at DM root.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pushed_thread_ts: Option<String>,
}

impl StepUpRequest {
    /// True once `now_ms` has reached or passed `expires_at_ms` (Fail-Closed).
    pub fn is_expired(&self, now_ms: i64) -> bool {
        now_ms >= self.expires_at_ms
    }

    /// Lowercase 16-hex-char action digest prefix embedded in Slack button values.
    pub fn digest_prefix(&self) -> String {
        self.action_digest
            .trim()
            .chars()
            .filter(char::is_ascii_hexdigit)
            .take(STEP_UP_DIGEST_PREFIX_LEN)
            .collect::<String>()
            .to_ascii_lowercase()
    }

    /// Evaluate the effective [`StepUpDecision`] at `now_ms` (Fail-Closed on expiry).
    pub fn decision(&self, now_ms: i64) -> StepUpDecision {
        match self.status {
            StepUpStatus::Pending => {
                if self.is_expired(now_ms) {
                    StepUpDecision::Expired {
                        request_id: self.id.clone(),
                        expires_at_ms: self.expires_at_ms,
                    }
                } else {
                    StepUpDecision::Pending {
                        request_id: self.id.clone(),
                        expires_at_ms: self.expires_at_ms,
                    }
                }
            }
            StepUpStatus::Approved => {
                if self.is_expired(now_ms) {
                    StepUpDecision::Expired {
                        request_id: self.id.clone(),
                        expires_at_ms: self.expires_at_ms,
                    }
                } else {
                    StepUpDecision::Approved {
                        request_id: self.id.clone(),
                        decided_by: self.decided_by.clone().unwrap_or_default(),
                        decided_at_ms: self.decided_at_ms.unwrap_or(self.created_at_ms),
                    }
                }
            }
            StepUpStatus::Denied => StepUpDecision::Denied {
                request_id: self.id.clone(),
                decided_by: self.decided_by.clone().unwrap_or_default(),
                reason: self.decision_reason.clone().unwrap_or_default(),
            },
            StepUpStatus::Expired => StepUpDecision::Expired {
                request_id: self.id.clone(),
                expires_at_ms: self.expires_at_ms,
            },
            StepUpStatus::Consumed => StepUpDecision::Consumed {
                request_id: self.id.clone(),
                decided_by: self.decided_by.clone(),
            },
        }
    }
}

/// Validate a Step-Up request ID used as `<id>.json` inside `<state>/daemon/step-up/`.
pub fn validate_request_id(raw: &str) -> Result<&str> {
    if raw.is_empty() || raw.len() > MAX_ID_LEN {
        bail!("step-up request id must be 1..={MAX_ID_LEN} ASCII characters");
    }
    let bytes = raw.as_bytes();
    if !bytes[0].is_ascii_alphanumeric() {
        bail!("step-up request id `{raw}` must start with an ASCII letter or digit");
    }
    if !bytes
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || *b == b'-' || *b == b'_')
    {
        bail!("step-up request id `{raw}` contains invalid characters");
    }
    Ok(raw)
}

/// Compute a canonical, collision-free SHA-256 hex digest binding a Step-Up
/// request to `(turn_id, action_kind, canonical_payload)`.
pub fn compute_action_digest(
    turn_id: &str,
    kind: StepUpActionKind,
    canonical_payload: &str,
) -> String {
    let mut buf = Vec::with_capacity(turn_id.len() + canonical_payload.len() + 48);
    buf.extend_from_slice(b"moss-step-up-v1\0");
    buf.extend_from_slice(&(turn_id.len() as u64).to_be_bytes());
    buf.extend_from_slice(turn_id.as_bytes());
    buf.push(0);
    buf.extend_from_slice(kind.as_str().as_bytes());
    buf.push(0);
    buf.extend_from_slice(&(canonical_payload.len() as u64).to_be_bytes());
    buf.extend_from_slice(canonical_payload.as_bytes());
    crate::brain::snapshot::sha256_hex(&buf)
}

/// Daemon-owned, `flock`-serialized store for single-turn Step-Up approval
/// records under `<state>/daemon/step-up/`.
pub struct StepUpStore;

impl StepUpStore {
    /// Compute the canonical SHA-256 hex digest binding `(turn_id, kind, canonical_payload)`.
    pub fn compute_action_digest(
        turn_id: &str,
        kind: StepUpActionKind,
        canonical_payload: &str,
    ) -> String {
        compute_action_digest(turn_id, kind, canonical_payload)
    }

    /// Create and atomically persist a new `Pending` Step-Up approval request
    /// expiring after [`STEP_UP_TIMEOUT_MS`] (300 seconds).
    #[allow(clippy::too_many_arguments)]
    pub fn create_request(
        state_dir: &Path,
        turn_id: &str,
        kind: StepUpActionKind,
        summary: &str,
        canonical_payload: &str,
        taint_sources: Vec<String>,
        origin_channel: Option<&str>,
        origin_thread_ts: Option<&str>,
        now_ms: i64,
    ) -> Result<StepUpRequest> {
        let turn_id = validate_turn_id(turn_id)?;
        let origin_channel = validate_opt_channel(origin_channel)?;
        let origin_thread_ts = validate_opt_thread_ts(origin_thread_ts)?;

        let id = ulid::Ulid::generate().to_string();
        let action_digest = compute_action_digest(turn_id, kind, canonical_payload);
        let action_summary = sanitize_bounded_line(summary, MAX_SUMMARY_CHARS);
        let taint_sources = sanitize_sources(&taint_sources);

        let req = StepUpRequest {
            id,
            turn_id: turn_id.to_string(),
            action_kind: kind,
            action_summary,
            action_digest,
            taint_sources,
            origin_channel,
            origin_thread_ts,
            created_at_ms: now_ms,
            expires_at_ms: now_ms.saturating_add(STEP_UP_TIMEOUT_MS),
            status: StepUpStatus::Pending,
            decided_by: None,
            decided_at_ms: None,
            decision_reason: None,
            pushed_message_ts: None,
            pushed_channel_id: None,
            pushed_thread_ts: None,
        };

        let dir = ensure_step_up_dir_no_symlink(state_dir)?;
        let _lock = acquire_dir_lock(&dir)?;
        write_request_json(&dir, &req)?;
        Ok(req)
    }

    /// Load a single [`StepUpRequest`] by ID without following symlinks.
    pub fn load_request(state_dir: &Path, id: &str) -> Result<Option<StepUpRequest>> {
        let id = validate_request_id(id)?;
        let Some(dir) = verify_existing_step_up_dir(state_dir)? else {
            return Ok(None);
        };
        read_request_in_dir(&dir, id)
    }

    /// List all still-active `Pending` requests, automatically transitioning any
    /// request with `now_ms >= expires_at_ms` to [`StepUpStatus::Expired`] on disk.
    pub fn list_pending(state_dir: &Path, now_ms: i64) -> Result<Vec<StepUpRequest>> {
        Self::list_pending_and_newly_expired(state_dir, now_ms).map(|(pending, _)| pending)
    }

    /// List all still-active `Pending` requests AND return any `Pending` requests
    /// that transitioned to [`StepUpStatus::Expired`] during this scan so the Slack
    /// bridge can refresh their approval cards via `chat.update` (removing stale buttons).
    pub fn list_pending_and_newly_expired(
        state_dir: &Path,
        now_ms: i64,
    ) -> Result<(Vec<StepUpRequest>, Vec<StepUpRequest>)> {
        let Some(dir) = verify_existing_step_up_dir(state_dir)? else {
            return Ok((Vec::new(), Vec::new()));
        };
        let _lock = acquire_dir_lock(&dir)?;
        let mut pending = Vec::new();
        let mut newly_expired = Vec::new();
        for entry in std::fs::read_dir(&dir)
            .with_context(|| format!("read step-up directory {}", dir.display()))?
        {
            let entry = entry?;
            let fname = entry.file_name();
            let Some(name) = fname.to_str() else {
                continue;
            };
            if name.starts_with('.') || !name.ends_with(".json") {
                continue;
            }
            let path = entry.path();
            let meta = std::fs::symlink_metadata(&path)
                .with_context(|| format!("inspect {}", path.display()))?;
            if meta.file_type().is_symlink() {
                bail!(
                    "refusing symbolic link in step-up store: {}",
                    path.display()
                );
            }
            if !meta.file_type().is_file() {
                continue;
            }
            let Some(stem) = name.strip_suffix(".json") else {
                continue;
            };
            if validate_request_id(stem).is_err() {
                continue;
            }
            let Some(mut req) = read_request_in_dir(&dir, stem)? else {
                continue;
            };
            if req.status != StepUpStatus::Pending {
                continue;
            }
            if req.is_expired(now_ms) {
                req.status = StepUpStatus::Expired;
                req.decided_at_ms = Some(now_ms);
                req.decision_reason = Some("expired".into());
                write_request_json(&dir, &req)?;
                newly_expired.push(req);
                continue;
            }
            pending.push(req);
        }
        pending.sort_by(|a, b| {
            a.created_at_ms
                .cmp(&b.created_at_ms)
                .then_with(|| a.id.cmp(&b.id))
        });
        newly_expired.sort_by(|a, b| {
            a.created_at_ms
                .cmp(&b.created_at_ms)
                .then_with(|| a.id.cmp(&b.id))
        });
        Ok((pending, newly_expired))
    }

    /// Delete terminal/expired `step-up/*.json` files whose resolution or expiry
    /// timestamp is older than `retention_ms` before `now_ms`, keeping `<state>/daemon/step-up/`
    /// bounded so periodic scans stay fast. Active non-expired `Pending`/`Approved`
    /// records are never pruned.
    pub fn prune_terminal(state_dir: &Path, now_ms: i64, retention_ms: i64) -> Result<usize> {
        let Some(dir) = verify_existing_step_up_dir(state_dir)? else {
            return Ok(0);
        };
        let _lock = acquire_dir_lock(&dir)?;
        let retention = retention_ms.max(0);
        let mut pruned = 0usize;
        for entry in std::fs::read_dir(&dir)
            .with_context(|| format!("read step-up directory {}", dir.display()))?
        {
            let entry = entry?;
            let fname = entry.file_name();
            let Some(name) = fname.to_str() else {
                continue;
            };
            if name.starts_with('.') || !name.ends_with(".json") {
                continue;
            }
            let path = entry.path();
            let meta = std::fs::symlink_metadata(&path)
                .with_context(|| format!("inspect {}", path.display()))?;
            if meta.file_type().is_symlink() {
                bail!(
                    "refusing symbolic link in step-up store: {}",
                    path.display()
                );
            }
            if !meta.file_type().is_file() {
                continue;
            }
            let Some(stem) = name.strip_suffix(".json") else {
                continue;
            };
            if validate_request_id(stem).is_err() {
                continue;
            }
            let Some(req) = read_request_in_dir(&dir, stem)? else {
                continue;
            };
            let is_terminal = match req.status {
                StepUpStatus::Denied | StepUpStatus::Expired | StepUpStatus::Consumed => true,
                StepUpStatus::Approved => req.is_expired(now_ms),
                StepUpStatus::Pending => false,
            };
            if !is_terminal {
                continue;
            }
            let terminal_ref_ms = req
                .decided_at_ms
                .unwrap_or(req.expires_at_ms)
                .max(req.expires_at_ms);
            if now_ms.saturating_sub(terminal_ref_ms) >= retention
                && std::fs::remove_file(&path).is_ok()
            {
                pruned += 1;
            }
        }
        Ok(pruned)
    }

    /// Record the Slack channel and message timestamp where the Step-Up card was posted
    /// (at channel/DM root).
    pub fn mark_pushed(
        state_dir: &Path,
        id: &str,
        channel_id: &str,
        message_ts: &str,
    ) -> Result<()> {
        Self::mark_pushed_in_thread(state_dir, id, channel_id, message_ts, None)
    }

    /// Record the Slack channel, card message timestamp, and optional parent thread
    /// timestamp where the Step-Up card was posted.
    pub fn mark_pushed_in_thread(
        state_dir: &Path,
        id: &str,
        channel_id: &str,
        message_ts: &str,
        thread_ts: Option<&str>,
    ) -> Result<()> {
        let id = validate_request_id(id)?;
        let channel = channel_id.trim();
        let ts = message_ts.trim();
        validate_channel_id(channel)?;
        validate_thread_ts(ts)?;
        let clean_thread = match thread_ts.map(str::trim).filter(|s| !s.is_empty()) {
            Some(t) => {
                validate_thread_ts(t)?;
                Some(t.to_string())
            }
            None => None,
        };

        let Some(dir) = verify_existing_step_up_dir(state_dir)? else {
            bail!("step-up request `{id}` not found");
        };
        let _lock = acquire_dir_lock(&dir)?;
        let mut req = read_request_in_dir(&dir, id)?
            .ok_or_else(|| anyhow::anyhow!("step-up request `{id}` not found"))?;
        req.pushed_channel_id = Some(channel.to_string());
        req.pushed_message_ts = Some(ts.to_string());
        req.pushed_thread_ts = clean_thread;
        write_request_json(&dir, &req)
    }

    /// Fail-Closed Owner approval of a `Pending` Step-Up request.
    ///
    /// Enforces:
    /// 1. `actor_user_id == owner_user_id && !owner_user_id.is_empty()` (non-Owner always denied).
    /// 2. `req.status == StepUpStatus::Pending` (cannot re-approve denied/expired/consumed).
    /// 3. `now_ms < req.expires_at_ms` (past 300s transitions to `Expired` and returns `Err`).
    /// 4. Optional `expected_digest_prefix` (>= 16 hex chars) matches `req.action_digest`
    ///    using constant-time byte comparison.
    pub fn approve_verified(
        state_dir: &Path,
        id: &str,
        expected_digest_prefix: Option<&str>,
        actor_user_id: &str,
        owner_user_id: &str,
        now_ms: i64,
    ) -> Result<StepUpRequest> {
        let actor = verify_owner_actor(actor_user_id, owner_user_id)?;
        let id = validate_request_id(id)?;

        let Some(dir) = verify_existing_step_up_dir(state_dir)? else {
            bail!("step-up request `{id}` not found");
        };
        let _lock = acquire_dir_lock(&dir)?;

        let mut req = read_request_in_dir(&dir, id)?
            .ok_or_else(|| anyhow::anyhow!("step-up request `{id}` not found"))?;

        if req.status != StepUpStatus::Pending {
            bail!(
                "step-up request `{id}` is not pending (current status: {})",
                req.status.as_str()
            );
        }

        if req.is_expired(now_ms) {
            req.status = StepUpStatus::Expired;
            req.decided_at_ms = Some(now_ms);
            req.decision_reason = Some("expired".into());
            write_request_json(&dir, &req)?;
            bail!("step-up request `{id}` expired after {STEP_UP_TIMEOUT_SECS}s");
        }

        if !is_valid_sha256_hex(&req.action_digest) {
            bail!("step-up request `{id}` has malformed action_digest");
        }

        if let Some(raw_prefix) = expected_digest_prefix {
            let prefix = raw_prefix.trim();
            if prefix.len() < STEP_UP_DIGEST_PREFIX_LEN
                || prefix.len() > req.action_digest.len()
                || !prefix.bytes().all(|b| b.is_ascii_hexdigit())
            {
                bail!("invalid expected_digest_prefix for step-up request `{id}`");
            }
            let stored_prefix = &req.action_digest.as_bytes()[..prefix.len()];
            if !ct_eq_ascii_ignore_case(stored_prefix, prefix.as_bytes()) {
                bail!("step-up request `{id}` action digest mismatch");
            }
        }

        req.status = StepUpStatus::Approved;
        req.decided_by = Some(actor.to_string());
        req.decided_at_ms = Some(now_ms);
        req.decision_reason = None;
        write_request_json(&dir, &req)?;
        Ok(req)
    }

    /// Fail-Closed Owner denial of a `Pending` Step-Up request.
    pub fn deny_request(
        state_dir: &Path,
        id: &str,
        actor_user_id: &str,
        owner_user_id: &str,
        reason: &str,
        now_ms: i64,
    ) -> Result<StepUpRequest> {
        let actor = verify_owner_actor(actor_user_id, owner_user_id)?;
        let id = validate_request_id(id)?;

        let Some(dir) = verify_existing_step_up_dir(state_dir)? else {
            bail!("step-up request `{id}` not found");
        };
        let _lock = acquire_dir_lock(&dir)?;

        let mut req = read_request_in_dir(&dir, id)?
            .ok_or_else(|| anyhow::anyhow!("step-up request `{id}` not found"))?;

        if req.status != StepUpStatus::Pending {
            bail!(
                "step-up request `{id}` is not pending (current status: {})",
                req.status.as_str()
            );
        }

        if req.is_expired(now_ms) {
            req.status = StepUpStatus::Expired;
            req.decided_at_ms = Some(now_ms);
            req.decision_reason = Some("expired".into());
            write_request_json(&dir, &req)?;
            bail!("step-up request `{id}` expired after {STEP_UP_TIMEOUT_SECS}s");
        }

        let clean_reason = sanitize_bounded_line(reason, MAX_REASON_CHARS);
        req.status = StepUpStatus::Denied;
        req.decided_by = Some(actor.to_string());
        req.decided_at_ms = Some(now_ms);
        req.decision_reason = if clean_reason.is_empty() {
            Some("denied by owner".into())
        } else {
            Some(clean_reason)
        };
        write_request_json(&dir, &req)?;
        Ok(req)
    }

    /// Atomically consume a single matching `Approved` request for
    /// `(turn_id, kind, canonical_payload)` at `now_ms`.
    ///
    /// Transitions `Approved` -> `Consumed` under exclusive `flock` so a Step-Up
    /// approval can never be replayed. Expired approvals are transitioned to
    /// `Expired` and rejected. Returns `Ok(None)` when no valid approval exists.
    pub fn consume_approved_for_action(
        state_dir: &Path,
        turn_id: &str,
        kind: StepUpActionKind,
        canonical_payload: &str,
        now_ms: i64,
    ) -> Result<Option<StepUpRequest>> {
        let turn_id = validate_turn_id(turn_id)?;
        let expected_digest = compute_action_digest(turn_id, kind, canonical_payload);

        let Some(dir) = verify_existing_step_up_dir(state_dir)? else {
            return Ok(None);
        };
        let _lock = acquire_dir_lock(&dir)?;

        let mut filenames: Vec<String> = Vec::new();
        for entry in std::fs::read_dir(&dir)
            .with_context(|| format!("read step-up directory {}", dir.display()))?
        {
            let entry = entry?;
            let fname = entry.file_name();
            let Some(name) = fname.to_str() else {
                continue;
            };
            if name.starts_with('.') || !name.ends_with(".json") {
                continue;
            }
            let path = entry.path();
            let meta = std::fs::symlink_metadata(&path)
                .with_context(|| format!("inspect {}", path.display()))?;
            if meta.file_type().is_symlink() {
                bail!(
                    "refusing symbolic link in step-up store: {}",
                    path.display()
                );
            }
            if !meta.file_type().is_file() {
                continue;
            }
            filenames.push(name.to_string());
        }
        filenames.sort();

        for name in filenames {
            let Some(stem) = name.strip_suffix(".json") else {
                continue;
            };
            if validate_request_id(stem).is_err() {
                continue;
            }
            let Some(mut req) = read_request_in_dir(&dir, stem)? else {
                continue;
            };
            if req.status != StepUpStatus::Approved {
                continue;
            }
            if req.turn_id != turn_id || req.action_kind != kind {
                continue;
            }
            if !ct_eq_ascii_ignore_case(req.action_digest.as_bytes(), expected_digest.as_bytes()) {
                continue;
            }
            if req.is_expired(now_ms) {
                req.status = StepUpStatus::Expired;
                req.decision_reason = Some("expired before consumption".into());
                write_request_json(&dir, &req)?;
                continue;
            }

            req.status = StepUpStatus::Consumed;
            write_request_json(&dir, &req)?;
            return Ok(Some(req));
        }

        Ok(None)
    }
}

// ---------------------------------------------------------------- Validation & sanitization

fn verify_owner_actor<'a>(actor_user_id: &'a str, owner_user_id: &str) -> Result<&'a str> {
    let owner = owner_user_id.trim();
    let actor = actor_user_id.trim();
    if owner.is_empty()
        || owner.chars().any(|c| c.is_control() || c.is_whitespace())
        || actor.is_empty()
        || actor.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        bail!("step-up decision denied: missing or invalid Owner/actor identity");
    }
    if !ct_eq_bytes(actor.as_bytes(), owner.as_bytes()) {
        bail!("step-up decision denied: only the bound Owner may approve or deny");
    }
    Ok(actor)
}

fn sanitize_plane_slug_component(raw: &str) -> String {
    raw.trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .take(64)
        .collect()
}

fn validate_plane_slug(raw: &str) -> Result<&str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_PLANE_LEN {
        bail!("turn taint plane slug must be 1..={MAX_PLANE_LEN} ASCII characters");
    }
    let bytes = trimmed.as_bytes();
    if !bytes[0].is_ascii_alphanumeric() {
        bail!("turn taint plane slug `{trimmed}` must start with an ASCII letter or digit");
    }
    if !bytes
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || *b == b'-' || *b == b'_')
    {
        bail!("turn taint plane slug `{trimmed}` contains invalid characters");
    }
    Ok(trimmed)
}

fn validate_turn_id(raw: &str) -> Result<&str> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > MAX_TURN_ID_LEN
        || trimmed.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        bail!("invalid turn_id `{trimmed}`");
    }
    Ok(trimmed)
}

fn validate_opt_channel(raw: Option<&str>) -> Result<Option<String>> {
    match raw.map(str::trim).filter(|s| !s.is_empty()) {
        Some(ch) => {
            validate_channel_id(ch)?;
            Ok(Some(ch.to_string()))
        }
        None => Ok(None),
    }
}

fn validate_opt_thread_ts(raw: Option<&str>) -> Result<Option<String>> {
    match raw.map(str::trim).filter(|s| !s.is_empty()) {
        Some(ts) => {
            validate_thread_ts(ts)?;
            Ok(Some(ts.to_string()))
        }
        None => Ok(None),
    }
}

fn sanitize_turn_taint(taint: &TurnTaint) -> Result<TurnTaint> {
    let turn_id = validate_turn_id(&taint.turn_id)?;
    let plane = taint.plane.trim();
    if plane.is_empty()
        || plane.len() > MAX_PLANE_LEN
        || plane.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        bail!("invalid turn taint plane `{plane}`");
    }
    Ok(TurnTaint {
        turn_id: turn_id.to_string(),
        plane: plane.to_string(),
        tainted_at_ms: taint.tainted_at_ms,
        sources: sanitize_sources(&taint.sources),
    })
}

fn sanitize_sources(sources: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for raw in sources {
        if out.len() >= MAX_TAINT_SOURCES {
            break;
        }
        let clean = sanitize_bounded_line(raw, MAX_SOURCE_CHARS);
        if !clean.is_empty() && !out.contains(&clean) {
            out.push(clean);
        }
    }
    out
}

fn sanitize_bounded_line(raw: &str, max_chars: usize) -> String {
    let sanitized = sanitize_outbound(raw);
    let collapsed: String = sanitized
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if collapsed.chars().count() <= max_chars {
        return collapsed;
    }
    let keep = max_chars.saturating_sub(1);
    let mut out: String = collapsed.chars().take(keep).collect();
    out.push('…');
    out
}

fn is_valid_sha256_hex(raw: &str) -> bool {
    raw.len() == 64 && raw.bytes().all(|b| b.is_ascii_hexdigit())
}

fn ct_eq_bytes(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn ct_eq_ascii_ignore_case(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x.to_ascii_lowercase() ^ y.to_ascii_lowercase();
    }
    diff == 0
}

// ---------------------------------------------------------------- Low-level O_NOFOLLOW & flock I/O

struct DirLockGuard {
    file: File,
}

impl Drop for DirLockGuard {
    fn drop(&mut self) {
        // Safety: `self.file` holds an open file descriptor owned by this guard.
        unsafe {
            libc::flock(self.file.as_raw_fd(), libc::LOCK_UN);
        }
    }
}

fn acquire_dir_lock(dir: &Path) -> Result<DirLockGuard> {
    let _ = refuse_symlink_at(dir, true)?;
    let lock_path = dir.join(STEP_UP_LOCK_FILENAME);
    let _ = refuse_symlink_at(&lock_path, false)?;
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .custom_flags(libc::O_NOFOLLOW)
        .mode(0o600)
        .open(&lock_path)
        .with_context(|| format!("open step-up lock {}", lock_path.display()))?;
    let meta = file
        .metadata()
        .with_context(|| format!("stat step-up lock {}", lock_path.display()))?;
    if !meta.file_type().is_file() {
        bail!("refusing non-regular step-up lock {}", lock_path.display());
    }
    loop {
        // Safety: `file` is a valid open file descriptor.
        let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) };
        if rc == 0 {
            return Ok(DirLockGuard { file });
        }
        let err = io::Error::last_os_error();
        if err.kind() == io::ErrorKind::Interrupted {
            continue;
        }
        return Err(err)
            .with_context(|| format!("acquire exclusive flock on {}", lock_path.display()));
    }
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

fn ensure_daemon_dir_no_symlink(state_dir: &Path) -> Result<PathBuf> {
    if !state_dir.is_absolute() {
        bail!("{}", crate::store_dir::NOT_ABSOLUTE);
    }
    let _ = refuse_symlink_at(state_dir, true)?;
    let daemon_dir = crate::daemon::Paths::new(state_dir).dir;
    if !refuse_symlink_at(&daemon_dir, true)? {
        crate::store_dir::ensure_private_dir(&daemon_dir)
            .with_context(|| format!("create {}", daemon_dir.display()))?;
        let _ = refuse_symlink_at(&daemon_dir, true)?;
    } else {
        crate::store_dir::make_private(&daemon_dir, 0o700);
    }
    Ok(daemon_dir)
}

fn ensure_taint_dir_no_symlink(state_dir: &Path) -> Result<PathBuf> {
    let daemon_dir = ensure_daemon_dir_no_symlink(state_dir)?;
    let dir = daemon_dir.join(TURN_TAINT_DIR);
    if !refuse_symlink_at(&dir, true)? {
        match DirBuilder::new().mode(0o700).create(&dir) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e).with_context(|| format!("create {}", dir.display())),
        }
        let _ = refuse_symlink_at(&dir, true)?;
    }
    crate::store_dir::make_private(&dir, 0o700);
    Ok(dir)
}

fn ensure_step_up_dir_no_symlink(state_dir: &Path) -> Result<PathBuf> {
    let daemon_dir = ensure_daemon_dir_no_symlink(state_dir)?;
    let dir = daemon_dir.join(STEP_UP_DIR);
    if !refuse_symlink_at(&dir, true)? {
        match DirBuilder::new().mode(0o700).create(&dir) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e).with_context(|| format!("create {}", dir.display())),
        }
        let _ = refuse_symlink_at(&dir, true)?;
    }
    crate::store_dir::make_private(&dir, 0o700);
    Ok(dir)
}

fn verify_existing_step_up_dir(state_dir: &Path) -> Result<Option<PathBuf>> {
    if !state_dir.is_absolute() {
        bail!("{}", crate::store_dir::NOT_ABSOLUTE);
    }
    if !refuse_symlink_at(state_dir, true)? {
        return Ok(None);
    }
    let daemon_dir = crate::daemon::Paths::new(state_dir).dir;
    if !refuse_symlink_at(&daemon_dir, true)? {
        return Ok(None);
    }
    let dir = daemon_dir.join(STEP_UP_DIR);
    if !refuse_symlink_at(&dir, true)? {
        return Ok(None);
    }
    Ok(Some(dir))
}

fn read_file_no_follow(path: &Path, max_bytes: usize) -> Result<Option<String>> {
    if !refuse_symlink_at(path, false)? {
        return Ok(None);
    }
    let file = match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
    {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e).with_context(|| format!("open {}", path.display())),
    };
    let meta = file
        .metadata()
        .with_context(|| format!("stat {}", path.display()))?;
    if !meta.file_type().is_file() {
        bail!("refusing non-regular file at {}", path.display());
    }
    let mut buf = String::new();
    file.take((max_bytes + 1) as u64)
        .read_to_string(&mut buf)
        .with_context(|| format!("read {}", path.display()))?;
    if buf.len() > max_bytes {
        bail!(
            "{} exceeds maximum allowed size ({max_bytes} bytes)",
            path.display()
        );
    }
    Ok(Some(buf))
}

fn write_atomic_no_follow(dir: &Path, filename: &str, bytes: &[u8]) -> Result<()> {
    let _ = refuse_symlink_at(dir, true)?;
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

    let write_res = file.write_all(bytes).and_then(|()| file.sync_all());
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

fn read_request_in_dir(dir: &Path, id: &str) -> Result<Option<StepUpRequest>> {
    let path = dir.join(format!("{id}.json"));
    let Some(raw) = read_file_no_follow(&path, MAX_FILE_BYTES)? else {
        return Ok(None);
    };
    let req: StepUpRequest =
        serde_json::from_str(&raw).with_context(|| format!("parse {}", path.display()))?;
    if req.id != id {
        bail!(
            "step-up request id mismatch: file `{id}.json` contains id `{}`",
            req.id
        );
    }
    Ok(Some(req))
}

fn write_request_json(dir: &Path, req: &StepUpRequest) -> Result<()> {
    let mut text = serde_json::to_string_pretty(req).context("serialize step-up request JSON")?;
    text.push('\n');
    write_atomic_no_follow(dir, &format!("{}.json", req.id), text.as_bytes())
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::{symlink, PermissionsExt};

    use super::*;

    const OWNER: &str = "U0123456789";
    const PEER: &str = "U0999999999";
    const T0: i64 = 1_760_000_000_000;

    #[test]
    fn expired_or_non_owner_step_up_fails_closed() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path();

        // 1. Secret redaction in action_summary & broadcast neutralization on create.
        let req = StepUpStore::create_request(
            state,
            "turn-001",
            StepUpActionKind::PrivilegedShell,
            concat!(
                "Run deploy with xox",
                "b-1234567890-abcdef123456 <!here> and Bearer sk-",
                "ant-secret-999999"
            ),
            "cmd=deploy --env prod",
            vec!["slack:channel:C0123456789 user:U0999999999".into()],
            Some("C0123456789"),
            Some("1760000000.000100"),
            T0,
        )
        .unwrap();

        assert_eq!(req.status, StepUpStatus::Pending);
        assert_eq!(req.expires_at_ms, T0 + STEP_UP_TIMEOUT_MS);
        assert!(
            !req.action_summary.contains(concat!("xox", "b-1234567890")),
            "Slack token leaked: {}",
            req.action_summary
        );
        assert!(
            !req.action_summary
                .contains(concat!("sk-", "ant-secret-999999")),
            "API key leaked: {}",
            req.action_summary
        );
        assert!(
            !req.action_summary.contains("<!here>"),
            "broadcast mention leaked: {}",
            req.action_summary
        );

        let req_file = step_up_dir(state).join(format!("{}.json", req.id));
        let mode = std::fs::symlink_metadata(&req_file)
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600, "step-up file must be 0600, got {mode:o}");

        // 2. Non-Owner or empty owner ALWAYS fails closed (both approve and deny).
        assert!(StepUpStore::approve_verified(
            state,
            &req.id,
            Some(&req.digest_prefix()),
            PEER,
            OWNER,
            T0 + 1_000,
        )
        .is_err());
        assert!(StepUpStore::approve_verified(
            state,
            &req.id,
            Some(&req.digest_prefix()),
            OWNER,
            "",
            T0 + 1_000,
        )
        .is_err());
        assert!(
            StepUpStore::deny_request(state, &req.id, PEER, OWNER, "nope", T0 + 1_000).is_err()
        );

        // Request remains Pending after rejected non-owner attempts.
        let still_pending = StepUpStore::load_request(state, &req.id).unwrap().unwrap();
        assert_eq!(still_pending.status, StepUpStatus::Pending);

        // 2b. mark_pushed persists Slack card coordinates cleanly.
        StepUpStore::mark_pushed(state, &req.id, "D0123456789", "1760000000.000200").unwrap();
        let pushed = StepUpStore::load_request(state, &req.id).unwrap().unwrap();
        assert_eq!(pushed.pushed_channel_id.as_deref(), Some("D0123456789"));
        assert_eq!(
            pushed.pushed_message_ts.as_deref(),
            Some("1760000000.000200")
        );

        // 3. Tampered or too-short digest prefix ALWAYS fails closed.
        assert!(StepUpStore::approve_verified(
            state,
            &req.id,
            Some("0000000000000000"),
            OWNER,
            OWNER,
            T0 + 2_000,
        )
        .is_err());
        assert!(StepUpStore::approve_verified(
            state,
            &req.id,
            Some(&req.action_digest[..8]),
            OWNER,
            OWNER,
            T0 + 2_000,
        )
        .is_err());

        // 4. Valid Owner approval + single-use consumption blocks replay!
        let approved = StepUpStore::approve_verified(
            state,
            &req.id,
            Some(&req.digest_prefix()),
            OWNER,
            OWNER,
            T0 + 3_000,
        )
        .unwrap();
        assert_eq!(approved.status, StepUpStatus::Approved);
        assert_eq!(approved.decided_by.as_deref(), Some(OWNER));

        // Mismatched payload cannot consume the approval.
        assert!(StepUpStore::consume_approved_for_action(
            state,
            "turn-001",
            StepUpActionKind::PrivilegedShell,
            "cmd=deploy --env staging",
            T0 + 4_000,
        )
        .unwrap()
        .is_none());

        // Exact matching payload consumes once.
        let consumed = StepUpStore::consume_approved_for_action(
            state,
            "turn-001",
            StepUpActionKind::PrivilegedShell,
            "cmd=deploy --env prod",
            T0 + 4_000,
        )
        .unwrap()
        .expect("matching approved request should be consumed");
        assert_eq!(consumed.id, req.id);
        assert_eq!(consumed.status, StepUpStatus::Consumed);

        // Replay of the same action fails closed (returns None).
        assert!(StepUpStore::consume_approved_for_action(
            state,
            "turn-001",
            StepUpActionKind::PrivilegedShell,
            "cmd=deploy --env prod",
            T0 + 5_000,
        )
        .unwrap()
        .is_none());

        // Cannot re-approve a consumed request.
        assert!(StepUpStore::approve_verified(
            state,
            &req.id,
            Some(&req.digest_prefix()),
            OWNER,
            OWNER,
            T0 + 5_000,
        )
        .is_err());

        // 5. 300-second Fail-Closed expiration transitions Pending -> Expired.
        let expiring = StepUpStore::create_request(
            state,
            "turn-002",
            StepUpActionKind::SensitiveWrite,
            "Write /etc/hosts",
            "path=/etc/hosts",
            vec!["slack:peer_dm:D0123456789 user:U0999999999".into()],
            None,
            None,
            T0,
        )
        .unwrap();
        assert!(StepUpStore::approve_verified(
            state,
            &expiring.id,
            Some(&expiring.digest_prefix()),
            OWNER,
            OWNER,
            T0 + STEP_UP_TIMEOUT_MS,
        )
        .is_err());
        let after_exp = StepUpStore::load_request(state, &expiring.id)
            .unwrap()
            .unwrap();
        assert_eq!(after_exp.status, StepUpStatus::Expired);
        assert!(matches!(
            after_exp.decision(T0 + STEP_UP_TIMEOUT_MS),
            StepUpDecision::Expired { .. }
        ));

        // 6. list_pending auto-expires stale pending requests.
        let expiring2 = StepUpStore::create_request(
            state,
            "turn-003",
            StepUpActionKind::ExternalDelivery,
            "Send external email",
            "to=ops@example.com",
            vec!["external:webhook".into()],
            None,
            None,
            T0,
        )
        .unwrap();
        assert_eq!(
            StepUpStore::list_pending(state, T0 + 10_000).unwrap().len(),
            1
        );
        assert!(
            StepUpStore::list_pending(state, T0 + STEP_UP_TIMEOUT_MS + 1)
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            StepUpStore::load_request(state, &expiring2.id)
                .unwrap()
                .unwrap()
                .status,
            StepUpStatus::Expired
        );

        // 7. Approved request past 300s also fails closed on consume.
        let late_consume = StepUpStore::create_request(
            state,
            "turn-004",
            StepUpActionKind::MossAct,
            "Purge slot",
            "act=purge:slot-1",
            vec!["slack:channel:C0123456789".into()],
            None,
            None,
            T0,
        )
        .unwrap();
        StepUpStore::approve_verified(
            state,
            &late_consume.id,
            Some(&late_consume.digest_prefix()),
            OWNER,
            OWNER,
            T0 + 1_000,
        )
        .unwrap();
        assert!(StepUpStore::consume_approved_for_action(
            state,
            "turn-004",
            StepUpActionKind::MossAct,
            "act=purge:slot-1",
            T0 + STEP_UP_TIMEOUT_MS,
        )
        .unwrap()
        .is_none());
        assert_eq!(
            StepUpStore::load_request(state, &late_consume.id)
                .unwrap()
                .unwrap()
                .status,
            StepUpStatus::Expired
        );

        // 8. Owner denial works and blocks subsequent approval.
        let to_deny = StepUpStore::create_request(
            state,
            "turn-005",
            StepUpActionKind::SessionGrant,
            "Grant write access",
            "grant=write:/tmp/demo",
            vec![],
            None,
            None,
            T0,
        )
        .unwrap();
        let denied = StepUpStore::deny_request(
            state,
            &to_deny.id,
            OWNER,
            OWNER,
            "not authorized",
            T0 + 2_000,
        )
        .unwrap();
        assert_eq!(denied.status, StepUpStatus::Denied);
        assert!(StepUpStore::approve_verified(
            state,
            &to_deny.id,
            Some(&to_deny.digest_prefix()),
            OWNER,
            OWNER,
            T0 + 3_000,
        )
        .is_err());
    }

    #[test]
    fn turn_taint_ledger_roundtrip_and_symlink_refusal() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path();

        assert!(!is_turn_tainted(state));
        assert_eq!(read_turn_taint(state).unwrap(), None);

        let taint = TurnTaint {
            turn_id: "turn-abc".into(),
            plane: "channel:C0123456789".into(),
            tainted_at_ms: T0,
            sources: vec![
                "slack:channel:C0123456789 user:U0999999999".into(),
                concat!("token xox", "b-123456", "7890-abc", "def123456").into(),
            ],
        };
        record_turn_taint(state, &taint).unwrap();
        assert!(is_turn_tainted(state));

        let loaded = read_turn_taint(state).unwrap().expect("taint exists");
        assert_eq!(loaded.turn_id, "turn-abc");
        assert_eq!(loaded.plane, "channel:C0123456789");
        assert!(!loaded.sources.iter().any(|s| s.contains("xoxb-")));

        let path = turn_taint_path(state);
        let mode = std::fs::symlink_metadata(&path)
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);

        // Clearing with wrong turn_id leaves taint intact.
        assert!(!clear_turn_taint(state, Some("turn-other")).unwrap());
        assert!(is_turn_tainted(state));

        // Clearing with matching turn_id removes file cleanly.
        assert!(clear_turn_taint(state, Some("turn-abc")).unwrap());
        assert!(!is_turn_tainted(state));
        assert!(!clear_turn_taint(state, None).unwrap());

        // Symlink at turn-taint.json is refused fail-closed.
        let decoy = dir.path().join("decoy.json");
        std::fs::write(&decoy, "{}\n").unwrap();
        symlink(&decoy, &path).unwrap();
        assert!(read_turn_taint(state).is_err());
        assert!(record_turn_taint(state, &taint).is_err());
        assert!(clear_turn_taint(state, None).is_err());
        assert!(
            is_turn_tainted(state),
            "tampered symlink must fail closed as tainted"
        );
        assert!(decoy.exists());
    }

    #[test]
    fn per_plane_taint_isolates_planes_and_supports_legacy_owner_fallback() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path();

        // 1. `plane_slug_for_home` maps worker homes to `channel-<cid>` and OwnerMain to `owner-main`.
        assert_eq!(
            plane_slug_for_home(Path::new("/state/moss")),
            OWNER_MAIN_PLANE
        );
        assert_eq!(
            plane_slug_for_home(Path::new("/Users/alice/workers/proj/state/moss")),
            OWNER_MAIN_PLANE
        );
        assert_eq!(
            plane_slug_for_home(Path::new("/state/moss/workers/C0123456789")),
            "channel-C0123456789"
        );
        assert_eq!(
            plane_slug_for_home(Path::new("/tmp/workers/G0987654321")),
            "channel-G0987654321"
        );

        // 2. Plane B taint never leaks to OwnerMain or another channel plane.
        let chan_taint = TurnTaint {
            turn_id: "turn-chan-1".into(),
            plane: "channel:C0123456789".into(),
            tainted_at_ms: T0,
            sources: vec!["slack:message:C0123456789:U0999999999".into()],
        };
        record_turn_taint_for_plane(state, "channel-C0123456789", &chan_taint).unwrap();
        assert!(is_turn_tainted_for_plane(state, "channel-C0123456789"));
        assert!(!is_turn_tainted(state));
        assert!(!is_turn_tainted_for_plane(state, OWNER_MAIN_PLANE));
        assert!(!is_turn_tainted_for_plane(state, "channel-C0999999999"));
        assert_eq!(
            read_turn_taint_for_plane(state, OWNER_MAIN_PLANE).unwrap(),
            None
        );

        let chan_path = turn_taint_path_for_plane(state, "channel-C0123456789").unwrap();
        let mode = std::fs::symlink_metadata(&chan_path)
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);

        // Path traversal plane slugs are refused fail-closed.
        assert!(record_turn_taint_for_plane(state, "../escape", &chan_taint).is_err());
        assert!(read_turn_taint_for_plane(state, "../escape").is_err());
        assert!(clear_turn_taint_for_plane(state, "../escape", None).is_err());

        // 3. Legacy `<state>/daemon/turn-taint.json` is still read & cleared for `owner-main`
        //    without leaking onto channel planes.
        let legacy = legacy_turn_taint_path(state);
        let legacy_taint = TurnTaint {
            turn_id: "turn-legacy-1".into(),
            plane: "owner-main".into(),
            tainted_at_ms: T0,
            sources: vec!["slack:attachment".into()],
        };
        std::fs::write(
            &legacy,
            serde_json::to_string_pretty(&legacy_taint).unwrap(),
        )
        .unwrap();
        assert_eq!(
            read_turn_taint(state).unwrap().unwrap().turn_id,
            "turn-legacy-1"
        );
        assert_eq!(
            read_turn_taint_for_plane(state, "channel-C0999999999").unwrap(),
            None
        );
        assert!(clear_turn_taint(state, Some("turn-legacy-1")).unwrap());
        assert!(!legacy.exists());
        assert!(!is_turn_tainted(state));
        // Channel taint remains untouched when owner-main is cleared.
        assert!(is_turn_tainted_for_plane(state, "channel-C0123456789"));
        assert!(
            clear_turn_taint_for_plane(state, "channel-C0123456789", Some("turn-chan-1")).unwrap()
        );
        assert!(!is_turn_tainted_for_plane(state, "channel-C0123456789"));
    }

    #[test]
    fn list_pending_reports_newly_expired_and_prune_terminal_removes_old_files() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path();
        const T0: i64 = 1_760_000_000_000;

        // 1. Old pending request that will expire at T0 + 300s.
        let exp_req = StepUpStore::create_request(
            state,
            "turn-exp-1",
            StepUpActionKind::MossAct,
            "restart session",
            "payload-1",
            vec!["slack:channel".into()],
            Some("C0123456789"),
            None,
            T0,
        )
        .unwrap();
        StepUpStore::mark_pushed(state, &exp_req.id, "D0123456789", "1733000100.000100").unwrap();

        // 2. Denied request at T0 + 10s.
        let denied_req = StepUpStore::create_request(
            state,
            "turn-deny-1",
            StepUpActionKind::MossAct,
            "end session",
            "payload-2",
            vec![],
            None,
            None,
            T0,
        )
        .unwrap();
        StepUpStore::deny_request(
            state,
            &denied_req.id,
            "U0123456789",
            "U0123456789",
            "no",
            T0 + 10_000,
        )
        .unwrap();

        // 3. Fresh active pending request created near expiration check.
        let active_req = StepUpStore::create_request(
            state,
            "turn-active-1",
            StepUpActionKind::MossAct,
            "send msg",
            "payload-3",
            vec![],
            None,
            None,
            T0 + STEP_UP_TIMEOUT_MS + 1_000,
        )
        .unwrap();

        // Scan at T0 + 301s: exp_req transitions to Expired and is returned in `newly_expired`.
        let scan_ts = T0 + STEP_UP_TIMEOUT_MS + 1_000;
        let (pending, newly_expired) =
            StepUpStore::list_pending_and_newly_expired(state, scan_ts).unwrap();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].id, active_req.id);
        assert_eq!(newly_expired.len(), 1);
        assert_eq!(newly_expired[0].id, exp_req.id);
        assert_eq!(newly_expired[0].status, StepUpStatus::Expired);
        assert_eq!(
            newly_expired[0].pushed_message_ts.as_deref(),
            Some("1733000100.000100")
        );

        // Second scan at same timestamp does NOT re-emit already-expired request.
        let (pending2, newly_expired2) =
            StepUpStore::list_pending_and_newly_expired(state, scan_ts + 500).unwrap();
        assert_eq!(pending2.len(), 1);
        assert!(newly_expired2.is_empty());

        // Prune before 24h retention: removes 0 files.
        let pruned_early =
            StepUpStore::prune_terminal(state, scan_ts + 60_000, STEP_UP_TERMINAL_RETENTION_MS)
                .unwrap();
        assert_eq!(pruned_early, 0);

        // Create a brand new active request at +25h and prune: old expired & denied files removed,
        // brand-new active request preserved.
        let t_later = scan_ts + STEP_UP_TERMINAL_RETENTION_MS + 60_000;
        let fresh_later = StepUpStore::create_request(
            state,
            "turn-fresh-later",
            StepUpActionKind::MossAct,
            "fresh",
            "payload-4",
            vec![],
            None,
            None,
            t_later,
        )
        .unwrap();
        // Expire `active_req` too? Leave `active_req` as Pending to confirm prune_terminal never deletes Pending.
        let pruned =
            StepUpStore::prune_terminal(state, t_later, STEP_UP_TERMINAL_RETENTION_MS).unwrap();
        assert_eq!(pruned, 2);
        assert!(StepUpStore::load_request(state, &exp_req.id)
            .unwrap()
            .is_none());
        assert!(StepUpStore::load_request(state, &denied_req.id)
            .unwrap()
            .is_none());
        assert!(StepUpStore::load_request(state, &fresh_later.id)
            .unwrap()
            .is_some());
        assert!(StepUpStore::load_request(state, &active_req.id)
            .unwrap()
            .is_some());
    }
}
