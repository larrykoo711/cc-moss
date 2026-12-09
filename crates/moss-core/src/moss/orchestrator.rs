//! Multi-session heavy-task orchestration and monotone-privilege read-only
//! subtasks for Moss (`moss-kube`).
//!
//! Responsibilities:
//! - **Task tier classification**: [`TaskTier`] and [`classify_task_tier`] split
//!   quick L0/L1 work (`<= 60s`, non-mutating) from heavy L2/L3 work (`> 60s`,
//!   repo mutation/builds, or multi-file tasks) that should be offloaded to a
//!   managed `agy`/`claude` session.
//! - **Atomic delegation ledger**: [`DelegationRegistry`] persists active and
//!   recent delegated tasks at `<state>/daemon/delegations.json` (outside Moss's
//!   workspace so agents cannot forge or tamper with thread bindings), guarded
//!   by an exclusive `flock` on `<state>/daemon/delegations.lock`, `O_NOFOLLOW`
//!   symlink rejection at every path level, and `0o600` temp-file + `fsync` +
//!   atomic rename writes.
//! - **Monotone-privilege read-only subtasks**: [`SubtaskPolicy`],
//!   [`SubtaskCapability`], [`SubtaskBudget`], and [`SubtaskOutcome`] confine
//!   `CC_MOSS_ROLE=moss-subtask` runs to a strict subset of their parent's
//!   [`CallerScope`] with read-only capabilities and bounded step accounting.

use std::fmt;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

use crate::brain::CallerScope;
use crate::slack::redact_text;
use crate::slack::routing::{validate_channel_id, validate_thread_ts};

/// Role identifier (`CC_MOSS_ROLE`) assigned to monotone read-only subtasks.
pub const SUBTASK_ROLE: &str = "moss-subtask";
/// Environment variable conveying the bounded step limit to a subtask.
pub const SUBTASK_MAX_STEPS_ENV: &str = "CC_MOSS_SUBTASK_MAX_STEPS";
/// Environment variable recording the parent scope ceiling of a subtask.
pub const SUBTASK_PARENT_SCOPE_ENV: &str = "CC_MOSS_SUBTASK_PARENT_SCOPE";
/// Environment variable enforcing the caller's brain visibility ceiling.
pub const BRAIN_SCOPE_ENV: &str = "CC_MOSS_BRAIN_SCOPE";
/// Default step budget for a read-only subtask.
pub const DEFAULT_SUBTASK_MAX_STEPS: usize = 8;
/// Hard ceiling on steps a read-only subtask may ever execute.
pub const HARD_SUBTASK_MAX_STEPS: usize = 20;
/// Daemon-owned ledger storing delegated session-to-Slack-thread bindings
/// under `<state>/daemon/delegations.json` (outside Moss's workspace).
pub const DELEGATIONS_FILE: &str = "delegations.json";
/// Advisory `flock` file serializing updates to [`DELEGATIONS_FILE`].
pub const DELEGATIONS_LOCK_FILE: &str = "delegations.lock";
/// Maximum number of retained delegations before oldest terminal entries are pruned.
pub const MAX_ACTIVE_DELEGATIONS: usize = 128;
/// Current JSON schema version for [`DELEGATIONS_FILE`].
pub const DELEGATIONS_SCHEMA: u32 = 1;
/// Duration threshold (seconds) above which work is classified as heavy (L2/L3).
pub const HEAVY_TASK_THRESHOLD_SECS: u64 = 60;
/// Maximum character length of a persisted delegation summary.
pub const MAX_SUMMARY_CHARS: usize = 240;
/// Maximum character length of a persisted delegation completion excerpt.
pub const MAX_RESULT_EXCERPT_CHARS: usize = 800;

const MAX_ID_LEN: usize = 64;
const MAX_SLOT_NAME_CHARS: usize = 120;
const MAX_FILE_BYTES: usize = 1024 * 1024;

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

// ---------------------------------------------------------------- Task Tier Classification

/// Execution tier deciding whether OwnerMain answers inline or offloads work
/// to a managed `agy`/`claude` session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskTier {
    /// Quick, non-mutating work (`<= 60s`) answered directly by Moss.
    DirectL0L1,
    /// Long-running (`> 60s`), repo-mutating/build, or multi-file work offloaded
    /// to a managed session with thread callback tracking.
    OffloadL2L3,
}

impl TaskTier {
    pub fn as_str(self) -> &'static str {
        match self {
            TaskTier::DirectL0L1 => "direct_l0_l1",
            TaskTier::OffloadL2L3 => "offload_l2_l3",
        }
    }

    pub fn should_offload(self) -> bool {
        matches!(self, TaskTier::OffloadL2L3)
    }
}

impl fmt::Display for TaskTier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Classify a task as direct (`DirectL0L1`) or heavy offload (`OffloadL2L3`).
///
/// Any task estimated over 60 seconds, mutating a repository or running builds,
/// or requiring multi-file work routes to [`TaskTier::OffloadL2L3`].
pub fn classify_task_tier(
    estimated_secs: u64,
    mutates_repo_or_builds: bool,
    requires_multi_file_work: bool,
) -> TaskTier {
    if estimated_secs > HEAVY_TASK_THRESHOLD_SECS
        || mutates_repo_or_builds
        || requires_multi_file_work
    {
        TaskTier::OffloadL2L3
    } else {
        TaskTier::DirectL0L1
    }
}

// ---------------------------------------------------------------- Delegation Ledger

/// Lifecycle status of a delegated managed-session task.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DelegationStatus {
    Running,
    Completed,
    Failed,
    Cancelled,
}

impl DelegationStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            DelegationStatus::Running => "running",
            DelegationStatus::Completed => "completed",
            DelegationStatus::Failed => "failed",
            DelegationStatus::Cancelled => "cancelled",
        }
    }

    /// Whether this status is terminal (no longer waiting for completion).
    pub fn is_terminal(self) -> bool {
        !matches!(self, DelegationStatus::Running)
    }
}

impl fmt::Display for DelegationStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Persisted record binding a delegated managed session slot back to its
/// originating Slack channel and optional thread timestamp.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DelegatedTask {
    pub id: String,
    pub slot_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slot_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tmux_pane_id: Option<String>,
    pub origin_channel: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin_thread_ts: Option<String>,
    pub summary: String,
    pub dispatched_at_ms: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completed_at_ms: Option<i64>,
    pub status: DelegationStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result_excerpt: Option<String>,
}

impl DelegatedTask {
    /// Construct a new [`DelegationStatus::Running`] delegation record with a
    /// freshly generated ULID identifier.
    pub fn new(
        slot_id: impl Into<String>,
        slot_name: Option<String>,
        origin_channel: impl Into<String>,
        origin_thread_ts: Option<String>,
        summary: impl Into<String>,
        dispatched_at_ms: i64,
    ) -> Self {
        Self {
            id: new_delegation_id(),
            slot_id: slot_id.into(),
            slot_name,
            tmux_pane_id: None,
            origin_channel: origin_channel.into(),
            origin_thread_ts,
            summary: summary.into(),
            dispatched_at_ms,
            completed_at_ms: None,
            status: DelegationStatus::Running,
            result_excerpt: None,
        }
    }

    /// Attach an optional tmux pane identifier (`%<digits>`) so sessions whose
    /// runtime `session_id` rotates on startup (such as `agy`) still correlate
    /// deterministically back to this delegation.
    pub fn with_tmux_pane_id(mut self, tmux_pane_id: Option<String>) -> Self {
        self.tmux_pane_id = tmux_pane_id;
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct DelegationLedgerFile {
    #[serde(default = "default_schema")]
    schema: u32,
    #[serde(default)]
    tasks: Vec<DelegatedTask>,
}

fn default_schema() -> u32 {
    DELEGATIONS_SCHEMA
}

impl Default for DelegationLedgerFile {
    fn default() -> Self {
        Self {
            schema: DELEGATIONS_SCHEMA,
            tasks: Vec::new(),
        }
    }
}

/// Generate a unique sortable ULID for a [`DelegatedTask`].
pub fn new_delegation_id() -> String {
    ulid::Ulid::generate().to_string()
}

/// Validate a safe identifier token (`slot_id` or delegation `id`).
pub fn validate_slot_id(raw: &str) -> Result<()> {
    validate_safe_id("slot_id", raw)
}

/// Validate a tmux pane identifier (`%<digits>`, e.g. `%42`).
pub fn validate_tmux_pane_id(raw: &str) -> Result<()> {
    let Some(digits) = raw.strip_prefix('%') else {
        bail!("invalid tmux_pane_id `{raw}`: expected `%<digits>`");
    };
    if digits.is_empty() || digits.len() > 32 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        bail!("invalid tmux_pane_id `{raw}`: expected `%<digits>`");
    }
    Ok(())
}

fn validate_safe_id(kind: &str, raw: &str) -> Result<()> {
    if raw.is_empty() || raw.len() > MAX_ID_LEN {
        bail!("invalid {kind}: must be 1..={MAX_ID_LEN} ASCII characters");
    }
    if raw.contains("..")
        || raw.contains('/')
        || raw.contains('\\')
        || raw.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        bail!("invalid {kind} `{raw}`: contains forbidden path or control characters");
    }
    let mut chars = raw.chars();
    let Some(first) = chars.next() else {
        bail!("invalid {kind}: empty");
    };
    if !first.is_ascii_alphanumeric() {
        bail!("invalid {kind} `{raw}`: must start with an ASCII letter or digit");
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        bail!("invalid {kind} `{raw}`: only ASCII letters, digits, `-`, and `_` allowed");
    }
    Ok(())
}

/// Validate a Slack channel/DM/group ID (`C`/`G`/`D` prefix + uppercase ASCII alphanumeric).
pub fn validate_origin_channel(raw: &str) -> Result<()> {
    validate_channel_id(raw)?;
    let bytes = raw.as_bytes();
    if !bytes[1..]
        .iter()
        .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
    {
        bail!(
            "invalid origin_channel `{raw}`: expected C/G/D followed by uppercase ASCII alphanumeric characters"
        );
    }
    Ok(())
}

/// Validate a Slack message/thread timestamp in canonical `digits.digits` form.
pub fn validate_origin_thread_ts(raw: &str) -> Result<()> {
    validate_thread_ts(raw)?;
    let Some((secs, sub)) = raw.split_once('.') else {
        bail!("invalid origin_thread_ts `{raw}`: expected `digits.digits`");
    };
    if secs.is_empty()
        || sub.is_empty()
        || !secs.bytes().all(|b| b.is_ascii_digit())
        || !sub.bytes().all(|b| b.is_ascii_digit())
    {
        bail!("invalid origin_thread_ts `{raw}`: expected `digits.digits`");
    }
    Ok(())
}

fn sanitize_single_line(raw: &str, max_chars: usize) -> String {
    let redacted = redact_text(raw);
    let mut cleaned = String::with_capacity(redacted.len().min(max_chars));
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
    cleaned.trim().chars().take(max_chars).collect()
}

/// Redact credential material, strip control characters, and cap a delegation
/// summary at [`MAX_SUMMARY_CHARS`] (240 characters).
pub fn sanitize_summary(raw: &str) -> String {
    sanitize_single_line(raw, MAX_SUMMARY_CHARS)
}

/// Redact credential material, strip control characters, and cap a delegation
/// result excerpt at [`MAX_RESULT_EXCERPT_CHARS`].
pub fn sanitize_result_excerpt(raw: &str) -> String {
    sanitize_single_line(raw, MAX_RESULT_EXCERPT_CHARS)
}

fn sanitize_slot_name(raw: &str) -> Option<String> {
    let cleaned = sanitize_single_line(raw, MAX_SLOT_NAME_CHARS);
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned)
    }
}

fn sanitize_and_validate_task(
    task: &DelegatedTask,
    generate_missing_id: bool,
) -> Result<DelegatedTask> {
    let id = {
        let trimmed = task.id.trim();
        if trimmed.is_empty() && generate_missing_id {
            new_delegation_id()
        } else {
            validate_safe_id("delegation id", trimmed)?;
            trimmed.to_string()
        }
    };

    validate_slot_id(&task.slot_id)?;
    let tmux_pane_id = match task.tmux_pane_id.as_deref() {
        Some(raw) if !raw.is_empty() => {
            validate_tmux_pane_id(raw)?;
            Some(raw.to_string())
        }
        _ => None,
    };
    validate_origin_channel(&task.origin_channel)?;
    let origin_thread_ts = match task.origin_thread_ts.as_deref() {
        Some(raw) => {
            validate_origin_thread_ts(raw)?;
            Some(raw.to_string())
        }
        None => None,
    };
    let slot_id = task.slot_id.as_str();
    let origin_channel = task.origin_channel.as_str();

    let slot_name = task.slot_name.as_deref().and_then(sanitize_slot_name);
    let summary = sanitize_summary(&task.summary);
    let result_excerpt = task
        .result_excerpt
        .as_deref()
        .map(sanitize_result_excerpt)
        .filter(|s| !s.is_empty());
    let completed_at_ms = if task.status.is_terminal() {
        task.completed_at_ms
    } else {
        None
    };

    Ok(DelegatedTask {
        id,
        slot_id: slot_id.to_string(),
        slot_name,
        tmux_pane_id,
        origin_channel: origin_channel.to_string(),
        origin_thread_ts,
        summary,
        dispatched_at_ms: task.dispatched_at_ms,
        completed_at_ms,
        status: task.status,
        result_excerpt,
    })
}

/// Atomic daemon-owned delegation ledger persisted under
/// `<state>/daemon/delegations.json` with `flock` serialization, `O_NOFOLLOW`
/// symlink refusal, and `0o600` permissions.
pub struct DelegationRegistry;

impl DelegationRegistry {
    /// `<state>/daemon/delegations.json`.
    pub fn path(state_dir: &Path) -> PathBuf {
        crate::daemon::Paths::new(state_dir)
            .dir
            .join(DELEGATIONS_FILE)
    }

    /// `<state>/daemon/delegations.lock`.
    pub fn lock_path(state_dir: &Path) -> PathBuf {
        crate::daemon::Paths::new(state_dir)
            .dir
            .join(DELEGATIONS_LOCK_FILE)
    }

    /// Validate, sanitize, and atomically record a delegated task.
    ///
    /// Rejects invalid `slot_id`/`origin_channel`/`origin_thread_ts`, refuses
    /// symlinks along `<state>/daemon/delegations.{lock,json}`, and prunes the
    /// oldest terminal entries whenever the ledger exceeds
    /// [`MAX_ACTIVE_DELEGATIONS`].
    pub fn register(state_dir: &Path, task: DelegatedTask) -> Result<DelegatedTask> {
        let clean = sanitize_and_validate_task(&task, true)?;
        let (dir, _guard) = acquire_delegations_lock(state_dir)?;

        let mut ledger = read_ledger_no_follow(state_dir)?.unwrap_or_default();
        if ledger.tasks.iter().any(|existing| existing.id == clean.id) {
            bail!("duplicate delegation id `{}`", clean.id);
        }

        ledger.tasks.push(clean.clone());
        prune_ledger(&mut ledger.tasks)?;
        write_ledger_atomic_no_follow(&dir, &ledger)?;
        Ok(clean)
    }

    /// Return all currently [`DelegationStatus::Running`] delegations bound to
    /// `slot_id`.
    pub fn active_for_slot(state_dir: &Path, slot_id: &str) -> Result<Vec<DelegatedTask>> {
        let trimmed = slot_id.trim();
        validate_slot_id(trimmed)?;
        let all = Self::list_all(state_dir)?;
        Ok(all
            .into_iter()
            .filter(|t| t.slot_id == trimmed && t.status == DelegationStatus::Running)
            .collect())
    }

    /// Return all delegations persisted in `<state>/daemon/delegations.json`.
    /// Returns an empty list when the file has not been created yet (while still
    /// refusing symlinks).
    pub fn list_all(state_dir: &Path) -> Result<Vec<DelegatedTask>> {
        Ok(read_ledger_no_follow(state_dir)?
            .map(|l| l.tasks)
            .unwrap_or_default())
    }

    /// Atomically transition every [`DelegationStatus::Running`] delegation for
    /// `slot_id` to terminal `status` (`Completed`, `Failed`, or `Cancelled`),
    /// returning the transitioned records so callers can deliver exact-thread
    /// Slack callbacks.
    pub fn complete_for_slot(
        state_dir: &Path,
        slot_id: &str,
        status: DelegationStatus,
        result_excerpt: Option<String>,
        now_ms: i64,
    ) -> Result<Vec<DelegatedTask>> {
        Self::complete_matching(
            state_dir,
            slot_id,
            &[],
            None,
            status,
            result_excerpt,
            now_ms,
        )
    }

    /// Atomically transition every [`DelegationStatus::Running`] delegation
    /// matching `slot_id`, ANY entry in `session_ids`, OR `tmux_pane_id` to
    /// terminal `status` (`Completed`, `Failed`, or `Cancelled`).
    pub fn complete_matching(
        state_dir: &Path,
        slot_id: &str,
        session_ids: &[String],
        tmux_pane_id: Option<&str>,
        status: DelegationStatus,
        result_excerpt: Option<String>,
        now_ms: i64,
    ) -> Result<Vec<DelegatedTask>> {
        let trimmed = slot_id.trim();
        validate_slot_id(trimmed)?;
        let clean_pane = match tmux_pane_id.map(str::trim).filter(|s| !s.is_empty()) {
            Some(p) => {
                validate_tmux_pane_id(p)?;
                Some(p)
            }
            None => None,
        };
        if !status.is_terminal() {
            bail!(
                "complete_matching requires a terminal status (completed, failed, or cancelled), got `{status}`"
            );
        }

        if !state_dir.is_absolute() {
            bail!("{}", crate::store_dir::NOT_ABSOLUTE);
        }
        if !refuse_symlink_at(state_dir, true)? {
            return Ok(Vec::new());
        }
        let daemon_dir = crate::daemon::Paths::new(state_dir).dir;
        if !refuse_symlink_at(&daemon_dir, true)? {
            return Ok(Vec::new());
        }
        let _ = refuse_symlink_at(&daemon_dir.join(DELEGATIONS_LOCK_FILE), false)?;
        if !refuse_symlink_at(&daemon_dir.join(DELEGATIONS_FILE), false)? {
            return Ok(Vec::new());
        }

        let clean_excerpt = result_excerpt
            .as_deref()
            .map(sanitize_result_excerpt)
            .filter(|s| !s.is_empty());

        let (dir, _guard) = acquire_delegations_lock(state_dir)?;
        let Some(mut ledger) = read_ledger_no_follow(state_dir)? else {
            return Ok(Vec::new());
        };

        let mut transitioned = Vec::new();
        for task in &mut ledger.tasks {
            if task.status != DelegationStatus::Running {
                continue;
            }
            if status == DelegationStatus::Completed && task.dispatched_at_ms > now_ms {
                continue;
            }
            let matches_slot = task.slot_id == trimmed;
            let matches_sid = session_ids.iter().any(|sid| sid.trim() == task.slot_id);
            let matches_pane =
                clean_pane.is_some_and(|pane| task.tmux_pane_id.as_deref() == Some(pane));
            if matches_slot || matches_sid || matches_pane {
                task.status = status;
                task.completed_at_ms = Some(now_ms);
                task.result_excerpt = clean_excerpt.clone();
                transitioned.push(task.clone());
            }
        }

        if !transitioned.is_empty() {
            write_ledger_atomic_no_follow(&dir, &ledger)?;
        }
        Ok(transitioned)
    }
}

fn prune_ledger(tasks: &mut Vec<DelegatedTask>) -> Result<()> {
    while tasks.len() > MAX_ACTIVE_DELEGATIONS {
        let oldest_completed_idx = tasks
            .iter()
            .enumerate()
            .filter(|(_, t)| t.status.is_terminal())
            .min_by_key(|(idx, t)| {
                (
                    t.completed_at_ms.unwrap_or(t.dispatched_at_ms),
                    t.dispatched_at_ms,
                    *idx,
                )
            })
            .map(|(idx, _)| idx);

        if let Some(idx) = oldest_completed_idx {
            tasks.remove(idx);
        } else {
            bail!(
                "delegation registry full: maximum {MAX_ACTIVE_DELEGATIONS} active delegations reached"
            );
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- Symlink-Safe Atomic I/O & flock

struct DelegationsLockGuard {
    file: File,
}

impl Drop for DelegationsLockGuard {
    fn drop(&mut self) {
        // Safety: `self.file` holds an open descriptor exclusively owned by this guard.
        unsafe {
            libc::flock(self.file.as_raw_fd(), libc::LOCK_UN);
        }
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
    let dir = crate::daemon::Paths::new(state_dir).dir;
    if !refuse_symlink_at(&dir, true)? {
        crate::store_dir::ensure_private_dir(&dir)
            .with_context(|| format!("create {}", dir.display()))?;
        let _ = refuse_symlink_at(&dir, true)?;
    } else {
        crate::store_dir::make_private(&dir, 0o700);
    }
    Ok(dir)
}

fn acquire_delegations_lock(state_dir: &Path) -> Result<(PathBuf, DelegationsLockGuard)> {
    let dir = ensure_daemon_dir_no_symlink(state_dir)?;
    let lock_path = dir.join(DELEGATIONS_LOCK_FILE);
    let _ = refuse_symlink_at(&lock_path, false)?;

    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .custom_flags(libc::O_NOFOLLOW)
        .mode(0o600)
        .open(&lock_path)
        .with_context(|| format!("open delegations lock {}", lock_path.display()))?;
    let meta = file
        .metadata()
        .with_context(|| format!("stat delegations lock {}", lock_path.display()))?;
    if !meta.file_type().is_file() {
        bail!(
            "refusing non-regular delegations lock {}",
            lock_path.display()
        );
    }

    loop {
        // Safety: `file` is a valid open file descriptor.
        let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) };
        if rc == 0 {
            return Ok((dir, DelegationsLockGuard { file }));
        }
        let err = io::Error::last_os_error();
        if err.kind() == io::ErrorKind::Interrupted {
            continue;
        }
        return Err(err)
            .with_context(|| format!("acquire exclusive flock on {}", lock_path.display()));
    }
}

fn read_ledger_no_follow(state_dir: &Path) -> Result<Option<DelegationLedgerFile>> {
    if !state_dir.is_absolute() {
        bail!("{}", crate::store_dir::NOT_ABSOLUTE);
    }
    if !refuse_symlink_at(state_dir, true)? {
        return Ok(None);
    }
    let dir = crate::daemon::Paths::new(state_dir).dir;
    if !refuse_symlink_at(&dir, true)? {
        return Ok(None);
    }
    let target = dir.join(DELEGATIONS_FILE);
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

    let parsed: DelegationLedgerFile =
        serde_json::from_str(&buf).context("parse delegations.json")?;
    if parsed.schema != DELEGATIONS_SCHEMA {
        bail!(
            "unsupported delegations.json schema {} (expected {DELEGATIONS_SCHEMA})",
            parsed.schema
        );
    }

    let mut validated = Vec::with_capacity(parsed.tasks.len());
    for task in &parsed.tasks {
        validated.push(sanitize_and_validate_task(task, false)?);
    }

    Ok(Some(DelegationLedgerFile {
        schema: DELEGATIONS_SCHEMA,
        tasks: validated,
    }))
}

fn write_ledger_atomic_no_follow(dir: &Path, ledger: &DelegationLedgerFile) -> Result<()> {
    let target = dir.join(DELEGATIONS_FILE);
    let _ = refuse_symlink_at(&target, false)?;

    let mut text = serde_json::to_string_pretty(ledger).context("serialize delegations.json")?;
    text.push('\n');

    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = dir.join(format!(
        ".{DELEGATIONS_FILE}.{}.{seq}.tmp",
        std::process::id()
    ));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .custom_flags(libc::O_NOFOLLOW)
        .mode(0o600)
        .open(&tmp)
        .with_context(|| format!("create temp file {}", tmp.display()))?;

    let write_res = file
        .write_all(text.as_bytes())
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

// ---------------------------------------------------------------- Monotone-Privilege Read-Only Subtasks

/// Return `true` when `role` equals [`SUBTASK_ROLE`].
pub fn is_subtask_role_value(role: Option<&str>) -> bool {
    role.map(str::trim) == Some(SUBTASK_ROLE)
}

/// Return `true` when the current process environment carries
/// `CC_MOSS_ROLE=moss-subtask`.
pub fn is_subtask_env() -> bool {
    is_subtask_role_value(std::env::var(crate::moss::ROLE_ENV).ok().as_deref())
}

/// Parse an optional max-steps string and clamp into `1..=HARD_SUBTASK_MAX_STEPS`,
/// defaulting to [`DEFAULT_SUBTASK_MAX_STEPS`] when absent or invalid.
pub fn parse_subtask_max_steps(raw: Option<&str>) -> usize {
    raw.and_then(|s| s.trim().parse::<usize>().ok())
        .map_or(DEFAULT_SUBTASK_MAX_STEPS, |n| {
            n.clamp(1, HARD_SUBTASK_MAX_STEPS)
        })
}

/// Read [`SUBTASK_MAX_STEPS_ENV`] and clamp into `1..=HARD_SUBTASK_MAX_STEPS`.
pub fn effective_subtask_max_steps_from_env() -> usize {
    parse_subtask_max_steps(std::env::var(SUBTASK_MAX_STEPS_ENV).ok().as_deref())
}

/// Monotone partial order over [`CallerScope`]: returns `true` iff `candidate`
/// is strictly within (equal to or narrower than) `parent`.
///
/// - `OwnerPrivate` >= `Channel(cid)` >= `Shared`.
/// - Distinct channels `Channel(c1)` and `Channel(c2)` are incomparable.
pub fn scope_within_ceiling(parent: &CallerScope, candidate: &CallerScope) -> bool {
    match (parent, candidate) {
        (CallerScope::OwnerPrivate, _) => true,
        (CallerScope::Channel(parent_cid), CallerScope::Channel(cand_cid)) => {
            parent_cid == cand_cid
        }
        (CallerScope::Channel(_), CallerScope::Shared) => true,
        (CallerScope::Channel(_), CallerScope::OwnerPrivate) => false,
        (CallerScope::Shared, CallerScope::Shared) => true,
        (CallerScope::Shared, CallerScope::Channel(_) | CallerScope::OwnerPrivate) => false,
    }
}

fn validate_caller_scope(scope: &CallerScope) -> Result<()> {
    if let CallerScope::Channel(cid) = scope {
        crate::brain::validate_channel_id(cid)?;
    }
    Ok(())
}

/// Capabilities evaluated against [`SubtaskPolicy::permits`].
///
/// Subtasks are strictly read-only: only [`SubtaskCapability::ReadWorkspace`]
/// and [`SubtaskCapability::ReadBrain`] are permitted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubtaskCapability {
    ReadWorkspace,
    ReadBrain,
    WriteMemory,
    OutboundSlack,
    ManageCron,
    DelegateSubtask,
    ControlMoss,
    ApproveSkill,
    WriteFiles,
}

impl SubtaskCapability {
    /// Complete list of all capability variants (useful for exhaustive audits).
    pub const ALL: &'static [SubtaskCapability] = &[
        SubtaskCapability::ReadWorkspace,
        SubtaskCapability::ReadBrain,
        SubtaskCapability::WriteMemory,
        SubtaskCapability::OutboundSlack,
        SubtaskCapability::ManageCron,
        SubtaskCapability::DelegateSubtask,
        SubtaskCapability::ControlMoss,
        SubtaskCapability::ApproveSkill,
        SubtaskCapability::WriteFiles,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            SubtaskCapability::ReadWorkspace => "read_workspace",
            SubtaskCapability::ReadBrain => "read_brain",
            SubtaskCapability::WriteMemory => "write_memory",
            SubtaskCapability::OutboundSlack => "outbound_slack",
            SubtaskCapability::ManageCron => "manage_cron",
            SubtaskCapability::DelegateSubtask => "delegate_subtask",
            SubtaskCapability::ControlMoss => "control_moss",
            SubtaskCapability::ApproveSkill => "approve_skill",
            SubtaskCapability::WriteFiles => "write_files",
        }
    }
}

/// Monotone-privilege read-only execution policy for a `moss-subtask`.
///
/// Invariants:
/// - `effective_scope` is ALWAYS `<= parent_scope` (never escalates from
///   `Channel(cid)` to `OwnerPrivate`, across channels, or from `Shared` upward).
/// - `max_steps` is clamped into `1..=HARD_SUBTASK_MAX_STEPS`.
/// - Only read-only capabilities ([`SubtaskCapability::ReadWorkspace`] and
///   [`SubtaskCapability::ReadBrain`]) are permitted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubtaskPolicy {
    parent_scope: CallerScope,
    effective_scope: CallerScope,
    max_steps: usize,
}

impl SubtaskPolicy {
    /// Construct a monotone subtask policy bounded by `parent_scope`.
    ///
    /// - When `requested_scope` is `None`, inherits `parent_scope`.
    /// - When `requested_scope` is `Some(req)`, succeeds only if `req <= parent_scope`;
    ///   any attempt to widen beyond `parent_scope` (or pivot to another channel)
    ///   fails closed with `Err`.
    pub fn for_parent(
        parent_scope: CallerScope,
        requested_scope: Option<CallerScope>,
    ) -> Result<Self> {
        validate_caller_scope(&parent_scope)?;
        let effective_scope = match requested_scope {
            None => parent_scope.clone(),
            Some(req) => {
                validate_caller_scope(&req)?;
                if !scope_within_ceiling(&parent_scope, &req) {
                    bail!(
                        "subtask scope `{}` exceeds parent scope ceiling `{}`",
                        req.as_str(),
                        parent_scope.as_str()
                    );
                }
                req
            }
        };

        Ok(Self {
            parent_scope,
            effective_scope,
            max_steps: DEFAULT_SUBTASK_MAX_STEPS,
        })
    }

    /// Override the step ceiling, clamped strictly into `1..=HARD_SUBTASK_MAX_STEPS`.
    pub fn with_max_steps(mut self, max_steps: usize) -> Self {
        self.max_steps = max_steps.clamp(1, HARD_SUBTASK_MAX_STEPS);
        self
    }

    /// Scope of the parent turn that spawned this subtask.
    pub fn parent_scope(&self) -> &CallerScope {
        &self.parent_scope
    }

    /// Effective monotone brain scope enforced on this subtask (`<= parent_scope`).
    pub fn effective_scope(&self) -> &CallerScope {
        &self.effective_scope
    }

    /// Bounded step ceiling (`1..=HARD_SUBTASK_MAX_STEPS`).
    pub fn max_steps(&self) -> usize {
        self.max_steps
    }

    /// Create a fresh [`SubtaskBudget`] initialized to this policy's `max_steps`.
    pub fn budget(&self) -> SubtaskBudget {
        SubtaskBudget::new(self.max_steps)
    }

    /// Return `true` ONLY for strictly read-only capabilities
    /// ([`SubtaskCapability::ReadWorkspace`] and [`SubtaskCapability::ReadBrain`]).
    pub fn permits(&self, cap: SubtaskCapability) -> bool {
        match cap {
            SubtaskCapability::ReadWorkspace | SubtaskCapability::ReadBrain => true,
            SubtaskCapability::WriteMemory
            | SubtaskCapability::OutboundSlack
            | SubtaskCapability::ManageCron
            | SubtaskCapability::DelegateSubtask
            | SubtaskCapability::ControlMoss
            | SubtaskCapability::ApproveSkill
            | SubtaskCapability::WriteFiles => false,
        }
    }

    /// Require capability `cap`, returning a descriptive error when forbidden.
    pub fn require(&self, cap: SubtaskCapability) -> Result<()> {
        if self.permits(cap) {
            Ok(())
        } else {
            bail!(
                "subtask role `{SUBTASK_ROLE}` is strictly read-only and forbids `{}`",
                cap.as_str()
            )
        }
    }

    /// Environment variables enforcing this policy on a spawned subtask process:
    /// - `CC_MOSS_ROLE=moss-subtask`
    /// - `CC_MOSS_SUBTASK_MAX_STEPS=<n>`
    /// - `CC_MOSS_BRAIN_SCOPE=<effective_scope>`
    /// - `CC_MOSS_SUBTASK_PARENT_SCOPE=<parent_scope>`
    pub fn env_vars(&self) -> Vec<(String, String)> {
        vec![
            (crate::moss::ROLE_ENV.to_string(), SUBTASK_ROLE.to_string()),
            (
                SUBTASK_MAX_STEPS_ENV.to_string(),
                self.max_steps.to_string(),
            ),
            (BRAIN_SCOPE_ENV.to_string(), self.effective_scope.as_str()),
            (
                SUBTASK_PARENT_SCOPE_ENV.to_string(),
                self.parent_scope.as_str(),
            ),
        ]
    }
}

/// Error returned by [`SubtaskBudget::try_step`] when a subtask exceeds its
/// step budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SubtaskTruncated {
    pub steps_used: usize,
    pub max_steps: usize,
}

impl fmt::Display for SubtaskTruncated {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "subtask step budget exhausted ({}/{})",
            self.steps_used, self.max_steps
        )
    }
}

impl std::error::Error for SubtaskTruncated {}

/// Final output and step accounting returned by a bounded read-only subtask.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubtaskOutcome {
    pub output: String,
    pub steps_used: usize,
    pub max_steps: usize,
    pub truncated: bool,
}

/// Deterministic step-budget tracker ensuring subtasks halt explicitly with
/// `truncated: true` once `max_steps` is reached.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubtaskBudget {
    steps_used: usize,
    max_steps: usize,
    hit_limit: bool,
}

impl Default for SubtaskBudget {
    fn default() -> Self {
        Self::new(DEFAULT_SUBTASK_MAX_STEPS)
    }
}

impl SubtaskBudget {
    /// Construct a budget with `max_steps` clamped into `1..=HARD_SUBTASK_MAX_STEPS`.
    pub fn new(max_steps: usize) -> Self {
        Self {
            steps_used: 0,
            max_steps: max_steps.clamp(1, HARD_SUBTASK_MAX_STEPS),
            hit_limit: false,
        }
    }

    /// Consume one step if remaining budget permits; otherwise mark truncation
    /// and return `Err(SubtaskTruncated)`.
    pub fn try_step(&mut self) -> Result<usize, SubtaskTruncated> {
        if self.steps_used >= self.max_steps {
            self.hit_limit = true;
            return Err(SubtaskTruncated {
                steps_used: self.steps_used,
                max_steps: self.max_steps,
            });
        }
        self.steps_used += 1;
        Ok(self.steps_used)
    }

    pub fn steps_used(&self) -> usize {
        self.steps_used
    }

    pub fn max_steps(&self) -> usize {
        self.max_steps
    }

    pub fn remaining(&self) -> usize {
        self.max_steps.saturating_sub(self.steps_used)
    }

    pub fn is_exhausted(&self) -> bool {
        self.steps_used >= self.max_steps
    }

    pub fn was_truncated(&self) -> bool {
        self.hit_limit
    }

    /// Produce a [`SubtaskOutcome`] for normal completion (`truncated: false`
    /// unless [`try_step`](Self::try_step) already hit the step limit).
    pub fn finish(&self, output: String) -> SubtaskOutcome {
        SubtaskOutcome {
            output,
            steps_used: self.steps_used,
            max_steps: self.max_steps,
            truncated: self.hit_limit,
        }
    }

    /// Produce a [`SubtaskOutcome`] explicitly marked `truncated: true`.
    pub fn finish_truncated(&self, partial_output: String) -> SubtaskOutcome {
        SubtaskOutcome {
            output: partial_output,
            steps_used: self.steps_used,
            max_steps: self.max_steps,
            truncated: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::{symlink, PermissionsExt};

    use super::*;

    fn sample_task(slot_id: &str, channel: &str, thread_ts: Option<&str>) -> DelegatedTask {
        DelegatedTask::new(
            slot_id,
            Some("worker-build".into()),
            channel,
            thread_ts.map(str::to_string),
            "Run full workspace test suite and summarize failures",
            1_733_000_000_000,
        )
    }

    #[test]
    fn delegation_registry_atomic_lifecycle_and_validation() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path();

        // Empty state returns no delegations without creating files.
        assert!(DelegationRegistry::list_all(state).unwrap().is_empty());
        assert!(DelegationRegistry::active_for_slot(state, "slot-1")
            .unwrap()
            .is_empty());
        assert!(DelegationRegistry::complete_for_slot(
            state,
            "slot-1",
            DelegationStatus::Completed,
            None,
            1_733_000_010_000,
        )
        .unwrap()
        .is_empty());
        assert!(!DelegationRegistry::path(state).exists());

        // Register a delegation with secret material & overlong summary: must redact & cap at 240 chars.
        let mut task = sample_task(
            "01JSLOT000000000000000001",
            "C0123456789",
            Some("1733000777.000100"),
        );
        task.summary = format!(
            concat!("Build with xox", "b-1234567890-abcdef123456\nline2 {}"),
            "x".repeat(300)
        );
        let registered = DelegationRegistry::register(state, task).unwrap();
        assert_eq!(registered.status, DelegationStatus::Running);
        assert_eq!(registered.origin_channel, "C0123456789");
        assert_eq!(
            registered.origin_thread_ts.as_deref(),
            Some("1733000777.000100")
        );
        assert!(!registered.summary.contains("xoxb-"));
        assert!(registered.summary.contains("[REDACTED]"));
        assert!(!registered.summary.contains('\n'));
        assert!(registered.summary.chars().count() <= MAX_SUMMARY_CHARS);

        // Persisted file permissions MUST be 0o600 under <state>/daemon/delegations.json.
        let ledger_path = DelegationRegistry::path(state);
        assert_eq!(ledger_path, state.join("daemon").join(DELEGATIONS_FILE));
        let mode = std::fs::symlink_metadata(&ledger_path)
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600, "delegations.json must be 0600, got {mode:o}");

        // Register a second slot (DM origin, no thread_ts).
        let second = DelegationRegistry::register(
            state,
            sample_task("01JSLOT000000000000000002", "D0123456789", None),
        )
        .unwrap();
        assert_eq!(second.origin_channel, "D0123456789");
        assert_eq!(second.origin_thread_ts, None);

        // Active lookup scopes strictly to the requested slot.
        let active_s1 =
            DelegationRegistry::active_for_slot(state, "01JSLOT000000000000000001").unwrap();
        assert_eq!(active_s1.len(), 1);
        assert_eq!(active_s1[0].id, registered.id);

        // Non-terminal status passed to complete_for_slot MUST fail closed.
        assert!(DelegationRegistry::complete_for_slot(
            state,
            "01JSLOT000000000000000001",
            DelegationStatus::Running,
            None,
            1_733_000_020_000,
        )
        .is_err());

        // Transition slot 1 to Completed with redacted excerpt; slot 2 stays Running.
        let transitioned = DelegationRegistry::complete_for_slot(
            state,
            "01JSLOT000000000000000001",
            DelegationStatus::Completed,
            Some(
                concat!(
                    "All 42 tests passed (ignored xox",
                    "b-1234567890-abcdef123456)"
                )
                .into(),
            ),
            1_733_000_060_000,
        )
        .unwrap();
        assert_eq!(transitioned.len(), 1);
        assert_eq!(transitioned[0].id, registered.id);
        assert_eq!(transitioned[0].status, DelegationStatus::Completed);
        assert_eq!(transitioned[0].completed_at_ms, Some(1_733_000_060_000));
        let excerpt = transitioned[0].result_excerpt.as_deref().unwrap();
        assert!(!excerpt.contains("xoxb-"));
        assert!(excerpt.contains("[REDACTED]"));

        // Slot 1 now has zero active delegations; repeated complete_for_slot is idempotent.
        assert!(
            DelegationRegistry::active_for_slot(state, "01JSLOT000000000000000001")
                .unwrap()
                .is_empty()
        );
        assert!(DelegationRegistry::complete_for_slot(
            state,
            "01JSLOT000000000000000001",
            DelegationStatus::Completed,
            None,
            1_733_000_070_000,
        )
        .unwrap()
        .is_empty());

        // Slot 2 remains Running and can transition to Failed.
        assert_eq!(
            DelegationRegistry::active_for_slot(state, "01JSLOT000000000000000002")
                .unwrap()
                .len(),
            1
        );
        let failed = DelegationRegistry::complete_for_slot(
            state,
            "01JSLOT000000000000000002",
            DelegationStatus::Failed,
            Some("build exited with code 1".into()),
            1_733_000_080_000,
        )
        .unwrap();
        assert_eq!(failed.len(), 1);
        assert_eq!(failed[0].status, DelegationStatus::Failed);
        assert_eq!(DelegationRegistry::list_all(state).unwrap().len(), 2);

        // Validation rejects bad slot_id, lowercase/non-Slack channel IDs, and malformed thread_ts.
        for bad_slot in ["", "../escape", "slot/1", "slot with space", ".hidden"] {
            let t = sample_task(bad_slot, "C0123456789", None);
            assert!(
                DelegationRegistry::register(state, t).is_err(),
                "must reject invalid slot_id `{bad_slot}`"
            );
        }
        for bad_ch in [
            "",
            "U0123456789",
            "C0123456",
            "C01234abc89",
            "../etc/passwd",
            "C0123456789\n",
        ] {
            let t = sample_task("slot-valid-1", bad_ch, None);
            assert!(
                DelegationRegistry::register(state, t).is_err(),
                "must reject invalid origin_channel `{bad_ch}`"
            );
        }
        for bad_ts in [
            "",
            "1733000777",
            ".000100",
            "1733000777.",
            "abc.def",
            "1.2.3",
        ] {
            let t = sample_task("slot-valid-1", "G0123456789", Some(bad_ts));
            assert!(
                DelegationRegistry::register(state, t).is_err(),
                "must reject invalid origin_thread_ts `{bad_ts}`"
            );
        }
    }

    #[test]
    fn delegation_registry_refuses_symlinks_and_prunes_oldest_completed() {
        // 1. Refuse symlink at delegations.json, delegations.lock, and <state>/daemon.
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path();
        let daemon_dir = state.join("daemon");
        std::fs::create_dir_all(&daemon_dir).unwrap();
        let decoy = dir.path().join("decoy.json");
        std::fs::write(&decoy, "{\"schema\":1,\"tasks\":[]}\n").unwrap();

        let target = DelegationRegistry::path(state);
        symlink(&decoy, &target).unwrap();
        assert!(DelegationRegistry::list_all(state).is_err());
        assert!(DelegationRegistry::active_for_slot(state, "slot-1").is_err());
        assert!(
            DelegationRegistry::register(state, sample_task("slot-1", "C0123456789", None))
                .is_err()
        );
        assert!(DelegationRegistry::complete_for_slot(
            state,
            "slot-1",
            DelegationStatus::Completed,
            None,
            1_733_000_000_000
        )
        .is_err());
        std::fs::remove_file(&target).unwrap();

        let lock_path = DelegationRegistry::lock_path(state);
        let _ = std::fs::remove_file(&lock_path);
        symlink(&decoy, &lock_path).unwrap();
        assert!(
            DelegationRegistry::register(state, sample_task("slot-1", "C0123456789", None))
                .is_err()
        );
        assert!(DelegationRegistry::complete_for_slot(
            state,
            "slot-1",
            DelegationStatus::Completed,
            None,
            1_733_000_000_000
        )
        .is_err());
        std::fs::remove_file(&lock_path).unwrap();

        let dir2 = tempfile::tempdir().unwrap();
        let state2 = dir2.path().join("state");
        let outside = dir2.path().join("outside");
        std::fs::create_dir_all(&state2).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        symlink(&outside, state2.join("daemon")).unwrap();
        assert!(DelegationRegistry::list_all(&state2).is_err());
        assert!(
            DelegationRegistry::register(&state2, sample_task("slot-1", "C0123456789", None))
                .is_err()
        );

        // 2. Pruning oldest completed entries when exceeding MAX_ACTIVE_DELEGATIONS.
        let prune_dir = tempfile::tempdir().unwrap();
        let pstate = prune_dir.path();
        let mut first_completed_id = String::new();
        for i in 0..MAX_ACTIVE_DELEGATIONS {
            let slot_id = format!("slot-{i:03}");
            let mut t = sample_task(&slot_id, "C0123456789", None);
            t.dispatched_at_ms = 1_733_000_000_000 + i as i64;
            let reg = DelegationRegistry::register(pstate, t).unwrap();
            if i < 2 {
                if i == 0 {
                    first_completed_id = reg.id;
                }
                DelegationRegistry::complete_for_slot(
                    pstate,
                    &slot_id,
                    DelegationStatus::Completed,
                    None,
                    1_733_001_000_000 + i as i64,
                )
                .unwrap();
            }
        }
        // Adding entry #129 prunes the oldest completed entry (slot-000) and keeps len == 128.
        let newest = DelegationRegistry::register(
            pstate,
            sample_task("slot-new", "C0123456789", Some("1733000999.000100")),
        )
        .unwrap();
        let all = DelegationRegistry::list_all(pstate).unwrap();
        assert_eq!(all.len(), MAX_ACTIVE_DELEGATIONS);
        assert!(
            !all.iter().any(|t| t.id == first_completed_id),
            "oldest completed delegation must have been pruned"
        );
        assert!(all.iter().any(|t| t.id == newest.id));
    }

    #[test]
    fn subtask_budget_sets_truncated_true_on_step_limit() {
        // Clamp checks: 0 clamps to 1; values above HARD_SUBTASK_MAX_STEPS clamp to 20.
        assert_eq!(SubtaskBudget::new(0).max_steps(), 1);
        assert_eq!(SubtaskBudget::new(999).max_steps(), HARD_SUBTASK_MAX_STEPS);
        assert_eq!(
            SubtaskBudget::default().max_steps(),
            DEFAULT_SUBTASK_MAX_STEPS
        );

        // Normal completion within budget returns truncated: false.
        let mut ok_budget = SubtaskBudget::new(3);
        assert_eq!(ok_budget.try_step(), Ok(1));
        assert_eq!(ok_budget.try_step(), Ok(2));
        assert_eq!(ok_budget.remaining(), 1);
        let ok_outcome = ok_budget.finish("found 2 matches".into());
        assert_eq!(
            ok_outcome,
            SubtaskOutcome {
                output: "found 2 matches".into(),
                steps_used: 2,
                max_steps: 3,
                truncated: false,
            }
        );

        // Exhausting budget triggers Err(SubtaskTruncated) and sets truncated: true.
        let mut capped = SubtaskBudget::new(3);
        assert_eq!(capped.try_step(), Ok(1));
        assert_eq!(capped.try_step(), Ok(2));
        assert_eq!(capped.try_step(), Ok(3));
        assert!(capped.is_exhausted());
        assert_eq!(
            capped.try_step(),
            Err(SubtaskTruncated {
                steps_used: 3,
                max_steps: 3,
            })
        );
        assert!(capped.was_truncated());

        let truncated = capped.finish_truncated("partial scan output".into());
        assert_eq!(
            truncated,
            SubtaskOutcome {
                output: "partial scan output".into(),
                steps_used: 3,
                max_steps: 3,
                truncated: true,
            }
        );

        // Even calling finish() after hitting the step cap MUST NOT silently drop truncated: true.
        let guarded = capped.finish("partial scan output".into());
        assert!(guarded.truncated);
        assert_eq!(guarded.steps_used, 3);
        assert_eq!(guarded.max_steps, 3);
    }

    #[test]
    fn subtask_policy_enforces_monotone_scope_and_read_only_capabilities() {
        let owner = CallerScope::OwnerPrivate;
        let c1 = CallerScope::Channel("C0123456789".into());
        let c2 = CallerScope::Channel("C0999999999".into());
        let shared = CallerScope::Shared;

        // OwnerMain may spawn OwnerPrivate, a narrower Channel, or Shared subtask.
        let owner_default = SubtaskPolicy::for_parent(owner.clone(), None).unwrap();
        assert_eq!(owner_default.effective_scope(), &owner);
        assert_eq!(owner_default.max_steps(), DEFAULT_SUBTASK_MAX_STEPS);

        let owner_narrowed = SubtaskPolicy::for_parent(owner.clone(), Some(c1.clone()))
            .unwrap()
            .with_max_steps(99);
        assert_eq!(owner_narrowed.parent_scope(), &owner);
        assert_eq!(owner_narrowed.effective_scope(), &c1);
        assert_eq!(owner_narrowed.max_steps(), HARD_SUBTASK_MAX_STEPS);

        let owner_shared = SubtaskPolicy::for_parent(owner.clone(), Some(shared.clone())).unwrap();
        assert_eq!(owner_shared.effective_scope(), &shared);

        // ChannelWorker(C1) may stay in C1 or narrow to Shared, NEVER escalate to OwnerPrivate or C2.
        let c1_same = SubtaskPolicy::for_parent(c1.clone(), None).unwrap();
        assert_eq!(c1_same.effective_scope(), &c1);
        let c1_explicit = SubtaskPolicy::for_parent(c1.clone(), Some(c1.clone())).unwrap();
        assert_eq!(c1_explicit.effective_scope(), &c1);
        let c1_narrowed = SubtaskPolicy::for_parent(c1.clone(), Some(shared.clone())).unwrap();
        assert_eq!(c1_narrowed.effective_scope(), &shared);

        assert!(
            SubtaskPolicy::for_parent(c1.clone(), Some(owner.clone())).is_err(),
            "ChannelWorker MUST NEVER spawn an OwnerPrivate subtask"
        );
        assert!(
            SubtaskPolicy::for_parent(c1.clone(), Some(c2.clone())).is_err(),
            "ChannelWorker(C1) MUST NEVER spawn a cross-channel subtask for C2"
        );

        // Shared parent may ONLY stay Shared.
        assert!(SubtaskPolicy::for_parent(shared.clone(), None).is_ok());
        assert!(SubtaskPolicy::for_parent(shared.clone(), Some(shared.clone())).is_ok());
        assert!(SubtaskPolicy::for_parent(shared.clone(), Some(c1.clone())).is_err());
        assert!(SubtaskPolicy::for_parent(shared.clone(), Some(owner.clone())).is_err());

        // Read-only capability matrix: ONLY ReadWorkspace and ReadBrain return true.
        for cap in SubtaskCapability::ALL {
            let expected = matches!(
                cap,
                SubtaskCapability::ReadWorkspace | SubtaskCapability::ReadBrain
            );
            assert_eq!(
                owner_default.permits(*cap),
                expected,
                "unexpected permits result for {cap:?}"
            );
            assert_eq!(owner_default.require(*cap).is_ok(), expected);
        }

        // env_vars carry role, clamped max_steps, effective monotone scope, and parent scope.
        let env = c1_same.with_max_steps(5).env_vars();
        assert!(env.contains(&(crate::moss::ROLE_ENV.to_string(), SUBTASK_ROLE.to_string())));
        assert!(env.contains(&(SUBTASK_MAX_STEPS_ENV.to_string(), "5".to_string())));
        assert!(env.contains(&(
            BRAIN_SCOPE_ENV.to_string(),
            "channel:C0123456789".to_string()
        )));
        assert!(env.contains(&(
            SUBTASK_PARENT_SCOPE_ENV.to_string(),
            "channel:C0123456789".to_string()
        )));

        assert!(is_subtask_role_value(Some("moss-subtask")));
        assert!(!is_subtask_role_value(Some("moss")));
        assert!(!is_subtask_role_value(None));
        assert_eq!(parse_subtask_max_steps(None), DEFAULT_SUBTASK_MAX_STEPS);
        assert_eq!(parse_subtask_max_steps(Some("0")), 1);
        assert_eq!(parse_subtask_max_steps(Some("50")), HARD_SUBTASK_MAX_STEPS);
        assert_eq!(parse_subtask_max_steps(Some("12")), 12);
    }

    #[test]
    fn task_tier_classifies_direct_vs_offload_tasks() {
        assert_eq!(classify_task_tier(0, false, false), TaskTier::DirectL0L1);
        assert_eq!(classify_task_tier(60, false, false), TaskTier::DirectL0L1);
        assert!(!TaskTier::DirectL0L1.should_offload());

        assert_eq!(classify_task_tier(61, false, false), TaskTier::OffloadL2L3);
        assert_eq!(classify_task_tier(10, true, false), TaskTier::OffloadL2L3);
        assert_eq!(classify_task_tier(10, false, true), TaskTier::OffloadL2L3);
        assert!(TaskTier::OffloadL2L3.should_offload());
    }

    #[test]
    fn complete_matching_resolves_session_ids_and_tmux_pane_id_and_validates_pane() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path();

        // Invalid tmux_pane_id values must be rejected.
        for bad_pane in ["7", "%", "%abc", "%12x", "pane-1", "%1\n"] {
            let bad = sample_task("slot-bad-pane", "C0123456789", None)
                .with_tmux_pane_id(Some(bad_pane.into()));
            assert!(
                DelegationRegistry::register(state, bad).is_err(),
                "must reject invalid tmux_pane_id `{bad_pane}`"
            );
        }

        // AGY-style delegation registered with synthetic UUID + tmux pane `%42`.
        let agy_task = sample_task(
            "synthetic-uuid-agy",
            "C0123456789",
            Some("1733000100.000200"),
        )
        .with_tmux_pane_id(Some("%42".into()));
        let reg_agy = DelegationRegistry::register(state, agy_task).unwrap();
        assert_eq!(reg_agy.tmux_pane_id.as_deref(), Some("%42"));

        // Claude-style delegation registered with an older historical session_id.
        let claude_task =
            sample_task("old-claude-sid-1", "D0123456789", None).with_tmux_pane_id(None);
        let reg_claude = DelegationRegistry::register(state, claude_task).unwrap();

        // Complete AGY delegation via a different real ULID slot_id matching `%42`.
        let done_agy = DelegationRegistry::complete_matching(
            state,
            "01JREALAGYSLOT00000000001",
            &["real-agy-conv-id".into()],
            Some("%42"),
            DelegationStatus::Completed,
            Some("AGY refactor complete".into()),
            1_733_000_050_000,
        )
        .unwrap();
        assert_eq!(done_agy.len(), 1);
        assert_eq!(done_agy[0].id, reg_agy.id);
        assert_eq!(done_agy[0].status, DelegationStatus::Completed);

        // Complete Claude delegation via historical `session_ids`.
        let done_claude = DelegationRegistry::complete_matching(
            state,
            "01JREALCLAUDESLOT00000002",
            &["old-claude-sid-1".into(), "new-claude-sid-2".into()],
            None,
            DelegationStatus::Failed,
            Some("slot interrupted".into()),
            1_733_000_060_000,
        )
        .unwrap();
        assert_eq!(done_claude.len(), 1);
        assert_eq!(done_claude[0].id, reg_claude.id);
        assert_eq!(done_claude[0].status, DelegationStatus::Failed);
    }

    #[test]
    fn complete_matching_ignores_older_finish_timestamp_for_newer_delegation() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path();

        let dispatched_at = 1_733_000_050_000i64;
        let mut fresh = sample_task(
            "01JSLOTFRESH0000000000001",
            "C0123456789",
            Some("1733000100.000200"),
        );
        fresh.dispatched_at_ms = dispatched_at;
        let saved = DelegationRegistry::register(state, fresh).unwrap();

        // An older completion timestamp MUST NOT complete a freshly dispatched delegation.
        let skipped = DelegationRegistry::complete_matching(
            state,
            "01JSLOTFRESH0000000000001",
            &[],
            None,
            DelegationStatus::Completed,
            Some("stale prior turn".into()),
            dispatched_at - 1,
        )
        .unwrap();
        assert!(skipped.is_empty());
        assert_eq!(
            DelegationRegistry::active_for_slot(state, "01JSLOTFRESH0000000000001")
                .unwrap()
                .len(),
            1
        );

        // Once completion timestamp is >= dispatched_at_ms, it transitions cleanly.
        let done = DelegationRegistry::complete_matching(
            state,
            "01JSLOTFRESH0000000000001",
            &[],
            None,
            DelegationStatus::Completed,
            Some("fresh turn done".into()),
            dispatched_at,
        )
        .unwrap();
        assert_eq!(done.len(), 1);
        assert_eq!(done[0].id, saved.id);
        assert_eq!(done[0].status, DelegationStatus::Completed);
    }
}
