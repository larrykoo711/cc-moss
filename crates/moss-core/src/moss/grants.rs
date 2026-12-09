//! Daemon-owned ephemeral per-session capability grants (`<state>/daemon/grants/<slot_id>.json`)
//! and structured `NEEDS_GRANT` enforcement (T4.3).
//!
//! Security & lifecycle invariants:
//! - Grant files live strictly under `<state>/daemon/grants/` (outside Moss's
//!   home directory and blocked for all managed sessions/workers in `guard.rs`
//!   and Seatbelt profiles) so no agent can self-grant capabilities.
//! - Every `slot_id` is strictly validated against `[A-Za-z0-9_-]{1,64}`,
//!   blocking path traversal (`..`, `/`, `\`, leading `.`).
//! - All directory and file operations use `symlink_metadata` + `O_NOFOLLOW` +
//!   `0o600` files / `0o700` dirs; symlinks at any path component fail closed.
//! - Mutations (`grant_capability`, `check_or_consume`, `revoke_grant`,
//!   `revoke_all_for_slot`, `prune_expired`) hold an exclusive advisory `flock`
//!   on `<state>/daemon/grants/.lock` and persist atomically via
//!   `O_CREAT | O_EXCL | O_NOFOLLOW` temp files + `sync_all` + `rename`.
//! - Every grant has a bounded TTL clamped to `1..=MAX_GRANT_TTL_SECS` (4h),
//!   supports single-use atomic consumption, and is completely destroyed on
//!   session archive/end via [`GrantStore::revoke_all_for_slot`].

use std::fs::{DirBuilder, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

use crate::slack::policy::sanitize_outbound;

/// Subdirectory under `<state>/daemon/` storing per-slot ephemeral grant files.
pub const GRANTS_DIR: &str = "grants";
/// Current JSON schema version for [`SessionGrantFile`].
pub const GRANTS_SCHEMA: u32 = 1;
/// Default ephemeral grant TTL (30 minutes).
pub const DEFAULT_GRANT_TTL_SECS: i64 = 1800;
/// Hard maximum ephemeral grant TTL (4 hours).
pub const MAX_GRANT_TTL_SECS: i64 = 14_400;
/// Machine-readable denial code returned when a required capability is missing.
pub const NEEDS_GRANT_CODE: &str = "NEEDS_GRANT";

const GRANTS_LOCK_FILENAME: &str = ".lock";
const MAX_SLOT_ID_LEN: usize = 64;
const MAX_REASON_CHARS: usize = 240;
const MAX_ACTOR_CHARS: usize = 80;
const MAX_FILE_BYTES: usize = 256 * 1024;

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Scoped capability granted to one managed session slot for a bounded TTL.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum GrantCapability {
    WritePath { path: String },
    RunCommand { command_prefix: String },
    NetworkHost { host: String },
    ExternalAction { action: String },
}

/// One time-bounded capability grant issued by the Owner to a session slot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScopedGrant {
    pub grant_id: String,
    pub capability: GrantCapability,
    pub granted_by: String,
    pub granted_at_ms: i64,
    pub expires_at_ms: i64,
    pub single_use: bool,
    pub consumed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl ScopedGrant {
    /// True while the grant has not been consumed and has not expired.
    pub fn is_active(&self, now_ms: i64) -> bool {
        !self.consumed && now_ms < self.expires_at_ms
    }
}

/// On-disk record at `<state>/daemon/grants/<slot_id>.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionGrantFile {
    pub schema: u32,
    pub slot_id: String,
    #[serde(default)]
    pub grants: Vec<ScopedGrant>,
}

/// Outcome of checking whether a session slot holds a required capability.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum GrantDecision {
    Granted {
        grant_id: String,
    },
    NeedsGrant {
        slot_id: String,
        capability: GrantCapability,
        code: &'static str,
    },
}

impl GrantDecision {
    pub fn is_granted(&self) -> bool {
        matches!(self, GrantDecision::Granted { .. })
    }

    pub fn needs_grant(&self) -> bool {
        matches!(self, GrantDecision::NeedsGrant { .. })
    }
}

/// `<state>/daemon/grants/`.
pub fn grants_dir(state_dir: &Path) -> PathBuf {
    crate::daemon::Paths::new(state_dir).dir.join(GRANTS_DIR)
}

/// `<state>/daemon/grants/<slot_id>.json` after strict `slot_id` validation.
pub fn grant_file_path(state_dir: &Path, slot_id: &str) -> Result<PathBuf> {
    let valid = validate_slot_id(slot_id)?;
    Ok(grants_dir(state_dir).join(format!("{valid}.json")))
}

/// Strictly validate a session `slot_id` against `[A-Za-z0-9_-]{1,64}` to block
/// path traversal, separators, dots, whitespace, and control characters.
pub fn validate_slot_id(raw: &str) -> Result<&str> {
    if raw.is_empty() || raw.len() > MAX_SLOT_ID_LEN {
        bail!("invalid slot_id `{raw}`: must be 1..={MAX_SLOT_ID_LEN} ASCII characters");
    }
    if !raw
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        bail!("invalid slot_id `{raw}`: must match [A-Za-z0-9_-]{{1,{MAX_SLOT_ID_LEN}}}");
    }
    Ok(raw)
}

/// Daemon-owned, `flock`-serialized store for ephemeral per-slot session grants.
pub struct GrantStore;

impl GrantStore {
    /// Grant `capability` to `slot_id`, clamping `ttl_secs` to `1..=MAX_GRANT_TTL_SECS`.
    #[allow(clippy::too_many_arguments)]
    pub fn grant_capability(
        state_dir: &Path,
        slot_id: &str,
        capability: GrantCapability,
        granted_by: &str,
        ttl_secs: i64,
        single_use: bool,
        reason: Option<&str>,
        now_ms: i64,
    ) -> Result<ScopedGrant> {
        let slot_id = validate_slot_id(slot_id)?;
        let capability = validate_and_normalize_capability(&capability)?;
        let actor = sanitize_bounded_line(granted_by, MAX_ACTOR_CHARS);
        if actor.is_empty() {
            bail!("granted_by cannot be empty");
        }
        let clamped_ttl = ttl_secs.clamp(1, MAX_GRANT_TTL_SECS);
        let expires_at_ms = now_ms.saturating_add(clamped_ttl.saturating_mul(1000));
        let clean_reason = reason
            .map(|r| sanitize_bounded_line(r, MAX_REASON_CHARS))
            .filter(|s| !s.is_empty());

        let grant = ScopedGrant {
            grant_id: ulid::Ulid::generate().to_string(),
            capability,
            granted_by: actor,
            granted_at_ms: now_ms,
            expires_at_ms,
            single_use,
            consumed: false,
            reason: clean_reason,
        };

        let dir = ensure_grants_dir_no_symlink(state_dir)?;
        let _lock = acquire_dir_lock(&dir)?;

        let mut file = match read_slot_file_in_dir(&dir, slot_id)? {
            Some(mut existing) => {
                existing.grants.retain(|g| g.is_active(now_ms));
                existing
            }
            None => SessionGrantFile {
                schema: GRANTS_SCHEMA,
                slot_id: slot_id.to_string(),
                grants: Vec::new(),
            },
        };
        file.grants.push(grant.clone());
        write_slot_file_in_dir(&dir, &file)?;
        Ok(grant)
    }

    /// Check whether `slot_id` holds an active grant matching `capability` at
    /// `now_ms`. If the matching grant is `single_use`, atomically consumes it
    /// under exclusive `flock`. Returns [`GrantDecision::NeedsGrant`] with code
    /// `"NEEDS_GRANT"` when no valid grant exists.
    pub fn check_or_consume(
        state_dir: &Path,
        slot_id: &str,
        capability: &GrantCapability,
        now_ms: i64,
    ) -> Result<GrantDecision> {
        let slot_id = validate_slot_id(slot_id)?;
        let normalized = validate_and_normalize_capability(capability)?;

        let Some(dir) = verify_existing_grants_dir(state_dir)? else {
            return Ok(GrantDecision::NeedsGrant {
                slot_id: slot_id.to_string(),
                capability: normalized,
                code: NEEDS_GRANT_CODE,
            });
        };
        let _lock = acquire_dir_lock(&dir)?;

        let Some(mut file) = read_slot_file_in_dir(&dir, slot_id)? else {
            return Ok(GrantDecision::NeedsGrant {
                slot_id: slot_id.to_string(),
                capability: normalized,
                code: NEEDS_GRANT_CODE,
            });
        };

        let matched_idx = file
            .grants
            .iter()
            .position(|g| g.is_active(now_ms) && capability_matches(&g.capability, &normalized));

        let Some(idx) = matched_idx else {
            return Ok(GrantDecision::NeedsGrant {
                slot_id: slot_id.to_string(),
                capability: normalized,
                code: NEEDS_GRANT_CODE,
            });
        };

        let grant_id = file.grants[idx].grant_id.clone();
        if file.grants[idx].single_use {
            file.grants[idx].consumed = true;
            write_slot_file_in_dir(&dir, &file)?;
        }
        Ok(GrantDecision::Granted { grant_id })
    }

    /// Return all active (unconsumed and unexpired) grants for `slot_id`.
    pub fn list_for_slot(state_dir: &Path, slot_id: &str, now_ms: i64) -> Result<Vec<ScopedGrant>> {
        let slot_id = validate_slot_id(slot_id)?;
        let Some(dir) = verify_existing_grants_dir(state_dir)? else {
            return Ok(Vec::new());
        };
        let Some(file) = read_slot_file_in_dir(&dir, slot_id)? else {
            return Ok(Vec::new());
        };
        let mut active: Vec<ScopedGrant> = file
            .grants
            .into_iter()
            .filter(|g| g.is_active(now_ms))
            .collect();
        active.sort_by(|a, b| {
            a.granted_at_ms
                .cmp(&b.granted_at_ms)
                .then_with(|| a.grant_id.cmp(&b.grant_id))
        });
        Ok(active)
    }

    /// Return all slots currently holding at least one active grant at `now_ms`.
    pub fn list_all_slots(state_dir: &Path, now_ms: i64) -> Result<Vec<SessionGrantFile>> {
        let Some(dir) = verify_existing_grants_dir(state_dir)? else {
            return Ok(Vec::new());
        };
        let _lock = acquire_dir_lock(&dir)?;
        let mut out = Vec::new();
        for entry in std::fs::read_dir(&dir)
            .with_context(|| format!("read grants directory {}", dir.display()))?
        {
            let entry = match entry {
                Ok(e) => e,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e.into()),
            };
            let fname = entry.file_name();
            let Some(name) = fname.to_str() else {
                continue;
            };
            if name.starts_with('.') || !name.ends_with(".json") {
                continue;
            }
            let path = entry.path();
            let meta = match std::fs::symlink_metadata(&path) {
                Ok(m) => m,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e).with_context(|| format!("inspect {}", path.display())),
            };
            if meta.file_type().is_symlink() {
                bail!("refusing symbolic link in grants store: {}", path.display());
            }
            if !meta.file_type().is_file() {
                continue;
            }
            let Some(slot_id) = name.strip_suffix(".json") else {
                continue;
            };
            if validate_slot_id(slot_id).is_err() {
                continue;
            }
            let Some(mut file) = read_slot_file_in_dir(&dir, slot_id)? else {
                continue;
            };
            file.grants.retain(|g| g.is_active(now_ms));
            if !file.grants.is_empty() {
                file.grants.sort_by(|a, b| {
                    a.granted_at_ms
                        .cmp(&b.granted_at_ms)
                        .then_with(|| a.grant_id.cmp(&b.grant_id))
                });
                out.push(file);
            }
        }
        out.sort_by(|a, b| a.slot_id.cmp(&b.slot_id));
        Ok(out)
    }

    /// Revoke a single `grant_id` from `slot_id`. Deletes the slot's grant file
    /// if no grants remain. Returns `Ok(true)` if a grant was removed.
    pub fn revoke_grant(state_dir: &Path, slot_id: &str, grant_id: &str) -> Result<bool> {
        let slot_id = validate_slot_id(slot_id)?;
        let grant_id = grant_id.trim();
        if grant_id.is_empty() {
            bail!("grant_id cannot be empty");
        }
        let Some(dir) = verify_existing_grants_dir(state_dir)? else {
            return Ok(false);
        };
        let _lock = acquire_dir_lock(&dir)?;
        let Some(mut file) = read_slot_file_in_dir(&dir, slot_id)? else {
            return Ok(false);
        };
        let before = file.grants.len();
        file.grants.retain(|g| g.grant_id != grant_id);
        if file.grants.len() == before {
            return Ok(false);
        }
        if file.grants.is_empty() {
            remove_regular_file_no_follow(&dir.join(format!("{slot_id}.json")))?;
        } else {
            write_slot_file_in_dir(&dir, &file)?;
        }
        Ok(true)
    }

    /// Completely destroy `<state>/daemon/grants/<slot_id>.json` (called on
    /// session archive or end). Refuses symlinks fail-closed.
    pub fn revoke_all_for_slot(state_dir: &Path, slot_id: &str) -> Result<bool> {
        let slot_id = validate_slot_id(slot_id)?;
        let Some(dir) = verify_existing_grants_dir(state_dir)? else {
            return Ok(false);
        };
        let _lock = acquire_dir_lock(&dir)?;
        remove_regular_file_no_follow(&dir.join(format!("{slot_id}.json")))
    }

    /// Remove expired or consumed grants across all slots and delete any empty
    /// grant files. Returns the total number of pruned grant entries.
    pub fn prune_expired(state_dir: &Path, now_ms: i64) -> Result<usize> {
        let Some(dir) = verify_existing_grants_dir(state_dir)? else {
            return Ok(0);
        };
        let _lock = acquire_dir_lock(&dir)?;

        let mut pruned = 0usize;
        for entry in std::fs::read_dir(&dir)
            .with_context(|| format!("read grants directory {}", dir.display()))?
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
                bail!("refusing symbolic link in grants store: {}", path.display());
            }
            if !meta.file_type().is_file() {
                continue;
            }
            let Some(slot_id) = name.strip_suffix(".json") else {
                continue;
            };
            if validate_slot_id(slot_id).is_err() {
                continue;
            }
            let Some(mut file) = read_slot_file_in_dir(&dir, slot_id)? else {
                continue;
            };
            let before = file.grants.len();
            file.grants.retain(|g| g.is_active(now_ms));
            let removed = before.saturating_sub(file.grants.len());
            if file.grants.is_empty() {
                remove_regular_file_no_follow(&path)?;
                pruned = pruned.saturating_add(removed);
            } else if removed > 0 {
                write_slot_file_in_dir(&dir, &file)?;
                pruned = pruned.saturating_add(removed);
            }
        }
        Ok(pruned)
    }
}

// ---------------------------------------------------------------- Capability validation & matching

fn validate_and_normalize_capability(cap: &GrantCapability) -> Result<GrantCapability> {
    match cap {
        GrantCapability::WritePath { path } => {
            let trimmed = path.trim();
            if trimmed.is_empty()
                || trimmed.len() > 1024
                || trimmed.contains('\0')
                || trimmed.chars().any(char::is_control)
            {
                bail!("invalid WritePath grant capability");
            }
            let p = Path::new(trimmed);
            if p.components().any(|c| matches!(c, Component::ParentDir)) {
                bail!("WritePath grant capability cannot contain `..` traversal");
            }
            let normalized = if trimmed == "/" {
                "/".to_string()
            } else {
                let stripped = trimmed.trim_end_matches('/');
                if stripped.is_empty() {
                    "/".to_string()
                } else {
                    stripped.to_string()
                }
            };
            Ok(GrantCapability::WritePath { path: normalized })
        }
        GrantCapability::RunCommand { command_prefix } => {
            let trimmed = command_prefix.trim();
            if trimmed.is_empty() || trimmed.len() > 512 || trimmed.chars().any(char::is_control) {
                bail!("invalid RunCommand grant capability");
            }
            Ok(GrantCapability::RunCommand {
                command_prefix: trimmed.to_string(),
            })
        }
        GrantCapability::NetworkHost { host } => {
            let trimmed = host.trim().to_ascii_lowercase();
            if trimmed.is_empty()
                || trimmed.len() > 253
                || trimmed.chars().any(|c| {
                    c.is_whitespace()
                        || c.is_control()
                        || matches!(c, '/' | '\\' | '@' | '?' | '#' | ':')
                })
            {
                bail!("invalid NetworkHost grant capability `{trimmed}`");
            }
            Ok(GrantCapability::NetworkHost { host: trimmed })
        }
        GrantCapability::ExternalAction { action } => {
            let trimmed = action.trim();
            if trimmed.is_empty() || trimmed.len() > 256 || trimmed.chars().any(char::is_control) {
                bail!("invalid ExternalAction grant capability");
            }
            Ok(GrantCapability::ExternalAction {
                action: trimmed.to_string(),
            })
        }
    }
}

fn has_shell_chaining_meta(cmd: &str) -> bool {
    cmd.contains("$(")
        || cmd
            .chars()
            .any(|c| matches!(c, ';' | '&' | '|' | '`' | '<' | '>' | '\n' | '\r'))
}

fn capability_matches(granted: &GrantCapability, requested: &GrantCapability) -> bool {
    match (granted, requested) {
        (GrantCapability::WritePath { path: g }, GrantCapability::WritePath { path: r }) => {
            let gp = Path::new(g);
            let rp = Path::new(r);
            if gp.components().any(|c| matches!(c, Component::ParentDir))
                || rp.components().any(|c| matches!(c, Component::ParentDir))
            {
                return false;
            }
            rp.starts_with(gp)
        }
        (
            GrantCapability::RunCommand { command_prefix: g },
            GrantCapability::RunCommand { command_prefix: r },
        ) => {
            if r == g {
                return true;
            }
            if let Some(rest) = r.strip_prefix(g.as_str()) {
                rest.starts_with([' ', '\t']) && !has_shell_chaining_meta(r)
            } else {
                false
            }
        }
        (GrantCapability::NetworkHost { host: g }, GrantCapability::NetworkHost { host: r }) => {
            g.eq_ignore_ascii_case(r)
        }
        (
            GrantCapability::ExternalAction { action: g },
            GrantCapability::ExternalAction { action: r },
        ) => g == r,
        _ => false,
    }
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

// ---------------------------------------------------------------- Low-level O_NOFOLLOW & flock I/O

struct GrantsLockGuard {
    file: File,
}

impl Drop for GrantsLockGuard {
    fn drop(&mut self) {
        // Safety: `self.file` holds an open file descriptor owned by this guard.
        unsafe {
            libc::flock(self.file.as_raw_fd(), libc::LOCK_UN);
        }
    }
}

fn acquire_dir_lock(dir: &Path) -> Result<GrantsLockGuard> {
    let _ = refuse_symlink_at(dir, true)?;
    let lock_path = dir.join(GRANTS_LOCK_FILENAME);
    let _ = refuse_symlink_at(&lock_path, false)?;
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .custom_flags(libc::O_NOFOLLOW)
        .mode(0o600)
        .open(&lock_path)
        .with_context(|| format!("open grants lock {}", lock_path.display()))?;
    let meta = file
        .metadata()
        .with_context(|| format!("stat grants lock {}", lock_path.display()))?;
    if !meta.file_type().is_file() {
        bail!("refusing non-regular grants lock {}", lock_path.display());
    }
    loop {
        // Safety: `file` is a valid open file descriptor.
        let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) };
        if rc == 0 {
            return Ok(GrantsLockGuard { file });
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

fn ensure_grants_dir_no_symlink(state_dir: &Path) -> Result<PathBuf> {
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
    let dir = daemon_dir.join(GRANTS_DIR);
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

fn verify_existing_grants_dir(state_dir: &Path) -> Result<Option<PathBuf>> {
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
    let dir = daemon_dir.join(GRANTS_DIR);
    if !refuse_symlink_at(&dir, true)? {
        return Ok(None);
    }
    Ok(Some(dir))
}

fn read_slot_file_in_dir(dir: &Path, slot_id: &str) -> Result<Option<SessionGrantFile>> {
    let path = dir.join(format!("{slot_id}.json"));
    if !refuse_symlink_at(&path, false)? {
        return Ok(None);
    }
    let file = match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&path)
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
    file.take((MAX_FILE_BYTES + 1) as u64)
        .read_to_string(&mut buf)
        .with_context(|| format!("read {}", path.display()))?;
    if buf.len() > MAX_FILE_BYTES {
        bail!(
            "{} exceeds maximum allowed size ({MAX_FILE_BYTES} bytes)",
            path.display()
        );
    }
    let parsed: SessionGrantFile =
        serde_json::from_str(&buf).with_context(|| format!("parse {}", path.display()))?;
    if parsed.schema != GRANTS_SCHEMA {
        bail!(
            "unsupported grants schema {} in {} (expected {GRANTS_SCHEMA})",
            parsed.schema,
            path.display()
        );
    }
    if parsed.slot_id != slot_id {
        bail!(
            "slot_id mismatch: file `{slot_id}.json` contains slot_id `{}`",
            parsed.slot_id
        );
    }
    Ok(Some(parsed))
}

fn write_slot_file_in_dir(dir: &Path, file: &SessionGrantFile) -> Result<()> {
    let _ = refuse_symlink_at(dir, true)?;
    let filename = format!("{}.json", file.slot_id);
    let target = dir.join(&filename);
    let _ = refuse_symlink_at(&target, false)?;

    let mut text = serde_json::to_string_pretty(file).context("serialize session grants JSON")?;
    text.push('\n');

    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = dir.join(format!(".{filename}.{}.{seq}.tmp", std::process::id()));
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .custom_flags(libc::O_NOFOLLOW)
        .mode(0o600)
        .open(&tmp)
        .with_context(|| format!("create temp file {}", tmp.display()))?;

    let write_res = f.write_all(text.as_bytes()).and_then(|()| f.sync_all());
    drop(f);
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

fn remove_regular_file_no_follow(path: &Path) -> Result<bool> {
    if !refuse_symlink_at(path, false)? {
        return Ok(false);
    }
    match std::fs::remove_file(path) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e).with_context(|| format!("remove {}", path.display())),
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::{symlink, PermissionsExt};

    use super::*;

    const T0: i64 = 1_760_000_000_000;

    #[test]
    fn grant_roundtrip_single_use_expiry_and_revoke_destroy() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path();
        let slot = "SLOT_API_01";

        let write_cap = GrantCapability::WritePath {
            path: "/work/demo/src".into(),
        };

        // 1. Missing grant returns NeedsGrant with code "NEEDS_GRANT".
        let missing = GrantStore::check_or_consume(state, slot, &write_cap, T0).unwrap();
        assert_eq!(
            missing,
            GrantDecision::NeedsGrant {
                slot_id: slot.into(),
                capability: write_cap.clone(),
                code: "NEEDS_GRANT",
            }
        );

        // 2. Single-use grant succeeds once, then replay returns NeedsGrant("NEEDS_GRANT").
        let single = GrantStore::grant_capability(
            state,
            slot,
            write_cap.clone(),
            "U0123456789",
            DEFAULT_GRANT_TTL_SECS,
            true,
            Some(concat!(
                "allow single patch with xox",
                "b-1234567890-abcdef123456"
            )),
            T0,
        )
        .unwrap();
        assert!(!single
            .reason
            .as_deref()
            .unwrap_or_default()
            .contains("xoxb-"));

        let path = grant_file_path(state, slot).unwrap();
        let mode = std::fs::symlink_metadata(&path)
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600, "grant file must be 0600, got {mode:o}");

        // Subpath inside granted directory matches; sibling prefix does not.
        let sibling_cap = GrantCapability::WritePath {
            path: "/work/demo/src2/file.rs".into(),
        };
        assert!(
            GrantStore::check_or_consume(state, slot, &sibling_cap, T0 + 100)
                .unwrap()
                .needs_grant()
        );

        let child_cap = GrantCapability::WritePath {
            path: "/work/demo/src/lib.rs".into(),
        };
        let decision1 = GrantStore::check_or_consume(state, slot, &child_cap, T0 + 100).unwrap();
        assert_eq!(
            decision1,
            GrantDecision::Granted {
                grant_id: single.grant_id.clone()
            }
        );

        // Replay of single-use grant returns NeedsGrant("NEEDS_GRANT").
        let replay = GrantStore::check_or_consume(state, slot, &child_cap, T0 + 200).unwrap();
        assert_eq!(
            replay,
            GrantDecision::NeedsGrant {
                slot_id: slot.into(),
                capability: child_cap,
                code: "NEEDS_GRANT",
            }
        );

        // 3. Multi-use command grant honors TTL clamping, prefix word boundaries, and blocks shell chaining.
        let cmd_grant = GrantStore::grant_capability(
            state,
            slot,
            GrantCapability::RunCommand {
                command_prefix: "cargo test".into(),
            },
            "U0123456789",
            MAX_GRANT_TTL_SECS * 10, // clamped to 4h
            false,
            None,
            T0,
        )
        .unwrap();
        assert_eq!(cmd_grant.expires_at_ms, T0 + MAX_GRANT_TTL_SECS * 1000);

        assert!(GrantStore::check_or_consume(
            state,
            slot,
            &GrantCapability::RunCommand {
                command_prefix: "cargo test -p moss-core".into()
            },
            T0 + 1_000,
        )
        .unwrap()
        .is_granted());
        // Chained shell command or non-boundary prefix MUST fail closed.
        assert!(GrantStore::check_or_consume(
            state,
            slot,
            &GrantCapability::RunCommand {
                command_prefix: "cargo test && rm -rf /".into()
            },
            T0 + 1_000,
        )
        .unwrap()
        .needs_grant());
        assert!(GrantStore::check_or_consume(
            state,
            slot,
            &GrantCapability::RunCommand {
                command_prefix: "cargo testing".into()
            },
            T0 + 1_000,
        )
        .unwrap()
        .needs_grant());

        // Past TTL returns NeedsGrant.
        assert!(GrantStore::check_or_consume(
            state,
            slot,
            &GrantCapability::RunCommand {
                command_prefix: "cargo test".into()
            },
            cmd_grant.expires_at_ms,
        )
        .unwrap()
        .needs_grant());

        // 4. list_for_slot & list_all_slots return only active grants.
        assert_eq!(
            GrantStore::list_for_slot(state, slot, T0 + 5_000)
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            GrantStore::list_all_slots(state, T0 + 5_000).unwrap().len(),
            1
        );
        assert!(GrantStore::list_all_slots(state, cmd_grant.expires_at_ms)
            .unwrap()
            .is_empty());

        // 5. revoke_grant removes a single grant; revoke_all_for_slot destroys grants/<slot_id>.json.
        let extra = GrantStore::grant_capability(
            state,
            slot,
            GrantCapability::ExternalAction {
                action: "post_digest".into(),
            },
            "U0123456789",
            300,
            false,
            None,
            T0,
        )
        .unwrap();
        assert!(GrantStore::revoke_grant(state, slot, &extra.grant_id).unwrap());
        assert!(!GrantStore::revoke_grant(state, slot, &extra.grant_id).unwrap());
        assert!(path.exists());
        assert!(GrantStore::revoke_all_for_slot(state, slot).unwrap());
        assert!(!path.exists(), "grant file must be deleted on revoke_all");
        assert!(!GrantStore::revoke_all_for_slot(state, slot).unwrap());

        // 6. prune_expired deletes expired grants and removes empty grant files.
        let slot2 = "SLOT_PRUNE_02";
        let g2 = GrantStore::grant_capability(
            state,
            slot2,
            GrantCapability::NetworkHost {
                host: "API.EXAMPLE.COM".into(),
            },
            "U0123456789",
            60,
            false,
            None,
            T0,
        )
        .unwrap();
        assert!(GrantStore::check_or_consume(
            state,
            slot2,
            &GrantCapability::NetworkHost {
                host: "api.example.com".into()
            },
            T0 + 10_000,
        )
        .unwrap()
        .is_granted());
        let pruned = GrantStore::prune_expired(state, g2.expires_at_ms + 1).unwrap();
        assert_eq!(pruned, 1);
        assert!(!grant_file_path(state, slot2).unwrap().exists());
    }

    #[test]
    fn grants_reject_path_traversal_and_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path();

        // 1. Path traversal & malformed slot_ids are strictly rejected.
        for bad in [
            "",
            ".",
            "..",
            "../evil",
            "slot/sub",
            "slot\\sub",
            "slot.json",
            "slot with space",
            &"a".repeat(65),
        ] {
            assert!(validate_slot_id(bad).is_err(), "expected err for `{bad}`");
            assert!(GrantStore::grant_capability(
                state,
                bad,
                GrantCapability::ExternalAction {
                    action: "notify".into()
                },
                "U0123456789",
                60,
                true,
                None,
                T0,
            )
            .is_err());
            assert!(GrantStore::revoke_all_for_slot(state, bad).is_err());
        }

        // WritePath containing `..` traversal is rejected.
        assert!(GrantStore::grant_capability(
            state,
            "SLOT_OK",
            GrantCapability::WritePath {
                path: "/work/demo/../etc/passwd".into()
            },
            "U0123456789",
            60,
            true,
            None,
            T0,
        )
        .is_err());

        // 2. Symlink at grants/<slot_id>.json is refused fail-closed.
        let gdir = grants_dir(state);
        std::fs::create_dir_all(&gdir).unwrap();
        let decoy = dir.path().join("decoy.json");
        std::fs::write(&decoy, "{}\n").unwrap();
        let link = gdir.join("SLOT_LINK.json");
        symlink(&decoy, &link).unwrap();

        assert!(GrantStore::check_or_consume(
            state,
            "SLOT_LINK",
            &GrantCapability::ExternalAction {
                action: "post".into()
            },
            T0,
        )
        .is_err());
        assert!(GrantStore::grant_capability(
            state,
            "SLOT_LINK",
            GrantCapability::ExternalAction {
                action: "post".into()
            },
            "U0123456789",
            60,
            true,
            None,
            T0,
        )
        .is_err());
        assert!(GrantStore::revoke_all_for_slot(state, "SLOT_LINK").is_err());
        assert!(GrantStore::prune_expired(state, T0).is_err());
        assert!(decoy.exists(), "decoy file must remain untouched");
    }
}
