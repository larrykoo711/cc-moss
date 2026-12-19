//! Native pure-SSH cross-device & multi-instance session agent bus primitives.
//!
//! Provides:
//! - Canonical three-part addressing ([`MeshAddress`], [`parse_mesh_address`])
//!   supporting local slots, local multi-instance routing, and remote peers.
//! - Standard cross-device [`MeshEnvelope`] with strict schema and slug validation.
//! - Embedded fail-closed [`evaluate_and_record_ingress`] guard enforcing provenance,
//!   peer/instance allowlists, TTL expiry, monotonic fencing `epoch` watermarks,
//!   idempotent `msg_id` deduplication, and zero-trust privilege demotion to
//!   [`SenderRelation::Peer`].
//! - Durable per-peer [`LocalOutbox`] (`<state_dir>/mesh/outbox/<peer>.json`) with
//!   `dedup_key` folding, priority ordering, pull-on-wake export, and cap eviction.
//! - Safe local-instance `state_dir` resolution ([`resolve_local_instance_state_dir`])
//!   rejecting `..` traversal, out-of-root escapes, and symlinks.
//!
//! All on-disk state uses [`crate::fs_atomic`] (`0o600` files, `0o700` dirs,
//! `O_NOFOLLOW`, advisory `flock`, and `fsync` + atomic rename).

use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::fs_atomic::{
    ensure_private_dir, read_no_follow, with_exclusive_lock, write_atomic_private,
};
use crate::slot_inbox::{
    SenderRelation, SlotMessage, SlotMessageKind, SlotMessagePriority, SlotMessageStatus,
    SCHEMA_VERSION as SLOT_MESSAGE_SCHEMA,
};
use crate::store_dir::NOT_ABSOLUTE;

/// JSON schema version for [`MeshEnvelope`].
pub const MESH_ENVELOPE_SCHEMA: u32 = 1;
/// Default envelope time-to-live in seconds (24 hours).
pub const DEFAULT_MESH_TTL_SECS: u64 = 24 * 3600;
/// Maximum serialized byte size accepted for a single [`MeshEnvelope`] (256 KiB).
pub const MAX_ENVELOPE_BYTES: usize = 256 * 1024;
/// Maximum UTF-8 byte length allowed for [`MeshEnvelope::text`] (192 KiB).
pub const MAX_ENVELOPE_TEXT_BYTES: usize = 192 * 1024;
/// Maximum pending envelopes kept per peer in `<state_dir>/mesh/outbox/<peer>.json`.
pub const MAX_OUTBOX_PER_PEER: usize = 200;

/// JSON schema version for `<state_dir>/mesh/ingress-state.json`.
pub const INGRESS_STATE_SCHEMA: u32 = 1;
/// JSON schema version for `<state_dir>/mesh/outbox/<peer>.json`.
pub const OUTBOX_FILE_SCHEMA: u32 = 1;
/// Retention TTL for deduplicated `msg_id` entries in ingress state (48 hours).
pub const SEEN_MSG_TTL_MS: i64 = 48 * 3600 * 1000;
/// Maximum number of recent `msg_id` entries retained in ingress state.
pub const MAX_SEEN_MSG_IDS: usize = 2048;

const MESH_DIR: &str = "mesh";
const INGRESS_STATE_FILE: &str = "ingress-state.json";
const INGRESS_LOCK_FILE: &str = ".ingress.lock";
const OUTBOX_SUBDIR: &str = "outbox";
const MAX_SLUG_LEN: usize = 64;
const MAX_SLOT_REF_LEN: usize = 128;
const MAX_DEDUP_KEY_LEN: usize = 256;
const MAX_SSH_HOST_LEN: usize = 253;
const MAX_INGRESS_STATE_BYTES: usize = 4 * 1024 * 1024;
const MAX_OUTBOX_FILE_BYTES: usize = 64 * 1024 * 1024;

/// Validate a peer, device, instance, or message-ID slug:
/// - length `1..=64` bytes
/// - ASCII `[a-zA-Z0-9._-]` only
/// - must start with ASCII alphanumeric (`[a-zA-Z0-9]`) — never `-` (prevents SSH flag injection)
/// - must not contain `..`.
pub fn validate_slug(raw: &str) -> Result<&str> {
    if raw.is_empty() || raw.len() > MAX_SLUG_LEN {
        bail!("invalid mesh slug `{raw}`: length must be 1..={MAX_SLUG_LEN}");
    }
    let bytes = raw.as_bytes();
    if !bytes[0].is_ascii_alphanumeric() {
        bail!("invalid mesh slug `{raw}`: must start with an ASCII letter or digit");
    }
    if raw.contains("..") {
        bail!("invalid mesh slug `{raw}`: `..` is not allowed");
    }
    if !bytes
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        bail!("invalid mesh slug `{raw}`: only ASCII [a-zA-Z0-9._-] characters are allowed");
    }
    Ok(raw)
}

/// Validate an OpenSSH host alias, IP address, or `user@host` destination.
///
/// Rejects empty values, leading `-` (SSH option injection), whitespace,
/// control characters, shell metacharacters, `..`, and malformed `user@host`.
pub fn validate_ssh_host(host: &str) -> Result<&str> {
    if host.is_empty() || host.len() > MAX_SSH_HOST_LEN {
        bail!("invalid ssh_host `{host}`: length must be 1..={MAX_SSH_HOST_LEN}");
    }
    if host.starts_with('-') {
        bail!("invalid ssh_host `{host}`: must not start with `-`");
    }
    if host.starts_with('.') || host.contains("..") {
        bail!("invalid ssh_host `{host}`: leading `.` or `..` is not allowed");
    }
    if host.chars().any(|c| c.is_whitespace() || c.is_control()) {
        bail!("invalid ssh_host `{host}`: whitespace and control characters are not allowed");
    }
    if !host
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_' | b':' | b'@'))
    {
        bail!("invalid ssh_host `{host}`: contains disallowed or shell metacharacters");
    }
    if let Some((user, target)) = host.split_once('@') {
        if user.is_empty() || target.is_empty() || target.contains('@') {
            bail!("invalid ssh_host `{host}`: malformed user@host");
        }
        if user.contains(':')
            || !user
                .as_bytes()
                .first()
                .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_')
        {
            bail!("invalid ssh_host `{host}`: invalid SSH username");
        }
        if target.starts_with('-') || target.starts_with('.') {
            bail!("invalid ssh_host `{host}`: target host must not start with `-` or `.`");
        }
    }
    Ok(host)
}

fn validate_slot_ref<'a>(raw: &'a str, label: &str) -> Result<&'a str> {
    if raw.is_empty() || raw.trim().is_empty() {
        bail!("invalid {label}: cannot be empty");
    }
    if raw.len() > MAX_SLOT_REF_LEN {
        bail!("invalid {label} `{raw}`: exceeds {MAX_SLOT_REF_LEN} bytes");
    }
    if raw.chars().any(char::is_control) {
        bail!("invalid {label}: control characters are not allowed");
    }
    if raw == "."
        || raw == ".."
        || raw.contains("..")
        || raw.contains('/')
        || raw.contains('\\')
        || raw.contains(':')
    {
        bail!("invalid {label} `{raw}`: path separators, `:`, and `..` are not allowed");
    }
    Ok(raw)
}

/// Canonical three-part addressing target parsed from a CLI target string.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MeshAddress {
    /// A slot inside the current local instance (`<slot>`, `local:<slot>`, or self-collapsed).
    LocalSlot { slot: String },
    /// A slot inside another configured local instance on this machine (`#<instance>:<slot>`).
    LocalInstance { instance: String, slot: String },
    /// A slot on a remote peer reachable over SSH (`<peer>:<slot>`, `<peer>#<instance>:<slot>`,
    /// or `<peer>/<instance>/<slot>`).
    Remote {
        peer: String,
        instance: Option<String>,
        slot: String,
    },
}

impl fmt::Display for MeshAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LocalSlot { slot } => f.write_str(slot),
            Self::LocalInstance { instance, slot } => write!(f, "#{instance}:{slot}"),
            Self::Remote {
                peer,
                instance: Some(inst),
                slot,
            } => write!(f, "{peer}/{inst}/{slot}"),
            Self::Remote {
                peer,
                instance: None,
                slot,
            } => write!(f, "{peer}:{slot}"),
        }
    }
}

fn is_local_peer(peer: &str, local_device_id: &str) -> bool {
    peer.eq_ignore_ascii_case("local")
        || (!local_device_id.is_empty() && peer.eq_ignore_ascii_case(local_device_id))
}

fn collapse_local_instance(
    instance: Option<&str>,
    slot: String,
    local_instance_id: &str,
) -> MeshAddress {
    match instance {
        None => MeshAddress::LocalSlot { slot },
        Some(inst) if inst == local_instance_id => MeshAddress::LocalSlot { slot },
        Some(inst) => MeshAddress::LocalInstance {
            instance: inst.to_string(),
            slot,
        },
    }
}

/// Parse a target address into a canonical [`MeshAddress`].
///
/// Supported forms:
/// - `#<instance>:<slot>` -> `LocalInstance` (collapses to `LocalSlot` when `instance == local_instance_id`)
/// - `<peer>/<instance>/<slot>` -> `Remote` (or collapses to local when `peer` is `"local"` or matches `local_device_id`)
/// - `<peer>#<instance>:<slot>` -> same local-collapse rule or `Remote`
/// - `<peer>:<slot>` -> same local-collapse rule or `Remote { instance: None }`
/// - `<slot>` -> `LocalSlot` (100% backwards-compatible with existing local targeting)
pub fn parse_mesh_address(
    raw: &str,
    local_device_id: &str,
    local_instance_id: &str,
) -> Result<MeshAddress> {
    if raw.chars().any(char::is_control) {
        bail!("invalid mesh address: control characters are not allowed");
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        bail!("invalid mesh address: cannot be empty");
    }

    let local_device = local_device_id.trim();
    let local_instance = {
        let li = local_instance_id.trim();
        if li.is_empty() {
            crate::config::DEFAULT_MESH_INSTANCE_ID
        } else {
            li
        }
    };

    // Form 1: `#<instance>:<slot>`
    if let Some(rest) = trimmed.strip_prefix('#') {
        let Some((inst_raw, slot_raw)) = rest.split_once(':') else {
            bail!("invalid mesh address `{trimmed}`: expected `#<instance>:<slot>`");
        };
        let inst = validate_slug(inst_raw)?;
        let slot = validate_slot_ref(slot_raw, "slot")?;
        return Ok(collapse_local_instance(
            Some(inst),
            slot.to_string(),
            local_instance,
        ));
    }

    // Form 2: `<peer>/<instance>/<slot>` (exact 3 non-empty `/` parts)
    if trimmed.contains('/') {
        let parts: Vec<&str> = trimmed.split('/').collect();
        if parts.len() != 3 {
            bail!("invalid mesh address `{trimmed}`: expected `<peer>/<instance>/<slot>`");
        }
        if parts.iter().any(|p| p.contains(':') || p.contains('#')) {
            bail!(
                "invalid mesh address `{trimmed}`: cannot mix `/` with `:` or `#` address syntax"
            );
        }
        let peer = validate_slug(parts[0])?;
        let inst = validate_slug(parts[1])?;
        let slot = validate_slot_ref(parts[2], "slot")?;
        if is_local_peer(peer, local_device) {
            return Ok(collapse_local_instance(
                Some(inst),
                slot.to_string(),
                local_instance,
            ));
        }
        return Ok(MeshAddress::Remote {
            peer: peer.to_string(),
            instance: Some(inst.to_string()),
            slot: slot.to_string(),
        });
    }

    // Form 3 & 4: `<peer>#<instance>:<slot>` or `<peer>:<slot>`
    if let Some((left, slot_raw)) = trimmed.split_once(':') {
        let slot = validate_slot_ref(slot_raw, "slot")?;
        if let Some((peer_raw, inst_raw)) = left.split_once('#') {
            if inst_raw.contains('#') {
                bail!("invalid mesh address `{trimmed}`: unexpected extra `#`");
            }
            let peer = validate_slug(peer_raw)?;
            let inst = validate_slug(inst_raw)?;
            if is_local_peer(peer, local_device) {
                return Ok(collapse_local_instance(
                    Some(inst),
                    slot.to_string(),
                    local_instance,
                ));
            }
            return Ok(MeshAddress::Remote {
                peer: peer.to_string(),
                instance: Some(inst.to_string()),
                slot: slot.to_string(),
            });
        }

        let peer = validate_slug(left)?;
        if is_local_peer(peer, local_device) {
            return Ok(MeshAddress::LocalSlot {
                slot: slot.to_string(),
            });
        }
        return Ok(MeshAddress::Remote {
            peer: peer.to_string(),
            instance: None,
            slot: slot.to_string(),
        });
    }

    // Form 5: bare `<slot>` (no `:` and no `/`)
    let slot = validate_slot_ref(trimmed, "slot")?;
    Ok(MeshAddress::LocalSlot {
        slot: slot.to_string(),
    })
}

/// Standard cross-device and cross-instance message envelope transported over SSH stdin
/// or queued in the local durable outbox.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeshEnvelope {
    pub schema: u32,
    pub msg_id: String,
    pub from_device: String,
    pub from_instance: String,
    pub from_slot: String,
    pub to_device: String,
    pub to_instance: String,
    pub to_slot: String,
    pub priority: SlotMessagePriority,
    pub kind: SlotMessageKind,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dedup_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub epoch: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub watchdog_id: Option<String>,
    pub created_at_ms: i64,
    pub expires_at_ms: i64,
    #[serde(default)]
    pub folded_count: u32,
}

impl MeshEnvelope {
    /// Validate envelope schema version, identifiers, bounded text size, and optional metadata.
    pub fn validate(&self) -> Result<()> {
        if self.schema != MESH_ENVELOPE_SCHEMA {
            bail!(
                "unsupported mesh envelope schema {} (expected {MESH_ENVELOPE_SCHEMA})",
                self.schema
            );
        }
        validate_slug(&self.msg_id).context("invalid msg_id")?;
        validate_slug(&self.from_device).context("invalid from_device")?;
        validate_slug(&self.from_instance).context("invalid from_instance")?;
        validate_slot_ref(&self.from_slot, "from_slot")?;
        validate_slug(&self.to_device).context("invalid to_device")?;
        validate_slug(&self.to_instance).context("invalid to_instance")?;
        validate_slot_ref(&self.to_slot, "to_slot")?;

        if self.text.trim().is_empty() {
            bail!("mesh envelope text cannot be empty");
        }
        if self.text.len() > MAX_ENVELOPE_TEXT_BYTES {
            bail!(
                "mesh envelope text exceeds maximum allowed size ({MAX_ENVELOPE_TEXT_BYTES} bytes)"
            );
        }

        if let Some(ref key) = self.dedup_key {
            if key.trim().is_empty() || key.len() > MAX_DEDUP_KEY_LEN {
                bail!("invalid dedup_key: length must be 1..={MAX_DEDUP_KEY_LEN} non-whitespace");
            }
            if key.chars().any(char::is_control) {
                bail!("invalid dedup_key: control characters are not allowed");
            }
        }

        if let Some(ref wd_id) = self.watchdog_id {
            crate::watchdog::validate_id(wd_id).context("invalid watchdog_id")?;
        }

        Ok(())
    }

    /// Deserialize and validate a JSON-encoded [`MeshEnvelope`], enforcing [`MAX_ENVELOPE_BYTES`].
    pub fn from_json_bounded(bytes: &[u8]) -> Result<Self> {
        if bytes.len() > MAX_ENVELOPE_BYTES {
            bail!("mesh envelope exceeds maximum allowed size ({MAX_ENVELOPE_BYTES} bytes)");
        }
        let env: Self = serde_json::from_slice(bytes).context("parse mesh envelope JSON")?;
        env.validate()?;
        Ok(env)
    }

    /// Convert an accepted [`MeshEnvelope`] into a local [`SlotMessage`] with zero-trust
    /// privilege demotion (`from_slot_id = None`, `from_relation = SenderRelation::Peer`).
    pub fn to_slot_message(
        &self,
        target_slot_id: impl Into<String>,
        sender_label: impl Into<String>,
        now_ms: i64,
    ) -> SlotMessage {
        SlotMessage {
            schema: SLOT_MESSAGE_SCHEMA,
            id: self.msg_id.clone(),
            target_slot_id: target_slot_id.into(),
            from_slot_id: None,
            from_name: sender_label.into(),
            from_relation: SenderRelation::Peer,
            kind: self.kind,
            priority: self.priority,
            text: self.text.clone(),
            created_at_ms: self.created_at_ms,
            expires_at_ms: self.expires_at_ms,
            attempts: 0,
            next_attempt_at_ms: now_ms,
            status: SlotMessageStatus::Queued,
            delivering_since_ms: None,
            delivered_at_ms: None,
            last_error: None,
            dedup_key: self.dedup_key.clone(),
        }
    }
}

/// Deterministic decision produced by [`evaluate_and_record_ingress`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "decision", rename_all = "snake_case")]
pub enum IngressDecision {
    /// Envelope passed all 4 security/fencing gates and was recorded for dedup.
    Accept {
        /// Always [`SenderRelation::Peer`] (zero-trust privilege demotion).
        demoted_relation: SenderRelation,
        /// Human-readable provenance label (e.g. `"peer:studio-b/default:watcher"` or `"instance:sandbox:worker"`).
        sender_label: String,
    },
    /// Envelope `msg_id` was already accepted earlier within the retention window.
    Duplicate { msg_id: String },
    /// Envelope failed validation, authorization, expiry, or fencing checks.
    Reject {
        /// HTTP-style status code: `400` invalid, `403` unauthorized, `409` fencing_rejected, `410` expired.
        code: u16,
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct IngressStateFile {
    #[serde(default = "default_ingress_schema")]
    schema: u32,
    #[serde(default)]
    seen_msg_ids: BTreeMap<String, i64>,
    #[serde(default)]
    epoch_watermarks: BTreeMap<String, u64>,
}

fn default_ingress_schema() -> u32 {
    INGRESS_STATE_SCHEMA
}

impl Default for IngressStateFile {
    fn default() -> Self {
        Self {
            schema: INGRESS_STATE_SCHEMA,
            seen_msg_ids: BTreeMap::new(),
            epoch_watermarks: BTreeMap::new(),
        }
    }
}

fn require_absolute_state_dir(state_dir: &Path) -> Result<()> {
    if !state_dir.is_absolute() {
        bail!("{NOT_ABSOLUTE}");
    }
    Ok(())
}

/// `<state_dir>/mesh/ingress-state.json`.
pub fn ingress_state_path(state_dir: &Path) -> PathBuf {
    state_dir.join(MESH_DIR).join(INGRESS_STATE_FILE)
}

fn ingress_lock_path(state_dir: &Path) -> PathBuf {
    state_dir.join(MESH_DIR).join(INGRESS_LOCK_FILE)
}

fn fencing_scope(envelope: &MeshEnvelope) -> String {
    if let Some(ref wd_id) = envelope.watchdog_id {
        format!("watchdog:{wd_id}")
    } else {
        format!(
            "lane:{}/{}/{}",
            envelope.from_device, envelope.from_instance, envelope.from_slot
        )
    }
}

fn read_ingress_state_unlocked(state_dir: &Path) -> Result<IngressStateFile> {
    let path = ingress_state_path(state_dir);
    let raw = match read_no_follow(&path, MAX_INGRESS_STATE_BYTES) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(IngressStateFile::default()),
        Err(e) => {
            return Err(e).with_context(|| format!("read mesh ingress state {}", path.display()))
        }
    };
    let mut state: IngressStateFile = serde_json::from_slice(&raw)
        .with_context(|| format!("parse mesh ingress state {}", path.display()))?;
    if state.schema > INGRESS_STATE_SCHEMA {
        bail!(
            "mesh ingress state schema {} is newer than supported schema {INGRESS_STATE_SCHEMA}",
            state.schema
        );
    }
    if state.schema == 0 {
        state.schema = INGRESS_STATE_SCHEMA;
    }
    Ok(state)
}

fn prune_seen_msg_ids(seen: &mut BTreeMap<String, i64>, now_ms: i64, keep_id: Option<&str>) {
    seen.retain(|id, ts| {
        keep_id == Some(id.as_str()) || now_ms.saturating_sub(*ts) < SEEN_MSG_TTL_MS
    });
    if seen.len() <= MAX_SEEN_MSG_IDS {
        return;
    }
    let excess = seen.len() - MAX_SEEN_MSG_IDS;
    let mut ranked: Vec<(i64, String)> = seen
        .iter()
        .filter(|(id, _)| keep_id != Some(id.as_str()))
        .map(|(id, &ts)| (ts, id.clone()))
        .collect();
    ranked.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    for (_, id) in ranked.into_iter().take(excess) {
        seen.remove(&id);
    }
}

/// Evaluate all 4 zero-trust ingress gates and, on accept, atomically commit dedup
/// and monotonic epoch watermarks to `<state_dir>/mesh/ingress-state.json`.
///
/// Gates enforced in order:
/// 1. Structure validation & optional `claimed_peer` provenance match (`400` / `403`).
/// 2. Fail-closed peer or local-instance `allow_inbound` allowlist (`403`).
/// 3. TTL expiry (`expires_at_ms <= now_ms` -> `410`).
/// 4. Monotonic fencing `epoch` check against local watchdog registry and persisted
///    scope watermarks (`409`).
/// 5. Idempotent `msg_id` deduplication (`Duplicate` without re-delivery).
/// 6. Atomic state commit and privilege demotion to [`SenderRelation::Peer`].
pub fn evaluate_and_record_ingress(
    state_dir: &Path,
    cfg: &Config,
    envelope: &MeshEnvelope,
    claimed_peer: Option<&str>,
    is_local_instance: bool,
    now_ms: i64,
) -> Result<IngressDecision> {
    require_absolute_state_dir(state_dir)?;

    // Gate 1: Structure & provenance match.
    if let Err(err) = envelope.validate() {
        return Ok(IngressDecision::Reject {
            code: 400,
            reason: format!("invalid_envelope:{err}"),
        });
    }
    if let Some(peer) = claimed_peer {
        if peer.trim() != envelope.from_device {
            return Ok(IngressDecision::Reject {
                code: 403,
                reason: "peer_mismatch".to_string(),
            });
        }
    }

    // Gate 2: Fail-closed peer / local-instance allowlist.
    if is_local_instance {
        let allowed = match cfg.instances.get(&envelope.from_instance) {
            Some(inst) => inst.allow_inbound,
            None => envelope.from_instance == cfg.mesh.effective_instance_id(),
        };
        if !allowed {
            return Ok(IngressDecision::Reject {
                code: 403,
                reason: "unauthorized_instance".to_string(),
            });
        }
    } else {
        let allowed = match cfg.peers.get(&envelope.from_device) {
            Some(peer) => peer.allow_inbound,
            None => cfg.mesh.allow_unknown_peers,
        };
        if !allowed {
            return Ok(IngressDecision::Reject {
                code: 403,
                reason: "unauthorized_peer".to_string(),
            });
        }
    }

    // Gate 3: TTL expiry.
    if envelope.expires_at_ms <= now_ms {
        return Ok(IngressDecision::Reject {
            code: 410,
            reason: "expired".to_string(),
        });
    }

    // Serialize read-check-commit under exclusive flock on `<state_dir>/mesh/.ingress.lock`.
    let mesh_root = state_dir.join(MESH_DIR);
    ensure_private_dir(&mesh_root)?;
    let lp = ingress_lock_path(state_dir);

    with_exclusive_lock(&lp, || {
        let mut state = read_ingress_state_unlocked(state_dir)?;

        // Gate 4: Monotonic fencing `epoch` check (anti-split-brain).
        if let Some(ep) = envelope.epoch {
            if let Some(ref wd_id) = envelope.watchdog_id {
                if let Some(rec) = crate::watchdog::get(state_dir, wd_id)? {
                    if rec.epoch > ep {
                        return Ok(IngressDecision::Reject {
                            code: 409,
                            reason: format!("fencing_rejected:watchdog_epoch_{}", rec.epoch),
                        });
                    }
                }
            }
            let scope = fencing_scope(envelope);
            if let Some(&hw) = state.epoch_watermarks.get(&scope) {
                if hw > ep {
                    return Ok(IngressDecision::Reject {
                        code: 409,
                        reason: format!("fencing_rejected:watermark_{hw}"),
                    });
                }
            }
        }

        // Gate 5: Idempotent `msg_id` deduplication (pruning expired entries first).
        prune_seen_msg_ids(&mut state.seen_msg_ids, now_ms, None);
        if state.seen_msg_ids.contains_key(&envelope.msg_id) {
            return Ok(IngressDecision::Duplicate {
                msg_id: envelope.msg_id.clone(),
            });
        }

        // Gate 6: Commit state & demote privilege to `SenderRelation::Peer`.
        state.schema = INGRESS_STATE_SCHEMA;
        state.seen_msg_ids.insert(envelope.msg_id.clone(), now_ms);
        if let Some(ep) = envelope.epoch {
            let scope = fencing_scope(envelope);
            let watermark = state.epoch_watermarks.entry(scope).or_insert(0);
            if ep > *watermark {
                *watermark = ep;
            }
        }
        prune_seen_msg_ids(&mut state.seen_msg_ids, now_ms, Some(&envelope.msg_id));

        let path = ingress_state_path(state_dir);
        let mut text =
            serde_json::to_string_pretty(&state).context("serialize mesh ingress state")?;
        text.push('\n');
        write_atomic_private(&path, text.as_bytes())
            .with_context(|| format!("write mesh ingress state {}", path.display()))?;

        let sender_label = if is_local_instance {
            format!("instance:{}:{}", envelope.from_instance, envelope.from_slot)
        } else {
            format!(
                "peer:{}/{}:{}",
                envelope.from_device, envelope.from_instance, envelope.from_slot
            )
        };

        Ok(IngressDecision::Accept {
            demoted_relation: SenderRelation::Peer,
            sender_label,
        })
    })
}

/// Outcome of [`outbox_enqueue`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutboxEnqueueResult {
    pub queued: bool,
    pub folded: bool,
    pub folded_count: u32,
    pub pending_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct OutboxFile {
    #[serde(default = "default_outbox_schema")]
    schema: u32,
    #[serde(default)]
    envelopes: Vec<MeshEnvelope>,
}

fn default_outbox_schema() -> u32 {
    OUTBOX_FILE_SCHEMA
}

impl Default for OutboxFile {
    fn default() -> Self {
        Self {
            schema: OUTBOX_FILE_SCHEMA,
            envelopes: Vec::new(),
        }
    }
}

/// `<state_dir>/mesh/outbox`.
pub fn outbox_dir(state_dir: &Path) -> PathBuf {
    state_dir.join(MESH_DIR).join(OUTBOX_SUBDIR)
}

/// `<state_dir>/mesh/outbox/<peer>.json`.
pub fn outbox_peer_path(state_dir: &Path, peer: &str) -> Result<PathBuf> {
    let valid = validate_slug(peer)?;
    Ok(outbox_dir(state_dir).join(format!("{valid}.json")))
}

fn outbox_lock_path(state_dir: &Path, peer: &str) -> Result<PathBuf> {
    let valid = validate_slug(peer)?;
    Ok(outbox_dir(state_dir).join(format!(".{valid}.lock")))
}

fn read_outbox_file_unlocked(path: &Path) -> Result<OutboxFile> {
    let raw = match read_no_follow(path, MAX_OUTBOX_FILE_BYTES) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(OutboxFile::default()),
        Err(e) => return Err(e).with_context(|| format!("read mesh outbox {}", path.display())),
    };
    let mut file: OutboxFile = serde_json::from_slice(&raw)
        .with_context(|| format!("parse mesh outbox {}", path.display()))?;
    if file.schema > OUTBOX_FILE_SCHEMA {
        bail!(
            "mesh outbox schema {} is newer than supported schema {OUTBOX_FILE_SCHEMA}",
            file.schema
        );
    }
    if file.schema == 0 {
        file.schema = OUTBOX_FILE_SCHEMA;
    }
    Ok(file)
}

fn write_outbox_file_unlocked(path: &Path, file: &OutboxFile) -> Result<()> {
    let mut text = serde_json::to_string_pretty(file).context("serialize mesh outbox JSON")?;
    text.push('\n');
    write_atomic_private(path, text.as_bytes())
        .with_context(|| format!("write mesh outbox {}", path.display()))?;
    Ok(())
}

fn sort_envelopes(envelopes: &mut [MeshEnvelope]) {
    envelopes.sort_by(|a, b| {
        a.priority
            .rank()
            .cmp(&b.priority.rank())
            .then_with(|| a.created_at_ms.cmp(&b.created_at_ms))
            .then_with(|| a.msg_id.cmp(&b.msg_id))
    });
}

/// Enqueue `envelope` into the local durable outbox for `peer` (`<state_dir>/mesh/outbox/<peer>.json`).
///
/// Behavior:
/// - Prunes expired envelopes (`expires_at_ms <= now_ms`).
/// - Returns `queued: false` idempotently if `envelope.msg_id` is already present.
/// - If `envelope.dedup_key` is `Some(dk)`, folds in place onto an existing entry with
///   matching `(to_instance, to_slot, dedup_key)` while incrementing `folded_count = prev.folded_count + 1`.
/// - Enforces [`MAX_OUTBOX_PER_PEER`] (200) by evicting the oldest entry (`created_at_ms`) when full.
pub fn outbox_enqueue(
    state_dir: &Path,
    peer: &str,
    mut envelope: MeshEnvelope,
    now_ms: i64,
) -> Result<OutboxEnqueueResult> {
    require_absolute_state_dir(state_dir)?;
    let valid_peer = validate_slug(peer)?;
    envelope.validate()?;
    if envelope.expires_at_ms <= now_ms {
        bail!("cannot enqueue expired mesh envelope `{}`", envelope.msg_id);
    }

    let mesh_root = state_dir.join(MESH_DIR);
    ensure_private_dir(&mesh_root)?;
    let ob_dir = outbox_dir(state_dir);
    ensure_private_dir(&ob_dir)?;

    let path = outbox_peer_path(state_dir, valid_peer)?;
    let lp = outbox_lock_path(state_dir, valid_peer)?;

    with_exclusive_lock(&lp, || {
        let mut file = read_outbox_file_unlocked(&path)?;
        let before_prune = file.envelopes.len();
        file.envelopes.retain(|e| e.expires_at_ms > now_ms);
        let pruned = file.envelopes.len() != before_prune;

        // Idempotent `msg_id` check.
        if let Some(existing) = file.envelopes.iter().find(|e| e.msg_id == envelope.msg_id) {
            let folded_count = existing.folded_count;
            let pending_count = file.envelopes.len();
            if pruned {
                file.schema = OUTBOX_FILE_SCHEMA;
                write_outbox_file_unlocked(&path, &file)?;
            }
            return Ok(OutboxEnqueueResult {
                queued: false,
                folded: false,
                folded_count,
                pending_count,
            });
        }

        // `dedup_key` folding onto matching `(to_instance, to_slot, dedup_key)`.
        if let Some(ref dk) = envelope.dedup_key {
            if let Some(existing) = file.envelopes.iter_mut().find(|e| {
                e.to_instance == envelope.to_instance
                    && e.to_slot == envelope.to_slot
                    && e.dedup_key.as_deref() == Some(dk.as_str())
            }) {
                let next_folded_count = existing.folded_count.saturating_add(1);
                envelope.folded_count = next_folded_count;
                *existing = envelope;
                file.schema = OUTBOX_FILE_SCHEMA;
                write_outbox_file_unlocked(&path, &file)?;
                return Ok(OutboxEnqueueResult {
                    queued: true,
                    folded: true,
                    folded_count: next_folded_count,
                    pending_count: file.envelopes.len(),
                });
            }
        }

        // Cap enforcement: evict oldest entry by `created_at_ms` when full.
        while file.envelopes.len() >= MAX_OUTBOX_PER_PEER {
            let oldest_idx = file
                .envelopes
                .iter()
                .enumerate()
                .min_by_key(|(idx, e)| (e.created_at_ms, *idx))
                .map(|(idx, _)| idx)
                .unwrap_or(0);
            file.envelopes.remove(oldest_idx);
        }

        let folded_count = envelope.folded_count;
        file.envelopes.push(envelope);
        file.schema = OUTBOX_FILE_SCHEMA;
        write_outbox_file_unlocked(&path, &file)?;

        Ok(OutboxEnqueueResult {
            queued: true,
            folded: false,
            folded_count,
            pending_count: file.envelopes.len(),
        })
    })
}

/// List non-expired envelopes queued for `peer`, sorted `Urgent`-first then `created_at_ms` FIFO.
pub fn outbox_list(state_dir: &Path, peer: &str, now_ms: i64) -> Result<Vec<MeshEnvelope>> {
    require_absolute_state_dir(state_dir)?;
    let valid_peer = validate_slug(peer)?;
    let path = outbox_peer_path(state_dir, valid_peer)?;
    let mut envelopes = read_outbox_file_unlocked(&path)?.envelopes;
    envelopes.retain(|e| e.expires_at_ms > now_ms);
    sort_envelopes(&mut envelopes);
    Ok(envelopes)
}

/// Return all peers with pending outbox files as sorted `(peer, count)` pairs.
pub fn outbox_list_peers(state_dir: &Path) -> Result<Vec<(String, usize)>> {
    require_absolute_state_dir(state_dir)?;
    let dir = outbox_dir(state_dir);
    match fs::symlink_metadata(&dir) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.is_dir() {
                bail!(
                    "mesh outbox directory is not a real directory: {}",
                    dir.display()
                );
            }
        }
    }

    let mut peers = Vec::new();
    for entry in fs::read_dir(&dir)? {
        let Ok(entry) = entry else { continue };
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let Some(peer) = name.strip_suffix(".json") else {
            continue;
        };
        if validate_slug(peer).is_err() {
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() || !meta.is_file() {
            continue;
        }
        if let Ok(file) = read_outbox_file_unlocked(&path) {
            if !file.envelopes.is_empty() {
                peers.push((peer.to_string(), file.envelopes.len()));
            }
        }
    }
    peers.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(peers)
}

/// Acknowledge and remove `msg_ids` from `peer`'s outbox (also pruning expired entries),
/// deleting `<peer>.json` cleanly once empty. Returns the number of acknowledged messages removed.
pub fn outbox_ack(state_dir: &Path, peer: &str, msg_ids: &[String], now_ms: i64) -> Result<usize> {
    require_absolute_state_dir(state_dir)?;
    let valid_peer = validate_slug(peer)?;
    let path = outbox_peer_path(state_dir, valid_peer)?;

    match fs::symlink_metadata(&path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(e.into()),
        Ok(meta) if meta.file_type().is_symlink() => {
            bail!("refusing to follow symlink at {}", path.display());
        }
        Ok(_) => {}
    }

    let lp = outbox_lock_path(state_dir, valid_peer)?;
    with_exclusive_lock(&lp, || {
        let mut file = read_outbox_file_unlocked(&path)?;
        let ack_set: HashSet<&str> = msg_ids.iter().map(String::as_str).collect();

        let mut acked = 0usize;
        let mut pruned_expired = false;
        file.envelopes.retain(|env| {
            if ack_set.contains(env.msg_id.as_str()) {
                acked += 1;
                return false;
            }
            if env.expires_at_ms <= now_ms {
                pruned_expired = true;
                return false;
            }
            true
        });

        if file.envelopes.is_empty() {
            match fs::remove_file(&path) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
        } else if acked > 0 || pruned_expired {
            file.schema = OUTBOX_FILE_SCHEMA;
            write_outbox_file_unlocked(&path, &file)?;
        }

        Ok(acked)
    })
}

/// Export all non-expired pending outbox envelopes destined for `target_device_or_peer`
/// (supporting pull-on-wake whether matched by peer filename or `envelope.to_device`),
/// sorted `Urgent`-first then `created_at_ms` FIFO.
pub fn outbox_export_for_device(
    state_dir: &Path,
    target_device_or_peer: &str,
    now_ms: i64,
) -> Result<Vec<MeshEnvelope>> {
    require_absolute_state_dir(state_dir)?;
    let target = validate_slug(target_device_or_peer)?;
    let dir = outbox_dir(state_dir);
    match fs::symlink_metadata(&dir) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.is_dir() {
                bail!(
                    "mesh outbox directory is not a real directory: {}",
                    dir.display()
                );
            }
        }
    }

    let mut seen_ids = HashSet::new();
    let mut out = Vec::new();
    for entry in fs::read_dir(&dir)? {
        let Ok(entry) = entry else { continue };
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let Some(peer) = name.strip_suffix(".json") else {
            continue;
        };
        if validate_slug(peer).is_err() {
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() || !meta.is_file() {
            continue;
        }
        let Ok(file) = read_outbox_file_unlocked(&path) else {
            continue;
        };
        let peer_matches = peer.eq_ignore_ascii_case(target);
        for env in file.envelopes {
            if env.expires_at_ms <= now_ms {
                continue;
            }
            if (peer_matches || env.to_device.eq_ignore_ascii_case(target))
                && seen_ids.insert(env.msg_id.clone())
            {
                out.push(env);
            }
        }
    }

    sort_envelopes(&mut out);
    Ok(out)
}

/// Resolve a `[instances.<name>] state_dir` string safely within `home`.
///
/// - Expands leading `~/` against `home` (rejects `~otheruser/...` and relative paths).
/// - Rejects control characters and any `..` path component.
/// - Requires containment inside `home` (lexically and canonically when `home` exists).
/// - Refuses any symlink along components beneath `home` and refuses non-directory leaves.
pub fn resolve_local_instance_state_dir(raw: &str, home: &Path) -> Result<PathBuf> {
    resolve_local_instance_state_dir_within(raw, home, &[home])
}

/// Like [`resolve_local_instance_state_dir`], additionally permitting paths contained
/// inside `allowed_root` (useful for tests or dedicated non-home storage roots).
pub fn resolve_local_instance_state_dir_with_root(
    raw: &str,
    home: &Path,
    allowed_root: &Path,
) -> Result<PathBuf> {
    resolve_local_instance_state_dir_within(raw, home, &[home, allowed_root])
}

fn normalize_lexical(path: &Path) -> Result<PathBuf> {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::ParentDir => {
                bail!(
                    "local instance state_dir `{}` must not contain `..` traversal",
                    path.display()
                );
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    if !out.is_absolute() {
        bail!(
            "local instance state_dir `{}` must be an absolute path",
            path.display()
        );
    }
    Ok(out)
}

fn resolve_local_instance_state_dir_within(
    raw: &str,
    home: &Path,
    allowed_roots: &[&Path],
) -> Result<PathBuf> {
    if raw.chars().any(char::is_control) {
        bail!("invalid local instance state_dir: control characters are not allowed");
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        bail!("invalid local instance state_dir: cannot be empty");
    }
    if !home.is_absolute() {
        bail!("home directory `{}` must be absolute", home.display());
    }

    let expanded = if trimmed == "~" {
        home.to_path_buf()
    } else if let Some(rest) = trimmed.strip_prefix("~/") {
        home.join(rest)
    } else if trimmed.starts_with('~') {
        bail!("invalid local instance state_dir `{trimmed}`: only `~/...` expansion is supported");
    } else if trimmed.starts_with('/') {
        PathBuf::from(trimmed)
    } else {
        bail!("invalid local instance state_dir `{trimmed}`: must be absolute or start with `~/`");
    };

    let normalized = normalize_lexical(&expanded)?;

    // Match against one of the allowed roots (checking both lexical and canonical forms
    // so platform symlinks like macOS `/var` -> `/private/var` work seamlessly).
    let mut matched: Option<(PathBuf, Option<PathBuf>, PathBuf)> = None;
    for root in allowed_roots {
        if !root.is_absolute() {
            continue;
        }
        let norm_root = normalize_lexical(root)?;
        let canon_root = fs::canonicalize(&norm_root).ok();

        if let Ok(rel) = normalized.strip_prefix(&norm_root) {
            matched = Some((norm_root, canon_root, rel.to_path_buf()));
            break;
        }
        if let Some(ref cr) = canon_root {
            if let Ok(rel) = normalized.strip_prefix(cr) {
                matched = Some((cr.clone(), Some(cr.clone()), rel.to_path_buf()));
                break;
            }
        }
    }

    let Some((base_root, canon_root, rel_tail)) = matched else {
        bail!(
            "local instance state_dir `{}` escapes allowed home root `{}`",
            normalized.display(),
            home.display()
        );
    };

    // Walk every existing component beneath `base_root` to reject symlinks and non-dir leaves.
    let mut probe = base_root.clone();
    let mut deepest_existing = if base_root.exists() {
        Some(base_root)
    } else {
        None
    };

    let tail_components: Vec<Component<'_>> = rel_tail.components().collect();
    for (idx, comp) in tail_components.iter().enumerate() {
        probe.push(comp.as_os_str());
        match fs::symlink_metadata(&probe) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => break,
            Err(e) => {
                return Err(e).with_context(|| {
                    format!(
                        "inspect local instance state_dir component {}",
                        probe.display()
                    )
                });
            }
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    bail!(
                        "refusing symlink in local instance state_dir: {}",
                        probe.display()
                    );
                }
                let is_leaf = idx + 1 == tail_components.len();
                if !meta.is_dir() {
                    if is_leaf {
                        bail!(
                            "local instance state_dir is not a directory: {}",
                            probe.display()
                        );
                    }
                    bail!(
                        "local instance state_dir ancestor is not a directory: {}",
                        probe.display()
                    );
                }
                deepest_existing = Some(probe.clone());
            }
        }
    }

    if let (Some(ref cr), Some(ref deepest)) = (canon_root, deepest_existing) {
        let canon_deepest = fs::canonicalize(deepest).with_context(|| {
            format!(
                "canonicalize local instance state_dir {}",
                deepest.display()
            )
        })?;
        if !canon_deepest.starts_with(cr) {
            bail!(
                "local instance state_dir `{}` resolves outside allowed root `{}`",
                normalized.display(),
                cr.display()
            );
        }
    }

    Ok(normalized)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{symlink, PermissionsExt};

    use crate::config::{LocalInstanceConfig, PeerConfig};
    use crate::watchdog::{self, RegisterInput, WatchdogMode};

    fn sample_envelope(msg_id: &str, created_at_ms: i64, ttl_ms: i64) -> MeshEnvelope {
        MeshEnvelope {
            schema: MESH_ENVELOPE_SCHEMA,
            msg_id: msg_id.to_string(),
            from_device: "studio-b".to_string(),
            from_instance: "default".to_string(),
            from_slot: "watcher".to_string(),
            to_device: "workstation-a".to_string(),
            to_instance: "default".to_string(),
            to_slot: "worker-1".to_string(),
            priority: SlotMessagePriority::Normal,
            kind: SlotMessageKind::Chat,
            text: "build check complete".to_string(),
            dedup_key: None,
            epoch: None,
            watchdog_id: None,
            created_at_ms,
            expires_at_ms: created_at_ms + ttl_ms,
            folded_count: 0,
        }
    }

    fn cfg_with_peer(peer_name: &str, allow_inbound: bool) -> Config {
        let mut cfg = Config::default();
        cfg.mesh.device_id = Some("workstation-a".to_string());
        cfg.mesh.instance_id = "default".to_string();
        cfg.peers.insert(
            peer_name.to_string(),
            PeerConfig {
                ssh_host: format!("{peer_name}-ssh"),
                allow_inbound,
                ..PeerConfig::default()
            },
        );
        cfg
    }

    #[test]
    fn parse_mesh_address_supports_all_forms_and_local_collapse() {
        // Bare local slot (backwards-compatible).
        assert_eq!(
            parse_mesh_address("worker-1", "workstation-a", "default").unwrap(),
            MeshAddress::LocalSlot {
                slot: "worker-1".into()
            }
        );
        assert_eq!(
            parse_mesh_address("  研发-1  ", "workstation-a", "default").unwrap(),
            MeshAddress::LocalSlot {
                slot: "研发-1".into()
            }
        );

        // `#<instance>:<slot>` and collapse when matching local_instance_id.
        assert_eq!(
            parse_mesh_address("#sandbox:worker-1", "workstation-a", "default").unwrap(),
            MeshAddress::LocalInstance {
                instance: "sandbox".into(),
                slot: "worker-1".into()
            }
        );
        assert_eq!(
            parse_mesh_address("#default:worker-1", "workstation-a", "default").unwrap(),
            MeshAddress::LocalSlot {
                slot: "worker-1".into()
            }
        );

        // `<peer>:<slot>` and local collapse (`local:` & local_device_id case-insensitive).
        assert_eq!(
            parse_mesh_address("studio-b:worker-1", "workstation-a", "default").unwrap(),
            MeshAddress::Remote {
                peer: "studio-b".into(),
                instance: None,
                slot: "worker-1".into()
            }
        );
        assert_eq!(
            parse_mesh_address("local:worker-1", "workstation-a", "default").unwrap(),
            MeshAddress::LocalSlot {
                slot: "worker-1".into()
            }
        );
        assert_eq!(
            parse_mesh_address("Workstation-A:worker-1", "workstation-a", "default").unwrap(),
            MeshAddress::LocalSlot {
                slot: "worker-1".into()
            }
        );

        // `<peer>#<instance>:<slot>` and local collapse.
        assert_eq!(
            parse_mesh_address("studio-b#sandbox:worker-1", "workstation-a", "default").unwrap(),
            MeshAddress::Remote {
                peer: "studio-b".into(),
                instance: Some("sandbox".into()),
                slot: "worker-1".into()
            }
        );
        assert_eq!(
            parse_mesh_address("workstation-a#sandbox:worker-1", "workstation-a", "default")
                .unwrap(),
            MeshAddress::LocalInstance {
                instance: "sandbox".into(),
                slot: "worker-1".into()
            }
        );
        assert_eq!(
            parse_mesh_address("workstation-a#default:worker-1", "workstation-a", "default")
                .unwrap(),
            MeshAddress::LocalSlot {
                slot: "worker-1".into()
            }
        );

        // `<peer>/<instance>/<slot>` and local collapse.
        assert_eq!(
            parse_mesh_address("studio-b/sandbox/worker-1", "workstation-a", "default").unwrap(),
            MeshAddress::Remote {
                peer: "studio-b".into(),
                instance: Some("sandbox".into()),
                slot: "worker-1".into()
            }
        );
        assert_eq!(
            parse_mesh_address("local/default/worker-1", "workstation-a", "default").unwrap(),
            MeshAddress::LocalSlot {
                slot: "worker-1".into()
            }
        );
        assert_eq!(
            parse_mesh_address("Workstation-A/sandbox/worker-1", "workstation-a", "default")
                .unwrap(),
            MeshAddress::LocalInstance {
                instance: "sandbox".into(),
                slot: "worker-1".into()
            }
        );

        // Display round-trip formatting.
        assert_eq!(
            MeshAddress::Remote {
                peer: "studio-b".into(),
                instance: Some("sandbox".into()),
                slot: "worker-1".into()
            }
            .to_string(),
            "studio-b/sandbox/worker-1"
        );
    }

    #[test]
    fn parse_mesh_address_and_ssh_host_reject_injection_and_malformed_inputs() {
        for bad_addr in [
            "",
            "   ",
            "worker\n1",
            "worker\0id",
            "#sandbox",
            "#-bad:worker-1",
            "-oProxyCommand=id:worker-1",
            "-bad/default/worker-1",
            "studio-b/-bad/worker-1",
            "studio-b/default",
            "studio-b/default/worker-1/extra",
            "studio-b//worker-1",
            "a..b:worker-1",
            "studio-b#a..b:worker-1",
            "studio-b:a:b",
            "studio-b:..",
            "studio-b#inst#extra:worker-1",
            "studio-b#inst/default/worker-1",
        ] {
            assert!(
                parse_mesh_address(bad_addr, "workstation-a", "default").is_err(),
                "expected error for malformed address `{bad_addr:?}`"
            );
        }

        for good_host in [
            "studio-b",
            "workstation_a.lan",
            "100.64.0.2",
            "ops@studio-b",
            "2001:db8::1",
        ] {
            assert_eq!(validate_ssh_host(good_host).unwrap(), good_host);
        }

        for bad_host in [
            "",
            "-oProxyCommand=whoami",
            "--evil",
            "ops@-evil",
            "studio b",
            "studio-b;id",
            "studio-b|cat",
            "studio-b$(id)",
            "studio-b`id`",
            "studio-b\nevil",
            "a..b",
            ".hidden",
            "@studio-b",
            "ops@",
            "a@b@c",
        ] {
            assert!(
                validate_ssh_host(bad_host).is_err(),
                "expected error for hostile ssh_host `{bad_host:?}`"
            );
        }
    }

    #[test]
    fn ingress_guard_enforces_all_four_gates_dedup_and_privilege_demotion() {
        let tmp = tempfile::tempdir().unwrap();
        let now = 1_700_000_000_000i64;
        let ttl = 60_000i64;

        // 1. Invalid structure -> 400.
        let cfg = cfg_with_peer("studio-b", true);
        let mut invalid = sample_envelope("msg-bad-schema", now, ttl);
        invalid.schema = 99;
        assert!(matches!(
            evaluate_and_record_ingress(tmp.path(), &cfg, &invalid, Some("studio-b"), false, now)
                .unwrap(),
            IngressDecision::Reject { code: 400, .. }
        ));

        // 2. Provenance mismatch -> 403 peer_mismatch.
        let env = sample_envelope("msg-mismatch", now, ttl);
        assert_eq!(
            evaluate_and_record_ingress(tmp.path(), &cfg, &env, Some("other-peer"), false, now)
                .unwrap(),
            IngressDecision::Reject {
                code: 403,
                reason: "peer_mismatch".into(),
            }
        );

        // 3. Unknown peer fail-closed -> 403 unauthorized_peer.
        let empty_cfg = Config::default();
        assert_eq!(
            evaluate_and_record_ingress(tmp.path(), &empty_cfg, &env, None, false, now).unwrap(),
            IngressDecision::Reject {
                code: 403,
                reason: "unauthorized_peer".into(),
            }
        );

        // 4. Known peer with allow_inbound = false -> 403 unauthorized_peer (even if allow_unknown_peers = true).
        let mut deny_cfg = cfg_with_peer("studio-b", false);
        deny_cfg.mesh.allow_unknown_peers = true;
        assert_eq!(
            evaluate_and_record_ingress(tmp.path(), &deny_cfg, &env, Some("studio-b"), false, now)
                .unwrap(),
            IngressDecision::Reject {
                code: 403,
                reason: "unauthorized_peer".into(),
            }
        );

        // 5. Expired envelope -> 410 expired.
        let expired = sample_envelope("msg-expired", now - 10_000, 10_000);
        assert_eq!(
            evaluate_and_record_ingress(tmp.path(), &cfg, &expired, Some("studio-b"), false, now)
                .unwrap(),
            IngressDecision::Reject {
                code: 410,
                reason: "expired".into(),
            }
        );

        // 6. Valid envelope -> Accept with SenderRelation::Peer and exact sender_label.
        let mut env_ep2 = sample_envelope("msg-ep2-a", now, ttl);
        env_ep2.epoch = Some(2);
        assert_eq!(
            evaluate_and_record_ingress(tmp.path(), &cfg, &env_ep2, Some("studio-b"), false, now)
                .unwrap(),
            IngressDecision::Accept {
                demoted_relation: SenderRelation::Peer,
                sender_label: "peer:studio-b/default:watcher".into(),
            }
        );

        // Check state file permissions are 0o600 and directory is 0o700.
        let state_path = ingress_state_path(tmp.path());
        assert_eq!(
            fs::metadata(&state_path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(
            fs::metadata(state_path.parent().unwrap())
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o700
        );

        // 7. Duplicate msg_id -> Duplicate without re-delivery.
        assert_eq!(
            evaluate_and_record_ingress(
                tmp.path(),
                &cfg,
                &env_ep2,
                Some("studio-b"),
                false,
                now + 500
            )
            .unwrap(),
            IngressDecision::Duplicate {
                msg_id: "msg-ep2-a".into(),
            }
        );

        // 8. Same epoch (2) with a new msg_id is still accepted.
        let mut env_ep2_b = sample_envelope("msg-ep2-b", now + 1_000, ttl);
        env_ep2_b.epoch = Some(2);
        assert!(matches!(
            evaluate_and_record_ingress(
                tmp.path(),
                &cfg,
                &env_ep2_b,
                Some("studio-b"),
                false,
                now + 1_000
            )
            .unwrap(),
            IngressDecision::Accept {
                demoted_relation: SenderRelation::Peer,
                ..
            }
        ));

        // 9. Stale epoch (1 < watermark 2) -> 409 fencing_rejected:watermark_2.
        let mut env_stale = sample_envelope("msg-ep1-stale", now + 2_000, ttl);
        env_stale.epoch = Some(1);
        assert_eq!(
            evaluate_and_record_ingress(
                tmp.path(),
                &cfg,
                &env_stale,
                Some("studio-b"),
                false,
                now + 2_000
            )
            .unwrap(),
            IngressDecision::Reject {
                code: 409,
                reason: "fencing_rejected:watermark_2".into(),
            }
        );

        // 10. Local watchdog epoch > envelope.epoch -> 409 fencing_rejected:watchdog_epoch_N.
        let wd_input = |t| RegisterInput {
            id: "fleet-watch".to_string(),
            mode: WatchdogMode::Fleet,
            slot_id: None,
            slot_name: Some("watcher".to_string()),
            cwd: None,
            probe_cmd: None,
            interval_secs: 60,
            grace_multiplier: 2.5,
            max_strikes: 3,
            holder_host: "workstation-a".to_string(),
            notes: None,
            now_ms: t,
        };
        let _ = watchdog::register(tmp.path(), wd_input(now)).unwrap(); // epoch 1
        let _ = watchdog::register(tmp.path(), wd_input(now + 100)).unwrap(); // epoch 2
        let rec = watchdog::register(tmp.path(), wd_input(now + 200)).unwrap(); // epoch 3
        assert_eq!(rec.epoch, 3);

        let mut env_wd_stale = sample_envelope("msg-wd-stale", now + 3_000, ttl);
        env_wd_stale.watchdog_id = Some("fleet-watch".to_string());
        env_wd_stale.epoch = Some(2);
        assert_eq!(
            evaluate_and_record_ingress(
                tmp.path(),
                &cfg,
                &env_wd_stale,
                Some("studio-b"),
                false,
                now + 3_000
            )
            .unwrap(),
            IngressDecision::Reject {
                code: 409,
                reason: "fencing_rejected:watchdog_epoch_3".into(),
            }
        );

        // Matching watchdog epoch 3 succeeds.
        let mut env_wd_ok = sample_envelope("msg-wd-ok", now + 3_500, ttl);
        env_wd_ok.watchdog_id = Some("fleet-watch".to_string());
        env_wd_ok.epoch = Some(3);
        assert!(matches!(
            evaluate_and_record_ingress(
                tmp.path(),
                &cfg,
                &env_wd_ok,
                Some("studio-b"),
                false,
                now + 3_500
            )
            .unwrap(),
            IngressDecision::Accept {
                demoted_relation: SenderRelation::Peer,
                ..
            }
        ));
    }

    #[test]
    fn ingress_guard_enforces_local_instance_acl() {
        let tmp = tempfile::tempdir().unwrap();
        let now = 1_700_000_000_000i64;
        let ttl = 60_000i64;

        let mut cfg = Config::default();
        cfg.mesh.device_id = Some("workstation-a".to_string());
        cfg.mesh.instance_id = "default".to_string();
        cfg.instances.insert(
            "sandbox".to_string(),
            LocalInstanceConfig {
                state_dir: "~/.local/state/cc-moss-sandbox".to_string(),
                allow_inbound: true,
                allow_outbound: true,
            },
        );
        cfg.instances.insert(
            "blocked".to_string(),
            LocalInstanceConfig {
                state_dir: "~/.local/state/cc-moss-blocked".to_string(),
                allow_inbound: false,
                allow_outbound: true,
            },
        );

        // Allowed local instance.
        let mut ok_env = sample_envelope("msg-inst-ok", now, ttl);
        ok_env.from_device = "workstation-a".to_string();
        ok_env.from_instance = "sandbox".to_string();
        ok_env.from_slot = "worker".to_string();
        assert_eq!(
            evaluate_and_record_ingress(tmp.path(), &cfg, &ok_env, None, true, now).unwrap(),
            IngressDecision::Accept {
                demoted_relation: SenderRelation::Peer,
                sender_label: "instance:sandbox:worker".into(),
            }
        );

        // Explicitly denied local instance.
        let mut blocked_env = sample_envelope("msg-inst-denied", now, ttl);
        blocked_env.from_device = "workstation-a".to_string();
        blocked_env.from_instance = "blocked".to_string();
        assert_eq!(
            evaluate_and_record_ingress(tmp.path(), &cfg, &blocked_env, None, true, now).unwrap(),
            IngressDecision::Reject {
                code: 403,
                reason: "unauthorized_instance".into(),
            }
        );

        // Unknown local instance fails closed.
        let mut unknown_env = sample_envelope("msg-inst-unknown", now, ttl);
        unknown_env.from_device = "workstation-a".to_string();
        unknown_env.from_instance = "unregistered".to_string();
        assert_eq!(
            evaluate_and_record_ingress(tmp.path(), &cfg, &unknown_env, None, true, now).unwrap(),
            IngressDecision::Reject {
                code: 403,
                reason: "unauthorized_instance".into(),
            }
        );

        // Conversion to SlotMessage demotes to Peer with no local from_slot_id.
        let slot_msg = ok_env.to_slot_message("01SLOTTARGET", "instance:sandbox:worker", now);
        assert_eq!(slot_msg.id, "msg-inst-ok");
        assert_eq!(slot_msg.from_slot_id, None);
        assert_eq!(slot_msg.from_relation, SenderRelation::Peer);
        assert_eq!(slot_msg.from_name, "instance:sandbox:worker");
    }

    #[test]
    fn outbox_persistence_folding_priority_ack_export_and_cap() {
        let tmp = tempfile::tempdir().unwrap();
        let now = 1_700_000_000_000i64;
        let ttl = 600_000i64;

        // 1. Enqueue normal + urgent + foldable dedup_key messages.
        let mut n1 = sample_envelope("msg-n1", now, ttl);
        n1.to_device = "studio-b".into();
        n1.dedup_key = Some("status:ci".into());
        n1.text = "ci pending".into();
        let r1 = outbox_enqueue(tmp.path(), "studio-b", n1.clone(), now).unwrap();
        assert_eq!(
            r1,
            OutboxEnqueueResult {
                queued: true,
                folded: false,
                folded_count: 0,
                pending_count: 1,
            }
        );

        // Verify 0o600 permissions on peer outbox file.
        let peer_path = outbox_peer_path(tmp.path(), "studio-b").unwrap();
        assert_eq!(
            fs::metadata(&peer_path).unwrap().permissions().mode() & 0o777,
            0o600
        );

        // Same msg_id is idempotent no-op.
        let r1_dup = outbox_enqueue(tmp.path(), "studio-b", n1, now + 100).unwrap();
        assert!(!r1_dup.queued);
        assert!(!r1_dup.folded);
        assert_eq!(r1_dup.pending_count, 1);

        // Same dedup_key with new msg_id folds in place and increments folded_count.
        let mut n1_fold = sample_envelope("msg-n1-v2", now + 2_000, ttl);
        n1_fold.to_device = "studio-b".into();
        n1_fold.dedup_key = Some("status:ci".into());
        n1_fold.text = "ci passed".into();
        let r_fold = outbox_enqueue(tmp.path(), "studio-b", n1_fold, now + 2_000).unwrap();
        assert_eq!(
            r_fold,
            OutboxEnqueueResult {
                queued: true,
                folded: true,
                folded_count: 1,
                pending_count: 1,
            }
        );

        // Fold a second time -> folded_count == 2.
        let mut n1_fold2 = sample_envelope("msg-n1-v3", now + 3_000, ttl);
        n1_fold2.to_device = "studio-b".into();
        n1_fold2.dedup_key = Some("status:ci".into());
        n1_fold2.text = "ci deployed".into();
        let r_fold2 = outbox_enqueue(tmp.path(), "studio-b", n1_fold2, now + 3_000).unwrap();
        assert!(r_fold2.folded);
        assert_eq!(r_fold2.folded_count, 2);
        assert_eq!(r_fold2.pending_count, 1);

        // Enqueue an urgent message created later -> must sort first.
        let mut u1 = sample_envelope("msg-u1", now + 5_000, ttl);
        u1.to_device = "studio-b".into();
        u1.priority = SlotMessagePriority::Urgent;
        u1.kind = SlotMessageKind::Interrupt;
        u1.text = "urgent alert".into();
        outbox_enqueue(tmp.path(), "studio-b", u1, now + 5_000).unwrap();

        let listed = outbox_list(tmp.path(), "studio-b", now + 5_000).unwrap();
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].msg_id, "msg-u1");
        assert_eq!(listed[1].msg_id, "msg-n1-v3");
        assert_eq!(listed[1].folded_count, 2);
        assert_eq!(listed[1].text, "ci deployed");

        // List peers & pull-on-wake export.
        assert_eq!(
            outbox_list_peers(tmp.path()).unwrap(),
            vec![("studio-b".to_string(), 2)]
        );
        let exported = outbox_export_for_device(tmp.path(), "studio-b", now + 5_000).unwrap();
        assert_eq!(exported.len(), 2);
        assert_eq!(exported[0].msg_id, "msg-u1");

        // Ack first message -> 1 left.
        let acked1 =
            outbox_ack(tmp.path(), "studio-b", &["msg-u1".to_string()], now + 6_000).unwrap();
        assert_eq!(acked1, 1);
        assert_eq!(
            outbox_list(tmp.path(), "studio-b", now + 6_000)
                .unwrap()
                .len(),
            1
        );
        assert!(peer_path.exists());

        // Ack last message -> file deleted cleanly.
        let acked2 = outbox_ack(
            tmp.path(),
            "studio-b",
            &["msg-n1-v3".to_string()],
            now + 7_000,
        )
        .unwrap();
        assert_eq!(acked2, 1);
        assert!(!peer_path.exists());
        assert!(outbox_list_peers(tmp.path()).unwrap().is_empty());

        // Cap enforcement: enqueue MAX_OUTBOX_PER_PEER + 5 -> oldest 5 evicted.
        for i in 0..(MAX_OUTBOX_PER_PEER + 5) {
            let mut m = sample_envelope(&format!("cap-{i:03}"), now + (i as i64) * 10, ttl);
            m.to_device = "lab-node".into();
            outbox_enqueue(tmp.path(), "lab-node", m, now + (i as i64) * 10).unwrap();
        }
        let capped = outbox_list(tmp.path(), "lab-node", now + 10_000).unwrap();
        assert_eq!(capped.len(), MAX_OUTBOX_PER_PEER);
        assert_eq!(capped[0].msg_id, "cap-005");
        assert_eq!(capped[MAX_OUTBOX_PER_PEER - 1].msg_id, "cap-204");
    }

    #[test]
    fn outbox_and_ingress_refuse_symlinks() {
        let tmp = tempfile::tempdir().unwrap();
        let now = 1_700_000_000_000i64;
        let ttl = 60_000i64;

        let decoy = tmp.path().join("decoy.json");
        fs::write(&decoy, b"{}").unwrap();

        // Symlink at outbox peer file is refused on enqueue, list, and ack.
        let ob_dir = outbox_dir(tmp.path());
        ensure_private_dir(&ob_dir).unwrap();
        let sym_outbox = ob_dir.join("studio-b.json");
        symlink(&decoy, &sym_outbox).unwrap();

        let env = sample_envelope("msg-sym-1", now, ttl);
        assert!(outbox_enqueue(tmp.path(), "studio-b", env.clone(), now).is_err());
        assert!(outbox_list(tmp.path(), "studio-b", now).is_err());
        assert!(outbox_ack(tmp.path(), "studio-b", &["msg-sym-1".into()], now).is_err());

        // Symlink at ingress-state.json is refused.
        let sym_ingress = ingress_state_path(tmp.path());
        symlink(&decoy, &sym_ingress).unwrap();
        let cfg = cfg_with_peer("studio-b", true);
        assert!(
            evaluate_and_record_ingress(tmp.path(), &cfg, &env, Some("studio-b"), false, now)
                .is_err()
        );
    }

    #[test]
    fn resolve_local_instance_state_dir_expands_tilde_and_blocks_escapes() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        let outside = tmp.path().join("outside");
        fs::create_dir_all(&home).unwrap();
        fs::create_dir_all(&outside).unwrap();

        // `~/...` expands cleanly inside home even if target does not exist yet.
        let resolved =
            resolve_local_instance_state_dir("~/.local/state/cc-moss-sandbox", &home).unwrap();
        assert_eq!(resolved, home.join(".local/state/cc-moss-sandbox"));

        // Explicit absolute path inside home works.
        let existing = home.join("inst-a");
        fs::create_dir_all(&existing).unwrap();
        assert_eq!(
            resolve_local_instance_state_dir(existing.to_str().unwrap(), &home).unwrap(),
            existing
        );

        // Rejects `..` traversal, `~otheruser`, relative paths, control chars, and outside-home paths.
        for bad in [
            "",
            "relative/path",
            "~otheruser/state",
            "~/../outside",
            "~/a/../../outside",
            outside.to_str().unwrap(),
            "/etc",
            "~/bad\npath",
        ] {
            assert!(
                resolve_local_instance_state_dir(bad, &home).is_err(),
                "expected rejection for `{bad}`"
            );
        }

        // Rejects symlink leaf and symlink intermediate component.
        let sym_escape = home.join("escape-link");
        symlink(&outside, &sym_escape).unwrap();
        assert!(resolve_local_instance_state_dir("~/escape-link", &home).is_err());
        assert!(resolve_local_instance_state_dir("~/escape-link/sub", &home).is_err());

        // Rejects non-directory file at leaf.
        let regular_file = home.join("not-a-dir");
        fs::write(&regular_file, b"hi").unwrap();
        assert!(resolve_local_instance_state_dir("~/not-a-dir", &home).is_err());

        // `resolve_local_instance_state_dir_with_root` allows explicit extra root.
        assert_eq!(
            resolve_local_instance_state_dir_with_root(outside.to_str().unwrap(), &home, &outside)
                .unwrap(),
            outside
        );
    }

    #[test]
    fn envelope_size_bounds_and_ingress_pruning_and_alias_export() {
        let tmp = tempfile::tempdir().unwrap();
        let now = 1_700_000_000_000i64;
        let ttl = 60_000i64;

        // Envelope validation rejects oversized text (>192 KiB) and empty text.
        let mut big = sample_envelope("msg-big", now, ttl);
        big.text = "x".repeat(MAX_ENVELOPE_TEXT_BYTES + 1);
        assert!(big.validate().is_err());

        let mut empty = sample_envelope("msg-empty", now, ttl);
        empty.text = "   \t ".into();
        assert!(empty.validate().is_err());

        // `from_json_bounded` enforces MAX_ENVELOPE_BYTES (256 KiB).
        let huge_bytes = vec![b' '; MAX_ENVELOPE_BYTES + 1];
        assert!(MeshEnvelope::from_json_bounded(&huge_bytes).is_err());

        // Valid JSON round-trips cleanly through `from_json_bounded`.
        let valid = sample_envelope("msg-json-ok", now, ttl);
        let raw = serde_json::to_vec(&valid).unwrap();
        assert_eq!(MeshEnvelope::from_json_bounded(&raw).unwrap(), valid);

        // `allow_unknown_peers = true` accepts unlisted peer with Peer demotion.
        let mut open_cfg = Config::default();
        open_cfg.mesh.allow_unknown_peers = true;
        assert_eq!(
            evaluate_and_record_ingress(tmp.path(), &open_cfg, &valid, None, false, now).unwrap(),
            IngressDecision::Accept {
                demoted_relation: SenderRelation::Peer,
                sender_label: "peer:studio-b/default:watcher".into(),
            }
        );

        // Self local-instance (`from_instance == cfg.mesh.instance_id`) is permitted.
        let mut self_inst_env = sample_envelope("msg-self-inst", now, ttl);
        self_inst_env.from_device = "workstation-a".into();
        self_inst_env.from_instance = "default".into();
        let default_cfg = Config::default();
        assert_eq!(
            evaluate_and_record_ingress(tmp.path(), &default_cfg, &self_inst_env, None, true, now)
                .unwrap(),
            IngressDecision::Accept {
                demoted_relation: SenderRelation::Peer,
                sender_label: "instance:default:watcher".into(),
            }
        );

        // `prune_seen_msg_ids` removes entries past 48h TTL and caps at MAX_SEEN_MSG_IDS.
        let mut seen = BTreeMap::new();
        seen.insert("old-expired".to_string(), now - SEEN_MSG_TTL_MS - 1);
        for i in 0..(MAX_SEEN_MSG_IDS + 25) {
            seen.insert(format!("id-{i:04}"), now - 10_000 + i as i64);
        }
        prune_seen_msg_ids(&mut seen, now, Some("id-0000"));
        assert!(!seen.contains_key("old-expired"));
        assert!(seen.contains_key("id-0000"));
        assert_eq!(seen.len(), MAX_SEEN_MSG_IDS);

        // `outbox_export_for_device` also matches envelopes by `to_device` even when queued under a peer alias.
        let mut alias_env = sample_envelope("msg-alias-export", now, ttl);
        alias_env.to_device = "studio-b".into();
        outbox_enqueue(tmp.path(), "office-alias", alias_env, now).unwrap();
        let exported = outbox_export_for_device(tmp.path(), "studio-b", now).unwrap();
        assert_eq!(exported.len(), 1);
        assert_eq!(exported[0].msg_id, "msg-alias-export");
    }
}
