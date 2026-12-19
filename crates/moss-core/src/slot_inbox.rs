//! Per-slot durable message inbox (`<state>/inboxes/<slot_id>/<ulid>.json`).
//!
//! All storage uses [`crate::fs_atomic`] (`0o600` files, `0o700` dirs, `O_NOFOLLOW`,
//! per-slot `flock`, and atomic rename) with a hard cap of 50 queued messages per
//! slot and a default 24-hour TTL.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};

use crate::fs_atomic::{
    ensure_private_dir, read_no_follow, with_exclusive_lock, write_atomic_private,
};
use crate::slot::now_ms;

/// Envelope schema version.
pub const SCHEMA_VERSION: u32 = 1;

/// Maximum pending (`Queued` / `Delivering`) messages allowed per slot.
pub const MAX_QUEUED_PER_SLOT: usize = 50;

/// Default time-to-live for queued slot messages (24 hours).
pub const DEFAULT_TTL_MS: i64 = 24 * 60 * 60 * 1000;

/// Lease duration for an in-flight `Delivering` message before another process
/// may reclaim it (e.g. if the original delivery process crashed mid-flight).
pub const DELIVERING_LEASE_MS: i64 = 15_000;

/// Retention window for terminal (`Delivered` / `Expired` / `Failed`) records
/// after expiry before disk cleanup removes the JSON file (24 hours).
const TERMINAL_RETENTION_MS: i64 = 24 * 60 * 60 * 1000;

/// Maximum JSON size accepted when reading a slot message file (256 KiB).
const MAX_MESSAGE_BYTES: usize = 256 * 1024;

/// Organizational relationship of the sender relative to the target slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SenderRelation {
    Owner,
    Superior,
    Subordinate,
    Peer,
    SystemHook,
    Cron,
}

impl SenderRelation {
    pub fn as_str(self) -> &'static str {
        match self {
            SenderRelation::Owner => "owner",
            SenderRelation::Superior => "superior",
            SenderRelation::Subordinate => "subordinate",
            SenderRelation::Peer => "peer",
            SenderRelation::SystemHook => "system_hook",
            SenderRelation::Cron => "cron",
        }
    }
}

/// Semantic category of a per-slot inbox message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SlotMessageKind {
    Chat,
    Callback,
    HookEvent,
    Cron,
    Interrupt,
}

impl SlotMessageKind {
    pub fn as_str(self) -> &'static str {
        match self {
            SlotMessageKind::Chat => "chat",
            SlotMessageKind::Callback => "callback",
            SlotMessageKind::HookEvent => "hook_event",
            SlotMessageKind::Cron => "cron",
            SlotMessageKind::Interrupt => "interrupt",
        }
    }
}

/// Delivery priority: `Urgent` drains before `Normal`, FIFO within each tier.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SlotMessagePriority {
    Urgent,
    #[default]
    Normal,
}

impl SlotMessagePriority {
    pub fn as_str(self) -> &'static str {
        match self {
            SlotMessagePriority::Urgent => "urgent",
            SlotMessagePriority::Normal => "normal",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "urgent" | "high" => Some(SlotMessagePriority::Urgent),
            "normal" | "default" => Some(SlotMessagePriority::Normal),
            _ => None,
        }
    }

    pub fn rank(self) -> u8 {
        match self {
            SlotMessagePriority::Urgent => 0,
            SlotMessagePriority::Normal => 1,
        }
    }
}

/// Lifecycle state of a [`SlotMessage`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SlotMessageStatus {
    #[default]
    Queued,
    Delivering,
    Delivered,
    Expired,
    Failed,
}

impl SlotMessageStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            SlotMessageStatus::Queued => "queued",
            SlotMessageStatus::Delivering => "delivering",
            SlotMessageStatus::Delivered => "delivered",
            SlotMessageStatus::Expired => "expired",
            SlotMessageStatus::Failed => "failed",
        }
    }

    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            SlotMessageStatus::Delivered | SlotMessageStatus::Expired | SlotMessageStatus::Failed
        )
    }

    pub fn is_pending(self) -> bool {
        !self.is_terminal()
    }
}

/// Persistent message envelope stored at `<state>/inboxes/<target_slot_id>/<id>.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlotMessage {
    pub schema: u32,
    pub id: String,
    pub target_slot_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_slot_id: Option<String>,
    pub from_name: String,
    pub from_relation: SenderRelation,
    pub kind: SlotMessageKind,
    pub priority: SlotMessagePriority,
    pub text: String,
    pub created_at_ms: i64,
    pub expires_at_ms: i64,
    pub attempts: u32,
    pub next_attempt_at_ms: i64,
    pub status: SlotMessageStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivering_since_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivered_at_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dedup_key: Option<String>,
}

impl SlotMessage {
    /// Construct a new queued [`SlotMessage`] with a fresh ULID and 24h TTL.
    pub fn new(
        target_slot_id: impl Into<String>,
        from_slot_id: Option<String>,
        from_name: impl Into<String>,
        from_relation: SenderRelation,
        kind: SlotMessageKind,
        priority: SlotMessagePriority,
        text: impl Into<String>,
    ) -> Self {
        let now = now_ms();
        Self {
            schema: SCHEMA_VERSION,
            id: ulid::Ulid::generate().to_string(),
            target_slot_id: target_slot_id.into(),
            from_slot_id,
            from_name: from_name.into(),
            from_relation,
            kind,
            priority,
            text: text.into(),
            created_at_ms: now,
            expires_at_ms: now.saturating_add(DEFAULT_TTL_MS),
            attempts: 0,
            next_attempt_at_ms: now,
            status: SlotMessageStatus::Queued,
            delivering_since_ms: None,
            delivered_at_ms: None,
            last_error: None,
            dedup_key: None,
        }
    }

    /// Whether this message may be claimed for delivery at `now_ms`.
    ///
    /// - `Queued` messages are claimable once `next_attempt_at_ms <= now_ms`.
    /// - `Delivering` messages are only re-claimable once their lease expires
    ///   (`delivering_since_ms` is absent or at least [`DELIVERING_LEASE_MS`] old).
    /// - Terminal (`Delivered` / `Expired` / `Failed`) messages are never claimable.
    pub fn is_claimable(&self, now_ms: i64) -> bool {
        match self.status {
            SlotMessageStatus::Queued => self.next_attempt_at_ms <= now_ms,
            SlotMessageStatus::Delivering => self
                .delivering_since_ms
                .is_none_or(|t| now_ms.saturating_sub(t) >= DELIVERING_LEASE_MS),
            SlotMessageStatus::Delivered
            | SlotMessageStatus::Expired
            | SlotMessageStatus::Failed => false,
        }
    }

    pub fn with_id(mut self, id: impl Into<String>) -> Self {
        self.id = id.into();
        self
    }

    pub fn with_dedup_key(mut self, key: impl Into<String>) -> Self {
        let k = key.into();
        self.dedup_key = (!k.trim().is_empty()).then_some(k);
        self
    }

    pub fn with_ttl_ms(mut self, ttl_ms: i64) -> Self {
        self.expires_at_ms = self.created_at_ms.saturating_add(ttl_ms.max(0));
        self
    }
}

/// Root directory for all per-slot inboxes: `<state>/inboxes`.
pub fn inbox_root(state: &Path) -> PathBuf {
    state.join("inboxes")
}

fn validate_path_token(token: &str, label: &str) -> Result<()> {
    if token.is_empty()
        || token == "."
        || token == ".."
        || token.contains('/')
        || token.contains('\\')
        || token.contains('\0')
        || token.starts_with('.')
    {
        bail!("invalid {label}: `{token}`");
    }
    Ok(())
}

fn slot_dir(state: &Path, slot_id: &str) -> Result<PathBuf> {
    validate_path_token(slot_id, "slot_id")?;
    Ok(inbox_root(state).join(slot_id))
}

fn lock_path(dir: &Path) -> PathBuf {
    dir.join(".inbox.lock")
}

/// Path to the per-slot non-blocking delivery lock (`<state>/inboxes/<slot_id>/.deliver.lock`).
pub fn deliver_lock_path(state: &Path, slot_id: &str) -> Result<PathBuf> {
    Ok(slot_dir(state, slot_id)?.join(".deliver.lock"))
}

fn msg_path(dir: &Path, msg_id: &str) -> PathBuf {
    dir.join(format!("{msg_id}.json"))
}

fn read_dir_messages(dir: &Path) -> Result<Vec<SlotMessage>> {
    if !dir.exists() {
        return Ok(Vec::new());
    }
    let meta = fs::symlink_metadata(dir)?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        bail!("inbox directory is not a real directory: {}", dir.display());
    }
    let mut out = Vec::new();
    for entry in fs::read_dir(dir)? {
        let Ok(entry) = entry else { continue };
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name.starts_with('.') || !name.ends_with(".json") {
            continue;
        }
        let Ok(bytes) = read_no_follow(&path, MAX_MESSAGE_BYTES) else {
            continue;
        };
        if let Ok(msg) = serde_json::from_slice::<SlotMessage>(&bytes) {
            out.push(msg);
        }
    }
    Ok(out)
}

fn sort_messages(msgs: &mut [SlotMessage]) {
    msgs.sort_by(|a, b| {
        a.priority
            .rank()
            .cmp(&b.priority.rank())
            .then_with(|| a.created_at_ms.cmp(&b.created_at_ms))
            .then_with(|| a.id.cmp(&b.id))
    });
}

/// Enqueue `msg` into `<state>/inboxes/<target_slot_id>/<id>.json`.
///
/// Enforces optional `dedup_key` idempotency and the [`MAX_QUEUED_PER_SLOT`] (50)
/// pending cap per slot under an exclusive per-slot `flock`.
pub fn enqueue(state: &Path, msg: SlotMessage) -> Result<SlotMessage> {
    let (saved, _) = enqueue_inner(state, msg, false)?;
    Ok(saved)
}

/// Idempotently enqueue `msg` using its caller-supplied `msg.id` (for example a
/// cross-device [`crate::mesh::MeshEnvelope`] `msg_id`).
///
/// Returns `(saved_or_existing, inserted)`. If a message with the same `msg.id`
/// already exists in `<target_slot_id>` (or an active `dedup_key` matches), the
/// existing record is returned untouched with `inserted = false`.
pub fn enqueue_with_id(state: &Path, msg: SlotMessage) -> Result<(SlotMessage, bool)> {
    if msg.id.trim().is_empty() {
        bail!("enqueue_with_id requires a non-empty msg.id");
    }
    enqueue_inner(state, msg, true)
}

/// Check whether `<state>/inboxes/<slot_id>/<msg_id>.json` already exists on disk
/// without scanning other slots or following symlinks.
pub fn has_message_id(state: &Path, slot_id: &str, msg_id: &str) -> Result<bool> {
    validate_path_token(slot_id, "slot_id")?;
    validate_path_token(msg_id, "msg_id")?;
    let dir = slot_dir(state, slot_id)?;
    match fs::symlink_metadata(&dir) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e.into()),
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.is_dir() {
                bail!("inbox directory is not a real directory: {}", dir.display());
            }
        }
    }
    let path = msg_path(&dir, msg_id);
    match fs::symlink_metadata(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.is_file() {
                bail!(
                    "inbox message path is not a regular file: {}",
                    path.display()
                );
            }
            Ok(true)
        }
    }
}

fn enqueue_inner(
    state: &Path,
    mut msg: SlotMessage,
    dedup_by_id: bool,
) -> Result<(SlotMessage, bool)> {
    validate_path_token(&msg.target_slot_id, "target_slot_id")?;
    if msg.text.trim().is_empty() {
        bail!("cannot enqueue empty slot message");
    }
    if msg.schema == 0 {
        msg.schema = SCHEMA_VERSION;
    }
    if msg.id.is_empty() {
        msg.id = ulid::Ulid::generate().to_string();
    }
    validate_path_token(&msg.id, "msg_id")?;

    let now = now_ms();
    if msg.created_at_ms <= 0 {
        msg.created_at_ms = now;
    }
    if msg.expires_at_ms <= 0 {
        msg.expires_at_ms = msg.created_at_ms.saturating_add(DEFAULT_TTL_MS);
    }
    if msg.next_attempt_at_ms <= 0 {
        msg.next_attempt_at_ms = msg.created_at_ms;
    }

    let root = inbox_root(state);
    ensure_private_dir(&root)?;
    let dir = slot_dir(state, &msg.target_slot_id)?;
    ensure_private_dir(&dir)?;

    with_exclusive_lock(&lock_path(&dir), || {
        if dedup_by_id {
            let target_path = msg_path(&dir, &msg.id);
            match fs::symlink_metadata(&target_path) {
                Ok(_) => {
                    let bytes = read_no_follow(&target_path, MAX_MESSAGE_BYTES)?;
                    let existing = serde_json::from_slice::<SlotMessage>(&bytes)?;
                    return Ok((existing, false));
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
        }

        let existing = read_dir_messages(&dir)?;

        // Idempotent dedup: if a non-expired, non-failed message with the same dedup_key
        // already exists for this slot, return it instead of creating a duplicate.
        if let Some(ref key) = msg.dedup_key {
            if let Some(dup) = existing.iter().find(|m| {
                m.dedup_key.as_deref() == Some(key.as_str())
                    && !matches!(
                        m.status,
                        SlotMessageStatus::Expired | SlotMessageStatus::Failed
                    )
                    && m.expires_at_ms > now
            }) {
                return Ok((dup.clone(), false));
            }
        }

        // Count active pending messages (expiring stale ones opportunistically).
        let mut pending_count = 0usize;
        for mut item in existing {
            if item.status.is_pending() {
                if item.expires_at_ms <= now {
                    item.status = SlotMessageStatus::Expired;
                    item.delivering_since_ms = None;
                    item.last_error = Some("expired".to_string());
                    let bytes = serde_json::to_vec_pretty(&item)?;
                    let _ = write_atomic_private(&msg_path(&dir, &item.id), &bytes);
                } else {
                    pending_count += 1;
                }
            }
        }

        if pending_count >= MAX_QUEUED_PER_SLOT {
            bail!(
                "slot inbox full for `{}` ({pending_count}/{MAX_QUEUED_PER_SLOT} pending)",
                msg.target_slot_id
            );
        }

        let mut bytes = serde_json::to_vec_pretty(&msg)?;
        bytes.push(b'\n');
        write_atomic_private(&msg_path(&dir, &msg.id), &bytes)?;
        Ok((msg, true))
    })
}

/// List messages for `slot_id`, ordered `Urgent` before `Normal` and FIFO by
/// `created_at_ms` within each priority.
pub fn list_slot_messages(
    state: &Path,
    slot_id: &str,
    include_terminal: bool,
) -> Result<Vec<SlotMessage>> {
    let dir = slot_dir(state, slot_id)?;
    let mut msgs = read_dir_messages(&dir)?;
    if !include_terminal {
        msgs.retain(|m| m.status.is_pending());
    }
    sort_messages(&mut msgs);
    Ok(msgs)
}

/// Return sorted `slot_id`s that currently have at least one pending (`Queued` or
/// `Delivering`) message.
pub fn list_slots_with_pending(state: &Path) -> Result<Vec<String>> {
    let root = inbox_root(state);
    if !root.exists() {
        return Ok(Vec::new());
    }
    let meta = fs::symlink_metadata(&root)?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Ok(Vec::new());
    }
    let mut slots = Vec::new();
    for entry in fs::read_dir(&root)? {
        let Ok(entry) = entry else { continue };
        let path = entry.path();
        let Some(slot_id) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if slot_id.starts_with('.') {
            continue;
        }
        let Ok(emeta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if emeta.file_type().is_symlink() || !emeta.is_dir() {
            continue;
        }
        if let Ok(msgs) = read_dir_messages(&path) {
            if msgs.iter().any(|m| m.status.is_pending()) {
                slots.push(slot_id.to_string());
            }
        }
    }
    slots.sort();
    Ok(slots)
}

/// Look up a single message by `msg_id` across all slot inbox directories.
pub fn get_message(state: &Path, msg_id: &str) -> Result<Option<SlotMessage>> {
    validate_path_token(msg_id, "msg_id")?;
    let root = inbox_root(state);
    if !root.exists() {
        return Ok(None);
    }
    let meta = fs::symlink_metadata(&root)?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Ok(None);
    }
    let filename = format!("{msg_id}.json");
    for entry in fs::read_dir(&root)? {
        let Ok(entry) = entry else { continue };
        let dir = entry.path();
        let Ok(emeta) = fs::symlink_metadata(&dir) else {
            continue;
        };
        if emeta.file_type().is_symlink() || !emeta.is_dir() {
            continue;
        }
        let candidate = dir.join(&filename);
        if candidate.exists() {
            let bytes = read_no_follow(&candidate, MAX_MESSAGE_BYTES)?;
            let msg = serde_json::from_slice::<SlotMessage>(&bytes)?;
            return Ok(Some(msg));
        }
    }
    Ok(None)
}

/// Atomically persist updates to an existing [`SlotMessage`] under its slot lock.
pub fn update_message(state: &Path, msg: &SlotMessage) -> Result<()> {
    validate_path_token(&msg.target_slot_id, "target_slot_id")?;
    validate_path_token(&msg.id, "msg_id")?;
    let dir = slot_dir(state, &msg.target_slot_id)?;
    ensure_private_dir(&dir)?;
    with_exclusive_lock(&lock_path(&dir), || {
        let mut bytes = serde_json::to_vec_pretty(msg)?;
        bytes.push(b'\n');
        write_atomic_private(&msg_path(&dir, &msg.id), &bytes)?;
        Ok(())
    })
}

/// Atomically claim a specific message for delivery under the slot's exclusive
/// inbox lock.
///
/// Re-reads the message file from disk, verifies [`SlotMessage::is_claimable`],
/// transitions `status` to [`SlotMessageStatus::Delivering`], records
/// `delivering_since_ms = Some(now_ms)`, increments `attempts`, and persists
/// atomically. Returns `Ok(None)` if the message does not exist, is already
/// terminal, or is currently leased by another process.
pub fn claim_message_for_delivery(
    state: &Path,
    slot_id: &str,
    msg_id: &str,
    now_ms: i64,
) -> Result<Option<SlotMessage>> {
    validate_path_token(slot_id, "slot_id")?;
    validate_path_token(msg_id, "msg_id")?;
    let dir = slot_dir(state, slot_id)?;
    if !dir.exists() {
        return Ok(None);
    }
    with_exclusive_lock(&lock_path(&dir), || {
        let path = msg_path(&dir, msg_id);
        if !path.exists() {
            return Ok(None);
        }
        let bytes = read_no_follow(&path, MAX_MESSAGE_BYTES)?;
        let mut msg = serde_json::from_slice::<SlotMessage>(&bytes)?;
        if !msg.is_claimable(now_ms) {
            return Ok(None);
        }
        msg.status = SlotMessageStatus::Delivering;
        msg.delivering_since_ms = Some(now_ms);
        msg.attempts = msg.attempts.saturating_add(1);
        let mut out = serde_json::to_vec_pretty(&msg)?;
        out.push(b'\n');
        write_atomic_private(&path, &out)?;
        Ok(Some(msg))
    })
}

/// Atomically claim the next deliverable message for `slot_id` under the slot's
/// exclusive inbox lock (ordered `Urgent` before `Normal`, FIFO within tier).
///
/// When `urgent_only` is `true`, only [`SlotMessagePriority::Urgent`] messages
/// are considered. Returns `Ok(None)` if no message is currently claimable.
pub fn claim_next_deliverable(
    state: &Path,
    slot_id: &str,
    now_ms: i64,
    urgent_only: bool,
) -> Result<Option<SlotMessage>> {
    validate_path_token(slot_id, "slot_id")?;
    let dir = slot_dir(state, slot_id)?;
    if !dir.exists() {
        return Ok(None);
    }
    with_exclusive_lock(&lock_path(&dir), || {
        let mut msgs = read_dir_messages(&dir)?;
        sort_messages(&mut msgs);
        let Some(mut msg) = msgs.into_iter().find(|m| {
            m.is_claimable(now_ms) && (!urgent_only || m.priority == SlotMessagePriority::Urgent)
        }) else {
            return Ok(None);
        };
        msg.status = SlotMessageStatus::Delivering;
        msg.delivering_since_ms = Some(now_ms);
        msg.attempts = msg.attempts.saturating_add(1);
        let mut out = serde_json::to_vec_pretty(&msg)?;
        out.push(b'\n');
        write_atomic_private(&msg_path(&dir, &msg.id), &out)?;
        Ok(Some(msg))
    })
}

/// Mark expired pending messages as [`SlotMessageStatus::Expired`] and delete
/// ancient terminal records past retention. Returns the number of newly expired
/// messages.
pub fn prune_expired(state: &Path, now_ms: i64) -> Result<usize> {
    let root = inbox_root(state);
    if !root.exists() {
        return Ok(0);
    }
    let meta = fs::symlink_metadata(&root)?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Ok(0);
    }

    let mut expired_count = 0usize;
    for entry in fs::read_dir(&root)? {
        let Ok(entry) = entry else { continue };
        let dir = entry.path();
        let Some(name) = dir.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let Ok(emeta) = fs::symlink_metadata(&dir) else {
            continue;
        };
        if emeta.file_type().is_symlink() || !emeta.is_dir() {
            continue;
        }

        let dir_expired = with_exclusive_lock(&lock_path(&dir), || {
            let mut count = 0usize;
            for mut msg in read_dir_messages(&dir)? {
                if msg.status.is_pending() && msg.expires_at_ms <= now_ms {
                    msg.status = SlotMessageStatus::Expired;
                    msg.delivering_since_ms = None;
                    msg.last_error = Some("expired".to_string());
                    let mut bytes = serde_json::to_vec_pretty(&msg)?;
                    bytes.push(b'\n');
                    write_atomic_private(&msg_path(&dir, &msg.id), &bytes)?;
                    count += 1;
                } else if msg.status.is_terminal() {
                    let cutoff = msg
                        .delivered_at_ms
                        .unwrap_or(msg.expires_at_ms)
                        .saturating_add(TERMINAL_RETENTION_MS);
                    if now_ms >= cutoff {
                        let _ = fs::remove_file(msg_path(&dir, &msg.id));
                    }
                }
            }
            Ok(count)
        })?;
        expired_count += dir_expired;
    }

    Ok(expired_count)
}

/// Short unique envelope header prefix for `msg` (e.g. `[cc-moss msg #8A2F`),
/// used by the courier to recognize an already-submitted message in scrollback.
pub fn envelope_tag(msg: &SlotMessage) -> String {
    let short_id = short_msg_id(&msg.id);
    match msg.kind {
        SlotMessageKind::Chat | SlotMessageKind::Callback => {
            format!("[cc-moss msg #{short_id}")
        }
        SlotMessageKind::Interrupt => format!("[cc-moss INTERRUPT #{short_id}"),
        SlotMessageKind::HookEvent => format!("[cc-moss hook #{short_id}"),
        SlotMessageKind::Cron => format!("[cc-moss cron #{short_id}"),
    }
}

/// Format the delivery envelope injected into a target session's terminal.
///
/// Formats:
/// - `Chat` / `Callback`: `[cc-moss msg #<short_id> · from <from_name> (<relation>) · HH:MM]\n<text>`
/// - `Interrupt`: `[cc-moss INTERRUPT #<short_id> · from <from_name> (<relation>) · HH:MM]\n<text>`
/// - `HookEvent`: `[cc-moss hook #<short_id> · <from_name> · HH:MM]\n<text>`
/// - `Cron`: `[cc-moss cron #<short_id> · <from_name> · HH:MM]\n<text>`
pub fn format_delivery_envelope(msg: &SlotMessage) -> String {
    let tag = envelope_tag(msg);
    let hhmm = format_hhmm(msg.created_at_ms);
    let relation = if msg.from_slot_id.as_deref() == Some(crate::team::MOSS_ROOT_ID)
        && msg.from_relation == SenderRelation::Superior
    {
        "chief · superior"
    } else {
        msg.from_relation.as_str()
    };
    let header = match msg.kind {
        SlotMessageKind::Chat | SlotMessageKind::Callback | SlotMessageKind::Interrupt => {
            format!("{tag} · from {} ({relation}) · {hhmm}]", msg.from_name)
        }
        SlotMessageKind::HookEvent | SlotMessageKind::Cron => {
            format!("{tag} · {} · {hhmm}]", msg.from_name)
        }
    };
    format!("{header}\n{}", msg.text)
}

fn short_msg_id(id: &str) -> String {
    let chars: Vec<char> = id.chars().collect();
    let start = chars.len().saturating_sub(4);
    chars[start..].iter().collect()
}

fn format_hhmm(ms: i64) -> String {
    let secs = (ms / 1000) as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: `localtime_r` writes into a valid stack `libc::tm` out-pointer.
    let ptr = unsafe { libc::localtime_r(&secs, &mut tm) };
    if !ptr.is_null() {
        return format!(
            "{:02}:{:02}",
            tm.tm_hour.clamp(0, 23),
            tm.tm_min.clamp(0, 59)
        );
    }
    let dt = time::OffsetDateTime::from_unix_timestamp(secs as i64)
        .unwrap_or(time::OffsetDateTime::UNIX_EPOCH);
    format!("{:02}:{:02}", dt.hour(), dt.minute())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_msg(
        slot_id: &str,
        kind: SlotMessageKind,
        priority: SlotMessagePriority,
        created_at_ms: i64,
        text: &str,
    ) -> SlotMessage {
        SlotMessage {
            schema: SCHEMA_VERSION,
            id: ulid::Ulid::generate().to_string(),
            target_slot_id: slot_id.to_string(),
            from_slot_id: Some("01LEADER".to_string()),
            from_name: "leader-a".to_string(),
            from_relation: SenderRelation::Superior,
            kind,
            priority,
            text: text.to_string(),
            created_at_ms,
            expires_at_ms: created_at_ms + DEFAULT_TTL_MS,
            attempts: 0,
            next_attempt_at_ms: created_at_ms,
            status: SlotMessageStatus::Queued,
            delivering_since_ms: None,
            delivered_at_ms: None,
            last_error: None,
            dedup_key: None,
        }
    }

    #[test]
    fn priority_ordering_puts_urgent_before_normal_and_fifo_within_priority() {
        let tmp = tempfile::tempdir().unwrap();
        let now = now_ms();

        let n1 = enqueue(
            tmp.path(),
            sample_msg(
                "slot-a",
                SlotMessageKind::Chat,
                SlotMessagePriority::Normal,
                now - 3000,
                "normal-1",
            ),
        )
        .unwrap();
        let n2 = enqueue(
            tmp.path(),
            sample_msg(
                "slot-a",
                SlotMessageKind::Chat,
                SlotMessagePriority::Normal,
                now - 2000,
                "normal-2",
            ),
        )
        .unwrap();
        let u2 = enqueue(
            tmp.path(),
            sample_msg(
                "slot-a",
                SlotMessageKind::Interrupt,
                SlotMessagePriority::Urgent,
                now - 500,
                "urgent-2",
            ),
        )
        .unwrap();
        let u1 = enqueue(
            tmp.path(),
            sample_msg(
                "slot-a",
                SlotMessageKind::Interrupt,
                SlotMessagePriority::Urgent,
                now - 1000,
                "urgent-1",
            ),
        )
        .unwrap();

        let list = list_slot_messages(tmp.path(), "slot-a", false).unwrap();
        let ids: Vec<&str> = list.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, vec![u1.id, u2.id, n1.id, n2.id]);
        assert_eq!(
            list_slots_with_pending(tmp.path()).unwrap(),
            vec!["slot-a".to_string()]
        );
    }

    #[test]
    fn enforces_50_message_cap_per_slot() {
        let tmp = tempfile::tempdir().unwrap();
        let now = now_ms();

        for i in 0..MAX_QUEUED_PER_SLOT {
            enqueue(
                tmp.path(),
                sample_msg(
                    "slot-cap",
                    SlotMessageKind::Chat,
                    SlotMessagePriority::Normal,
                    now + i as i64,
                    &format!("msg-{i}"),
                ),
            )
            .unwrap();
        }

        let overflow = enqueue(
            tmp.path(),
            sample_msg(
                "slot-cap",
                SlotMessageKind::Chat,
                SlotMessagePriority::Normal,
                now + 100,
                "msg-51",
            ),
        );
        assert!(overflow.is_err());
    }

    #[test]
    fn dedup_key_returns_existing_message_idempotently() {
        let tmp = tempfile::tempdir().unwrap();
        let now = now_ms();

        let first = enqueue(
            tmp.path(),
            sample_msg(
                "slot-dedup",
                SlotMessageKind::HookEvent,
                SlotMessagePriority::Urgent,
                now,
                "needs attention",
            )
            .with_dedup_key("ask:01ASK123"),
        )
        .unwrap();

        let second = enqueue(
            tmp.path(),
            sample_msg(
                "slot-dedup",
                SlotMessageKind::HookEvent,
                SlotMessagePriority::Urgent,
                now + 1000,
                "needs attention duplicate",
            )
            .with_dedup_key("ask:01ASK123"),
        )
        .unwrap();

        assert_eq!(first.id, second.id);
        assert_eq!(
            list_slot_messages(tmp.path(), "slot-dedup", true)
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn prune_expired_transitions_overdue_messages_and_get_message_finds_them() {
        let tmp = tempfile::tempdir().unwrap();
        let now = now_ms();

        let mut expiring = sample_msg(
            "slot-ttl",
            SlotMessageKind::Chat,
            SlotMessagePriority::Normal,
            now - 10_000,
            "old message",
        );
        expiring.expires_at_ms = now + 5_000;
        let saved = enqueue(tmp.path(), expiring).unwrap();

        assert_eq!(prune_expired(tmp.path(), now + 1_000).unwrap(), 0);
        assert_eq!(prune_expired(tmp.path(), now + 5_000).unwrap(), 1);

        let loaded = get_message(tmp.path(), &saved.id).unwrap().unwrap();
        assert_eq!(loaded.status, SlotMessageStatus::Expired);
        assert!(list_slot_messages(tmp.path(), "slot-ttl", false)
            .unwrap()
            .is_empty());
        assert!(list_slots_with_pending(tmp.path()).unwrap().is_empty());
    }

    #[test]
    fn format_delivery_envelope_matches_all_message_kinds() {
        let now = 1_700_000_000_000i64;
        let mut msg = sample_msg(
            "slot-env",
            SlotMessageKind::Chat,
            SlotMessagePriority::Normal,
            now,
            "Please run tests.",
        );
        msg.id = "01JEXAMPLE0000000000008A2F".to_string();

        let chat = format_delivery_envelope(&msg);
        assert!(chat.starts_with("[cc-moss msg #8A2F · from leader-a (superior) · "));
        assert!(chat.ends_with("]\nPlease run tests."));

        msg.kind = SlotMessageKind::Callback;
        let cb = format_delivery_envelope(&msg);
        assert!(cb.starts_with("[cc-moss msg #8A2F · from leader-a (superior) · "));

        msg.kind = SlotMessageKind::Interrupt;
        let intr = format_delivery_envelope(&msg);
        assert!(intr.starts_with("[cc-moss INTERRUPT #8A2F · from leader-a (superior) · "));
        assert!(intr.ends_with("]\nPlease run tests."));

        msg.kind = SlotMessageKind::HookEvent;
        msg.from_name = "compact-watchdog".to_string();
        let hook = format_delivery_envelope(&msg);
        assert!(hook.starts_with("[cc-moss hook #8A2F · compact-watchdog · "));
        assert!(hook.ends_with("]\nPlease run tests."));

        msg.kind = SlotMessageKind::Cron;
        msg.from_name = "nightly-ci".to_string();
        let cron = format_delivery_envelope(&msg);
        assert!(cron.starts_with("[cc-moss cron #8A2F · nightly-ci · "));
        assert!(cron.ends_with("]\nPlease run tests."));
    }

    #[test]
    fn format_delivery_envelope_labels_moss_root_superior_as_chief() {
        let now = 1_700_000_000_000i64;
        let mut msg = sample_msg(
            "slot-env",
            SlotMessageKind::Chat,
            SlotMessagePriority::Normal,
            now,
            "Please check the build.",
        );
        msg.id = "01JEXAMPLE0000000000009B3C".to_string();
        msg.from_slot_id = Some(crate::team::MOSS_ROOT_ID.to_string());
        msg.from_name = "Moss".to_string();
        msg.from_relation = SenderRelation::Superior;

        let chat = format_delivery_envelope(&msg);
        assert!(
            chat.starts_with("[cc-moss msg #9B3C · from Moss (chief · superior) · "),
            "{chat}"
        );
        assert!(chat.ends_with("]\nPlease check the build."));

        msg.kind = SlotMessageKind::Interrupt;
        let intr = format_delivery_envelope(&msg);
        assert!(
            intr.starts_with("[cc-moss INTERRUPT #9B3C · from Moss (chief · superior) · "),
            "{intr}"
        );

        // Non-superior relation from moss (if any) keeps its raw relation label.
        msg.kind = SlotMessageKind::Chat;
        msg.from_relation = SenderRelation::Owner;
        let owner = format_delivery_envelope(&msg);
        assert!(
            owner.starts_with("[cc-moss msg #9B3C · from Moss (owner) · "),
            "{owner}"
        );
    }

    #[test]
    fn is_claimable_respects_backoff_and_delivering_lease() {
        let t0 = 1_700_000_000_000i64;
        let mut msg = sample_msg(
            "slot-lease",
            SlotMessageKind::Chat,
            SlotMessagePriority::Normal,
            t0,
            "hello",
        );
        msg.next_attempt_at_ms = t0 + 2_000;
        assert!(!msg.is_claimable(t0 + 1_999));
        assert!(msg.is_claimable(t0 + 2_000));

        // Active Delivering lease blocks re-claim until DELIVERING_LEASE_MS elapses.
        msg.status = SlotMessageStatus::Delivering;
        msg.delivering_since_ms = Some(t0 + 2_000);
        assert!(!msg.is_claimable(t0 + 2_000));
        assert!(!msg.is_claimable(t0 + 2_000 + DELIVERING_LEASE_MS - 1));
        assert!(msg.is_claimable(t0 + 2_000 + DELIVERING_LEASE_MS));

        // Legacy Delivering without timestamp is reclaimable.
        msg.delivering_since_ms = None;
        assert!(msg.is_claimable(t0 + 2_000));

        // Terminal states are never claimable.
        for terminal in [
            SlotMessageStatus::Delivered,
            SlotMessageStatus::Expired,
            SlotMessageStatus::Failed,
        ] {
            msg.status = terminal;
            assert!(!msg.is_claimable(t0 + 100_000));
        }
    }

    #[test]
    fn claim_helpers_prevent_double_claim_and_recover_after_lease_expiry() {
        let tmp = tempfile::tempdir().unwrap();
        let now = now_ms();

        let normal = enqueue(
            tmp.path(),
            sample_msg(
                "slot-race",
                SlotMessageKind::Chat,
                SlotMessagePriority::Normal,
                now - 2_000,
                "normal-task",
            ),
        )
        .unwrap();
        let urgent = enqueue(
            tmp.path(),
            sample_msg(
                "slot-race",
                SlotMessageKind::Interrupt,
                SlotMessagePriority::Urgent,
                now - 1_000,
                "urgent-task",
            ),
        )
        .unwrap();

        // First claim succeeds and stamps Delivering + delivering_since_ms + attempts=1.
        let claimed = claim_message_for_delivery(tmp.path(), "slot-race", &urgent.id, now)
            .unwrap()
            .expect("initial claim must succeed");
        assert_eq!(claimed.status, SlotMessageStatus::Delivering);
        assert_eq!(claimed.delivering_since_ms, Some(now));
        assert_eq!(claimed.attempts, 1);

        // Second concurrent claim on the same message before lease expiry returns None.
        assert!(
            claim_message_for_delivery(tmp.path(), "slot-race", &urgent.id, now + 500)
                .unwrap()
                .is_none()
        );
        // `claim_next_deliverable` with `urgent_only = true` also skips the leased urgent msg.
        assert!(
            claim_next_deliverable(tmp.path(), "slot-race", now + 500, true)
                .unwrap()
                .is_none()
        );
        // With `urgent_only = false`, it skips the leased urgent msg and claims `normal`.
        let next = claim_next_deliverable(tmp.path(), "slot-race", now + 500, false)
            .unwrap()
            .expect("unleased normal message should be claimable");
        assert_eq!(next.id, normal.id);
        assert_eq!(next.attempts, 1);

        // After DELIVERING_LEASE_MS elapses (simulating a crashed deliverer), urgent is reclaimable.
        let reclaimed = claim_message_for_delivery(
            tmp.path(),
            "slot-race",
            &urgent.id,
            now + DELIVERING_LEASE_MS,
        )
        .unwrap()
        .expect("expired lease must be reclaimable");
        assert_eq!(reclaimed.id, urgent.id);
        assert_eq!(reclaimed.attempts, 2);
        assert_eq!(
            reclaimed.delivering_since_ms,
            Some(now + DELIVERING_LEASE_MS)
        );
    }

    #[test]
    fn enqueue_with_id_and_has_message_id_are_idempotent() {
        let tmp = tempfile::tempdir().unwrap();
        let now = now_ms();

        assert!(!has_message_id(tmp.path(), "slot-mesh", "mesh-msg-01").unwrap());

        let msg1 = sample_msg(
            "slot-mesh",
            SlotMessageKind::Chat,
            SlotMessagePriority::Normal,
            now,
            "first delivery",
        )
        .with_id("mesh-msg-01");

        let (saved1, inserted1) = enqueue_with_id(tmp.path(), msg1).unwrap();
        assert!(inserted1);
        assert_eq!(saved1.id, "mesh-msg-01");
        assert!(has_message_id(tmp.path(), "slot-mesh", "mesh-msg-01").unwrap());

        // Second enqueue with same id returns original without overwriting.
        let msg2 = sample_msg(
            "slot-mesh",
            SlotMessageKind::Chat,
            SlotMessagePriority::Urgent,
            now + 5_000,
            "duplicate retry payload",
        )
        .with_id("mesh-msg-01");
        let (saved2, inserted2) = enqueue_with_id(tmp.path(), msg2).unwrap();
        assert!(!inserted2);
        assert_eq!(saved2.text, "first delivery");
        assert_eq!(saved2.priority, SlotMessagePriority::Normal);

        // Empty id is rejected.
        let empty = sample_msg(
            "slot-mesh",
            SlotMessageKind::Chat,
            SlotMessagePriority::Normal,
            now,
            "bad",
        )
        .with_id("");
        assert!(enqueue_with_id(tmp.path(), empty).is_err());
    }
}
