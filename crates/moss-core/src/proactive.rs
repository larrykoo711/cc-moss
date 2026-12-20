//! Deterministic 0-Token patrol state machine, `HEARTBEAT.md` gating,
//! pure-Rust 5-field Cron scheduler & atomic store, 30-minute semantic
//! deduplication cache, and atomic proactive notice queue.
//!
//! Security & operational invariants:
//! - Every rule in [`PatrolEngine`] is clock-injected and deterministic (0 LLM tokens).
//! - 2-hour idle archival ([`PatrolAction::ArchiveIdle`]) ONLY archives offline
//!   registry metadata; it MUST NEVER delete, move, or modify a session's working
//!   directory on disk.
//! - `cron/jobs.json` and `<state>/daemon/proactive-notices/<id>.json` use
//!   `symlink_metadata` + `O_NOFOLLOW` + `0o600` temp files + `fsync` + atomic
//!   rename; `CronStore` serializes mutations with an exclusive advisory `flock`
//!   on `<home>/cron/.lock`.
//! - [`CronMode::NoAgent`] stores argv-only `Vec<String>` (never a shell `-c`
//!   string by default).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs::{DirBuilder, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

use crate::brain::snapshot::sha256_hex;
use crate::config::parse_quiet_hours_hhmm;
use crate::slack::redact_text;
use crate::slack::routing::{validate_channel_id, validate_thread_ts};
use crate::transcript::{ApiFailure, ApiFailureKind};

/// Stable-idle debounce duration before emitting a session turn completion (5 seconds).
pub const COMPLETION_DEBOUNCE_MS: i64 = 5_000;
/// Interval between Round 1 and Round 2 pane SHA-256 stuck checks (5 minutes).
pub const STUCK_CHECK_INTERVAL_MS: i64 = 300_000;
/// Sliding window duration for read-only quota / rate-limit failure probing (5 minutes).
pub const QUOTA_PROBE_INTERVAL_MS: i64 = 300_000;
/// Idle duration threshold before archiving a non-Moss session offline (2 hours).
pub const IDLE_ARCHIVE_SECS: i64 = 7_200;
/// Semantic deduplication window suppressing near-duplicate alerts (30 minutes).
pub const SEMANTIC_DEDUP_WINDOW_MS: i64 = 1_800_000;
/// Default cooldown between repeated stuck alerts for the same session (30 minutes).
pub const STUCK_ALERT_COOLDOWN_MS: i64 = 1_800_000;
/// Default cooldown between repeated quota warnings (30 minutes).
pub const QUOTA_WARNING_COOLDOWN_MS: i64 = 1_800_000;
/// Default timeout for `--no-agent` deterministic Cron command probes (30 seconds).
pub const NO_AGENT_TIMEOUT_SECS: u64 = 30;
/// Maximum captured stdout/stderr bytes for `--no-agent` Cron probes (8 KiB).
pub const NO_AGENT_MAX_OUTPUT_BYTES: usize = 8 * 1024;
/// Default Jaccard token similarity threshold for [`SemanticDedupCache`].
pub const SEMANTIC_JACCARD_THRESHOLD: f64 = 0.75;
/// Subdirectory under `<state>/daemon/` holding pending atomic proactive notices.
pub const PROACTIVE_NOTICES_DIR: &str = "proactive-notices";
/// Subdirectory under `<state>/daemon/` holding pending 1-Tap Cron approval proposals.
pub const CRON_PROPOSALS_DIR: &str = "cron-proposals";
/// JSON schema version for [`CronProposal`] files.
pub const CRON_PROPOSAL_SCHEMA: u32 = 1;
/// Retention duration before completed one-shot Cron jobs are auto-pruned (24 hours).
pub const ONCE_CRON_PRUNE_AFTER_MS: i64 = 24 * 60 * 60 * 1000;
/// Minimum allowed delay for Agent-proposed one-shot timers (5 minutes).
pub const MIN_ONCE_CRON_DELAY_MS: i64 = 5 * 60 * 1000;
/// Maximum allowed delay for Agent-proposed one-shot timers (24 hours).
pub const MAX_ONCE_CRON_DELAY_MS: i64 = 24 * 60 * 60 * 1000;
/// Maximum active uncompleted one-shot timers allowed when Agent proposes a new one-shot.
pub const MAX_ACTIVE_ONCE_CRONS: usize = 5;
/// Subdirectory under `<moss_home>/` holding isolated Cron definitions.
pub const CRON_DIR: &str = "cron";
/// Subdirectory under `<moss_home>/cron/` holding per-job micro-state cursor JSON files.
pub const CRON_STATE_DIR: &str = "state";
/// JSON schema version for [`CronJobState`] files under `<moss_home>/cron/state/<job_id>.json`.
pub const CRON_STATE_SCHEMA: u32 = 1;
/// Maximum allowed serialized size for a [`CronJobState`] file (8 KiB).
pub const CRON_STATE_MAX_BYTES: usize = 8 * 1024;
/// Maximum lookback window (24 hours = 1,440 minutes) for [`CronCatchUpPolicy::RunOnce`].
pub const CRON_CATCH_UP_MAX_LOOKBACK_MINS: i64 = 1_440;
/// Relative path to Cron job definitions under `<moss_home>/`.
pub const CRON_JOBS_REL: &str = "cron/jobs.json";
/// JSON schema version for [`CronStore`] files.
pub const CRON_STORE_SCHEMA: u32 = 1;
/// JSON schema version for [`ProactiveNotice`] files.
pub const PROACTIVE_NOTICE_SCHEMA: u32 = 1;
/// JSON schema version for `<state>/daemon/patrol-status.json`.
pub const PATROL_STATUS_SCHEMA: u32 = 1;
/// Filename for the daemon-persisted patrol status snapshot under `<state>/daemon/`.
pub const PATROL_STATUS_FILE: &str = "patrol-status.json";
/// JSON schema version for `<state>/daemon/workers-status.json`.
pub const WORKERS_STATUS_SCHEMA: u32 = 1;
/// Filename for the daemon-persisted warm channel worker pool snapshot under `<state>/daemon/`.
pub const WORKERS_STATUS_FILE: &str = "workers-status.json";
/// JSON schema version for `<state>/daemon/watch-status.json`.
pub const WATCH_STATUS_SCHEMA: u32 = 1;
/// Filename for the daemon-persisted unified 5-Watch snapshot under `<state>/daemon/`.
pub const WATCH_STATUS_FILE: &str = "watch-status.json";

const CRON_LOCK_FILENAME: &str = ".lock";
const CRON_JOBS_FILENAME: &str = "jobs.json";
const MAX_CRON_FILE_BYTES: usize = 1024 * 1024;
const MAX_NOTICE_FILE_BYTES: usize = 64 * 1024;
const MAX_STATUS_FILE_BYTES: usize = 256 * 1024;
const MAX_NOTICE_TITLE_CHARS: usize = 200;
const MAX_NOTICE_BODY_BYTES: usize = 16 * 1024;
const MAX_CRON_PROMPT_BYTES: usize = 8 * 1024;
const MAX_ID_LEN: usize = 64;
const MAX_DEDUP_ENTRIES_PER_SCOPE: usize = 128;

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

// ---------------------------------------------------------------- QuietHours & HEARTBEAT.md

/// A 24-hour local time window `[start_mins, end_mins)` supporting both same-day
/// ranges (`01:00-06:00`) and overnight wrap ranges (`23:00-08:00`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuietHours {
    pub start_mins: u16,
    pub end_mins: u16,
}

impl QuietHours {
    /// Parse `HH:MM-HH:MM` (`00..=23`, `00..=59`, `start != end`).
    pub fn parse(raw: &str) -> Result<Self> {
        let Some((start_mins, end_mins)) = parse_quiet_hours_hhmm(raw) else {
            bail!(
                "invalid time window `{raw}` (expected HH:MM-HH:MM with 00..=23, 00..=59, start != end)"
            );
        };
        Ok(Self {
            start_mins,
            end_mins,
        })
    }

    /// Return `true` when `(hour, minute)` falls inside `[start_mins, end_mins)`.
    /// Handles both normal (`01:00-06:00`) and overnight wrap (`23:00-08:00`) windows.
    pub fn contains_hhmm(&self, hour: u8, minute: u8) -> bool {
        if hour > 23 || minute > 59 || self.start_mins == self.end_mins {
            return false;
        }
        let now = u16::from(hour) * 60 + u16::from(minute);
        if self.start_mins < self.end_mins {
            now >= self.start_mins && now < self.end_mins
        } else {
            now >= self.start_mins || now < self.end_mins
        }
    }

    /// Alias of [`Self::contains_hhmm`] for readability at quiet-hours call sites.
    pub fn is_within_quiet_hours(&self, hour: u8, minute: u8) -> bool {
        self.contains_hhmm(hour, minute)
    }

    /// Format back into canonical `HH:MM-HH:MM`.
    pub fn format_hhmm(&self) -> String {
        format!(
            "{:02}:{:02}-{:02}:{:02}",
            self.start_mins / 60,
            self.start_mins % 60,
            self.end_mins / 60,
            self.end_mins % 60
        )
    }
}

/// Extract an optional `activeHours: HH:MM-HH:MM` (or `active_hours:`) header
/// from `HEARTBEAT.md` (either inside YAML frontmatter or as a non-comment header
/// line). HTML comments (`<!-- ... -->`) are stripped first.
pub fn parse_heartbeat_active_hours(md: &str) -> Option<QuietHours> {
    let stripped = strip_html_comments(md);
    for line in stripped.lines() {
        let trimmed = line.trim();
        if let Some(window) =
            active_hours_header_value(trimmed).and_then(|val| QuietHours::parse(val).ok())
        {
            return Some(window);
        }
    }
    None
}

/// Return `true` only when `HEARTBEAT.md` contains at least one actionable
/// checklist item or instruction after stripping HTML comments (`<!-- ... -->`),
/// YAML frontmatter, `activeHours:` metadata lines, Markdown `#` headers, blank
/// lines, horizontal rules (`---` / `***` / `___`), and empty checkboxes
/// (`- [ ]` with no text).
pub fn has_actionable_heartbeat(md: &str) -> bool {
    let without_comments = strip_html_comments(md);
    let body = strip_yaml_frontmatter(&without_comments);
    for line in body.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed.starts_with('#')
            || is_horizontal_rule(trimmed)
            || active_hours_header_value(trimmed).is_some()
            || is_empty_checkbox_or_bullet(trimmed)
        {
            continue;
        }
        return true;
    }
    false
}

/// Decide whether a `HEARTBEAT.md` tick should invoke the LLM at `(local_hour, local_minute)`.
///
/// Returns `false` (0 LLM tokens) when:
/// - `HEARTBEAT.md` has no actionable items ([`has_actionable_heartbeat`]), OR
/// - `(local_hour, local_minute)` falls inside `quiet_hours`, OR
/// - `HEARTBEAT.md` declares an `activeHours:` header and `(local_hour, local_minute)`
///   is outside that active window.
pub fn should_run_heartbeat(
    md: &str,
    quiet_hours: Option<&QuietHours>,
    local_hour: u8,
    local_minute: u8,
) -> bool {
    if local_hour > 23 || local_minute > 59 {
        return false;
    }
    if !has_actionable_heartbeat(md) {
        return false;
    }
    if quiet_hours.is_some_and(|qh| qh.contains_hhmm(local_hour, local_minute)) {
        return false;
    }
    if parse_heartbeat_active_hours(md)
        .is_some_and(|active| !active.contains_hhmm(local_hour, local_minute))
    {
        return false;
    }
    true
}

/// Return `true` when a heartbeat or Cron reply is an intentional silence sentinel
/// that MUST be swallowed without posting to Slack:
/// - empty / whitespace-only
/// - `HEARTBEAT_OK` (case-insensitive, optional surrounding whitespace, punctuation, or backticks)
/// - `[SILENT]` or `[[silent]]`
/// - `NO_REPLY`
/// - any combination of those sentinels with no substantive body text.
pub fn is_heartbeat_ok_or_silent(reply: &str) -> bool {
    let mut cleaned = strip_ascii_ci_token(reply, "[[silent]]");
    cleaned = strip_ascii_ci_token(&cleaned, "[silent]");
    let trimmed = cleaned.trim().trim_matches(|c: char| {
        c.is_whitespace()
            || matches!(
                c,
                '`' | '*'
                    | '_'
                    | '.'
                    | '!'
                    | ','
                    | ':'
                    | ';'
                    | '('
                    | ')'
                    | '['
                    | ']'
                    | '"'
                    | '\''
                    | '-'
                    | '—'
                    | '。'
                    | '！'
            )
    });
    trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("HEARTBEAT_OK")
        || trimmed.eq_ignore_ascii_case("NO_REPLY")
}

fn strip_html_comments(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(open) = rest.find("<!--") {
        out.push_str(&rest[..open]);
        let after_open = &rest[open + 4..];
        if let Some(close) = after_open.find("-->") {
            rest = &after_open[close + 3..];
        } else {
            return out;
        }
    }
    out.push_str(rest);
    out
}

fn strip_yaml_frontmatter(text: &str) -> &str {
    let trimmed_leading = text.trim_start_matches([' ', '\t', '\r', '\n']);
    let mut lines = trimmed_leading.split_inclusive('\n');
    let Some(first) = lines.next() else {
        return trimmed_leading;
    };
    if first.trim() != "---" {
        return trimmed_leading;
    }
    let mut consumed = first.len();
    for line in lines {
        consumed += line.len();
        let trimmed = line.trim();
        if trimmed == "---" || trimmed == "..." {
            return &trimmed_leading[consumed..];
        }
    }
    trimmed_leading
}

fn active_hours_header_value(trimmed: &str) -> Option<&str> {
    let (key, val) = trimmed.split_once(':')?;
    let key_norm = key.trim().to_ascii_lowercase();
    if matches!(
        key_norm.as_str(),
        "activehours" | "active_hours" | "active-hours"
    ) {
        return Some(val.trim().trim_matches(|c| matches!(c, '"' | '\'' | '`')));
    }
    None
}

fn is_horizontal_rule(trimmed: &str) -> bool {
    let mut marker: Option<char> = None;
    let mut count = 0usize;
    for ch in trimmed.chars() {
        if ch == ' ' || ch == '\t' {
            continue;
        }
        if matches!(ch, '-' | '*' | '_') {
            match marker {
                None => {
                    marker = Some(ch);
                    count = 1;
                }
                Some(m) if m == ch => count += 1,
                Some(_) => return false,
            }
        } else {
            return false;
        }
    }
    count >= 3
}

fn is_empty_checkbox_or_bullet(trimmed: &str) -> bool {
    let mut s = trimmed;
    while let Some(rest) = s.strip_prefix('>') {
        s = rest.trim_start();
    }
    if s.is_empty() {
        return true;
    }
    if let Some(first) = s.chars().next().filter(|c| matches!(c, '-' | '*' | '+')) {
        let after = &s[first.len_utf8()..];
        if after.is_empty() {
            return true;
        }
        if after.starts_with(char::is_whitespace) {
            s = after.trim_start();
        }
    }
    if let Some(rest) = s
        .strip_prefix("[ ]")
        .or_else(|| s.strip_prefix("[x]"))
        .or_else(|| s.strip_prefix("[X]"))
        .or_else(|| s.strip_prefix("[]"))
    {
        return rest.trim().is_empty();
    }
    s.is_empty()
}

fn strip_ascii_ci_token(input: &str, ascii_token: &str) -> String {
    let pat = ascii_token.as_bytes();
    if pat.is_empty() || input.len() < pat.len() {
        return input.to_string();
    }
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    let mut last_copy = 0usize;
    while i + pat.len() <= bytes.len() {
        if bytes[i..i + pat.len()].eq_ignore_ascii_case(pat) {
            out.push_str(&input[last_copy..i]);
            i += pat.len();
            last_copy = i;
        } else {
            i += 1;
        }
    }
    out.push_str(&input[last_copy..]);
    out
}

// ---------------------------------------------------------------- 4 Deterministic Patrol Rules

/// Policy for archiving long-idle non-Moss sessions offline in the registry.
///
/// INVARIANT: Idle archival ONLY transitions offline registry metadata
/// (`archived_at_ms`). It MUST NEVER delete, move, or modify any working
/// directory on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct IdleArchivePolicy {
    pub enabled: bool,
    pub idle_after_secs: i64,
}

impl Default for IdleArchivePolicy {
    fn default() -> Self {
        Self {
            enabled: true,
            idle_after_secs: IDLE_ARCHIVE_SECS,
        }
    }
}

/// Clock-injectable thresholds for [`PatrolEngine`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PatrolConfig {
    pub completion_debounce_ms: i64,
    pub stuck_check_interval_ms: i64,
    pub stuck_alert_cooldown_ms: i64,
    pub quota_probe_window_ms: i64,
    pub quota_failure_threshold: usize,
    pub quota_warning_cooldown_ms: i64,
    pub idle_archive: IdleArchivePolicy,
}

impl Default for PatrolConfig {
    fn default() -> Self {
        Self {
            completion_debounce_ms: COMPLETION_DEBOUNCE_MS,
            stuck_check_interval_ms: STUCK_CHECK_INTERVAL_MS,
            stuck_alert_cooldown_ms: STUCK_ALERT_COOLDOWN_MS,
            quota_probe_window_ms: QUOTA_PROBE_INTERVAL_MS,
            quota_failure_threshold: 2,
            quota_warning_cooldown_ms: QUOTA_WARNING_COOLDOWN_MS,
            idle_archive: IdleArchivePolicy::default(),
        }
    }
}

/// Read-only point-in-time snapshot of one managed (non-Moss) session fed into [`PatrolEngine`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionSnapshot {
    pub slot_id: String,
    pub name: String,
    pub cwd: String,
    pub running: bool,
    pub in_turn: bool,
    pub has_open_ask: bool,
    pub has_active_subagent: bool,
    pub transcript_bytes: u64,
    pub last_activity_ms: i64,
    pub pane_tail_redacted: Option<String>,
    #[serde(default)]
    pub pane_captured_at_ms: Option<i64>,
    #[serde(default)]
    pub archivable_closed: bool,
    #[serde(default)]
    pub recent_turn_finished_at_ms: Option<i64>,
}

/// One read-only API / quota failure sample derived from `Registry::api_failures`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuotaFailureSample {
    pub slot_id: String,
    pub status: Option<i64>,
    pub model: Option<String>,
    pub at_ms: i64,
    pub is_quota_or_unavailable: bool,
}

impl QuotaFailureSample {
    /// Convert a [`crate::transcript::ApiFailure`] entry into a patrol sample.
    pub fn from_api_failure(
        slot_id: impl Into<String>,
        failure: &ApiFailure,
        fallback_now_ms: i64,
    ) -> Self {
        let is_quota_or_unavailable =
            failure.status == Some(429) || failure.kind == ApiFailureKind::ModelUnavailable;
        Self {
            slot_id: slot_id.into(),
            status: failure.status,
            model: failure.model.clone(),
            at_ms: failure.at_ms.unwrap_or(fallback_now_ms),
            is_quota_or_unavailable,
        }
    }
}

/// Pending 5-second stable-idle completion candidate (filters transient subagent pauses).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompletionCandidate {
    pub slot_id: String,
    pub name: String,
    pub idle_since_ms: i64,
    pub transcript_bytes: u64,
}

/// Maximum number of `SessionStuck` escalations emitted for a single continuous
/// stuck episode (same pane hash & transcript byte size). Resets to 0 as soon as
/// genuine progress is observed, preventing 30m idle loops from burning Moss tokens.
pub const MAX_STUCK_ALERTS_PER_EPISODE: u32 = 3;

/// Two-round pane SHA-256 stuck-detection state for one running in-turn session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StuckProbeState {
    pub round1_hash: String,
    pub round1_transcript_bytes: u64,
    pub round1_at_ms: i64,
    #[serde(default)]
    pub round1_captured_at_ms: i64,
    pub last_alerted_at_ms: Option<i64>,
    #[serde(default)]
    pub last_alerted_captured_at_ms: Option<i64>,
    #[serde(default)]
    pub alert_count: u32,
}

/// Sliding-window quota / rate-limit probe state.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuotaProbeState {
    pub last_warned_at_ms: Option<i64>,
    pub last_failure_count: usize,
}

/// Deterministic action emitted by [`PatrolEngine::evaluate`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PatrolAction {
    /// A managed session finished a turn and remained stably idle for >= 5s
    /// with unchanged transcript size and no active subagent.
    SessionCompleted {
        slot_id: String,
        name: String,
        completed_at_ms: i64,
    },
    /// Two consecutive pane SHA-256 captures >= 5m apart were byte-identical
    /// with no transcript growth and no blocking `ask` pending.
    SessionStuck {
        slot_id: String,
        name: String,
        fingerprint_sha256: String,
        stuck_since_ms: i64,
    },
    /// Read-only API failure probe observed repeated failures or HTTP 429 / quota exhaustion.
    QuotaWarning {
        failure_count: usize,
        latest_status: Option<i64>,
        latest_model: Option<String>,
        window_secs: u64,
    },
    /// Long-idle non-Moss session eligible for offline registry archival ONLY.
    ///
    /// INVARIANT: Callers MUST ONLY mark the session archived in the registry and
    /// MUST NEVER delete, move, or modify the session's working directory on disk.
    ArchiveIdle {
        slot_id: String,
        name: String,
        idle_secs: u64,
    },
}

fn default_patrol_status_schema() -> u32 {
    PATROL_STATUS_SCHEMA
}

fn default_quota_state() -> String {
    "ok".to_string()
}

/// Read-only status summary of [`PatrolEngine`] internals persisted to
/// `<state>/daemon/patrol-status.json` for CLI diagnostics (`moss patrol status`)
/// and the embedded Web Console.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PatrolStatusSnapshot {
    #[serde(default = "default_patrol_status_schema")]
    pub schema: u32,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_patrol_at: Option<String>,
    #[serde(default)]
    pub quiet_hours_active: bool,
    #[serde(default)]
    pub tracked_sessions: usize,
    #[serde(default)]
    pub nudged_count: u64,
    #[serde(default)]
    pub archived_count: u64,
    #[serde(default = "default_quota_state")]
    pub last_quota_state: String,
    #[serde(default)]
    pub hourly_activity: [u32; 24],
    #[serde(default)]
    pub pending_completions: usize,
    #[serde(default)]
    pub active_stuck_probes: usize,
    #[serde(default)]
    pub archived_emitted: usize,
    #[serde(default)]
    pub last_quota_failure_count: usize,
    #[serde(default)]
    pub last_quota_warned_at_ms: Option<i64>,
    #[serde(default)]
    pub hygiene_reaped_count: u64,
}

impl PatrolStatusSnapshot {
    /// Returns a copy with volatile heartbeat timestamps cleared so writers and SSE
    /// listeners can detect genuine semantic changes without churning on idle ticks.
    pub fn semantic_key(&self) -> Self {
        let mut copy = self.clone();
        copy.updated_at.clear();
        copy.last_patrol_at = None;
        copy
    }
}

impl Default for PatrolStatusSnapshot {
    fn default() -> Self {
        Self {
            schema: PATROL_STATUS_SCHEMA,
            updated_at: String::new(),
            last_patrol_at: None,
            quiet_hours_active: false,
            tracked_sessions: 0,
            nudged_count: 0,
            archived_count: 0,
            last_quota_state: default_quota_state(),
            hourly_activity: [0; 24],
            pending_completions: 0,
            active_stuck_probes: 0,
            archived_emitted: 0,
            last_quota_failure_count: 0,
            last_quota_warned_at_ms: None,
            hygiene_reaped_count: 0,
        }
    }
}

fn default_workers_status_schema() -> u32 {
    WORKERS_STATUS_SCHEMA
}

/// One active warm Plane B Slack channel worker in [`WorkersStatusSnapshot`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkerPoolEntry {
    pub channel_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel_name: Option<String>,
    #[serde(default)]
    pub busy: bool,
    #[serde(default)]
    pub remaining_secs: u64,
    #[serde(default)]
    pub last_active_at: String,
    /// Unix ms when this warm worker process/session was spawned (used to detect
    /// Plane B worker reap/respawn epochs for thread backfill dedup).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at_ms: Option<i64>,
}

/// Daemon-persisted warm channel worker pool snapshot stored at
/// `<state>/daemon/workers-status.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkersStatusSnapshot {
    #[serde(default = "default_workers_status_schema")]
    pub schema: u32,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default)]
    pub workers: Vec<WorkerPoolEntry>,
}

impl WorkersStatusSnapshot {
    /// Returns a copy with volatile heartbeat timestamps cleared and `remaining_secs`
    /// quantized to display minutes for semantic change detection.
    pub fn semantic_key(&self) -> Self {
        let mut copy = self.clone();
        copy.updated_at.clear();
        for w in &mut copy.workers {
            w.remaining_secs = w.remaining_secs.div_ceil(60);
        }
        copy
    }
}

impl Default for WorkersStatusSnapshot {
    fn default() -> Self {
        Self {
            schema: WORKERS_STATUS_SCHEMA,
            updated_at: String::new(),
            workers: Vec::new(),
        }
    }
}

/// Deterministic 0-Token Rust patrol state machine evaluating all 4 background rules.
#[derive(Debug, Default)]
pub struct PatrolEngine {
    config: PatrolConfig,
    was_in_turn: HashMap<String, bool>,
    completion_candidates: HashMap<String, CompletionCandidate>,
    last_observed_finish_event_ms: HashMap<String, i64>,
    stuck_probes: HashMap<String, StuckProbeState>,
    quota_probe: QuotaProbeState,
    archived_emitted: HashSet<String>,
    last_patrol_at_ms: Option<i64>,
    last_tracked_sessions: usize,
}

impl PatrolEngine {
    pub fn new(config: PatrolConfig) -> Self {
        Self {
            config,
            ..Self::default()
        }
    }

    pub fn config(&self) -> &PatrolConfig {
        &self.config
    }

    pub fn status_snapshot(&self) -> PatrolStatusSnapshot {
        let last_quota_state =
            if self.quota_probe.last_failure_count >= self.config.quota_failure_threshold.max(1) {
                "warning".to_string()
            } else if self.quota_probe.last_failure_count > 0 {
                "degraded".to_string()
            } else {
                "ok".to_string()
            };
        PatrolStatusSnapshot {
            schema: PATROL_STATUS_SCHEMA,
            updated_at: String::new(),
            last_patrol_at: self.last_patrol_at_ms.map(crate::slot::rfc3339),
            quiet_hours_active: false,
            tracked_sessions: self.last_tracked_sessions,
            nudged_count: 0,
            archived_count: self.archived_emitted.len() as u64,
            last_quota_state,
            hourly_activity: [0; 24],
            pending_completions: self.completion_candidates.len(),
            active_stuck_probes: self.stuck_probes.len(),
            archived_emitted: self.archived_emitted.len(),
            last_quota_failure_count: self.quota_probe.last_failure_count,
            last_quota_warned_at_ms: self.quota_probe.last_warned_at_ms,
            hygiene_reaped_count: 0,
        }
    }

    /// Evaluate all 4 deterministic 0-Token patrol rules at `now_ms`.
    pub fn evaluate(
        &mut self,
        now_ms: i64,
        sessions: &[SessionSnapshot],
        recent_quota_failures: &[QuotaFailureSample],
    ) -> Vec<PatrolAction> {
        self.last_patrol_at_ms = Some(now_ms);
        self.last_tracked_sessions = sessions.len();
        let mut actions = Vec::new();
        let active_ids: HashSet<&str> = sessions.iter().map(|s| s.slot_id.as_str()).collect();

        // Prune state for sessions no longer present in the caller's snapshot.
        self.was_in_turn
            .retain(|id, _| active_ids.contains(id.as_str()));
        self.completion_candidates
            .retain(|id, _| active_ids.contains(id.as_str()));
        self.last_observed_finish_event_ms
            .retain(|id, _| active_ids.contains(id.as_str()));
        self.stuck_probes
            .retain(|id, _| active_ids.contains(id.as_str()));
        self.archived_emitted
            .retain(|id| active_ids.contains(id.as_str()));

        for session in sessions {
            self.eval_completion(now_ms, session, &mut actions);
            self.eval_stuck(now_ms, session, &mut actions);
            self.eval_idle_archive(now_ms, session, &mut actions);
        }

        self.eval_quota(now_ms, recent_quota_failures, &mut actions);
        actions
    }

    fn eval_completion(
        &mut self,
        now_ms: i64,
        session: &SessionSnapshot,
        actions: &mut Vec<PatrolAction>,
    ) {
        if !session.running {
            self.was_in_turn.remove(&session.slot_id);
            self.completion_candidates.remove(&session.slot_id);
            return;
        }

        let prev_in_turn = self
            .was_in_turn
            .get(&session.slot_id)
            .copied()
            .unwrap_or(false);
        let fresh_finish_event_ms = session.recent_turn_finished_at_ms.filter(|&ev_ms| {
            self.last_observed_finish_event_ms
                .get(&session.slot_id)
                .is_none_or(|&last| ev_ms > last)
        });
        if let Some(ev_ms) = fresh_finish_event_ms {
            self.last_observed_finish_event_ms
                .insert(session.slot_id.clone(), ev_ms);
        }

        if session.in_turn {
            self.completion_candidates.remove(&session.slot_id);
            self.was_in_turn.insert(session.slot_id.clone(), true);
            return;
        }

        // Subagent false-idle filter: a parent pausing for a running subagent or
        // waiting on an open ask is NOT a completed turn. Preserve `was_in_turn`
        // (and latch `true` if a fast finish event arrived during the pause) so
        // completion detection resumes cleanly once the subagent/ask clears.
        if session.has_active_subagent || session.has_open_ask {
            self.completion_candidates.remove(&session.slot_id);
            self.was_in_turn.insert(
                session.slot_id.clone(),
                prev_in_turn || fresh_finish_event_ms.is_some(),
            );
            return;
        }

        let existing_ready = self
            .completion_candidates
            .get_mut(&session.slot_id)
            .map(|cand| {
                if fresh_finish_event_ms.is_some_and(|ev_ms| ev_ms > cand.idle_since_ms)
                    || session.transcript_bytes != cand.transcript_bytes
                {
                    // Another turn finished or transcript advanced within the 5s window:
                    // restart stability timer.
                    cand.idle_since_ms = now_ms;
                    cand.transcript_bytes = session.transcript_bytes;
                    cand.name = session.name.clone();
                    false
                } else {
                    now_ms.saturating_sub(cand.idle_since_ms) >= self.config.completion_debounce_ms
                }
            });
        if let Some(ready) = existing_ready {
            if ready {
                let done = self.completion_candidates.remove(&session.slot_id);
                self.was_in_turn.insert(session.slot_id.clone(), false);
                if let Some(done) = done {
                    actions.push(PatrolAction::SessionCompleted {
                        slot_id: done.slot_id,
                        name: session.name.clone(),
                        completed_at_ms: now_ms,
                    });
                }
            }
            return;
        }

        if prev_in_turn || fresh_finish_event_ms.is_some() {
            if self.config.completion_debounce_ms <= 0 {
                self.was_in_turn.insert(session.slot_id.clone(), false);
                actions.push(PatrolAction::SessionCompleted {
                    slot_id: session.slot_id.clone(),
                    name: session.name.clone(),
                    completed_at_ms: now_ms,
                });
            } else {
                self.completion_candidates.insert(
                    session.slot_id.clone(),
                    CompletionCandidate {
                        slot_id: session.slot_id.clone(),
                        name: session.name.clone(),
                        idle_since_ms: now_ms,
                        transcript_bytes: session.transcript_bytes,
                    },
                );
            }
        } else {
            self.was_in_turn.insert(session.slot_id.clone(), false);
        }
    }

    fn eval_stuck(
        &mut self,
        now_ms: i64,
        session: &SessionSnapshot,
        actions: &mut Vec<PatrolAction>,
    ) {
        if !session.running || !session.in_turn || session.has_open_ask {
            self.stuck_probes.remove(&session.slot_id);
            return;
        }
        let Some(pane_tail) = session.pane_tail_redacted.as_deref() else {
            // Non-tmux session or capture failed: never hash an empty placeholder.
            self.stuck_probes.remove(&session.slot_id);
            return;
        };

        let hash = sha256_hex(pane_tail.as_bytes());
        let captured_at_ms = session.pane_captured_at_ms.unwrap_or(now_ms);
        match self.stuck_probes.get_mut(&session.slot_id) {
            None => {
                // Round 1: capture baseline hash & transcript size; NEVER alert on first sample.
                self.stuck_probes.insert(
                    session.slot_id.clone(),
                    StuckProbeState {
                        round1_hash: hash,
                        round1_transcript_bytes: session.transcript_bytes,
                        round1_at_ms: now_ms,
                        round1_captured_at_ms: captured_at_ms,
                        last_alerted_at_ms: None,
                        last_alerted_captured_at_ms: None,
                        alert_count: 0,
                    },
                );
            }
            Some(probe) => {
                if probe.round1_hash != hash
                    || probe.round1_transcript_bytes != session.transcript_bytes
                {
                    // Progress observed: reset to a fresh Round 1.
                    probe.round1_hash = hash;
                    probe.round1_transcript_bytes = session.transcript_bytes;
                    probe.round1_at_ms = now_ms;
                    probe.round1_captured_at_ms = captured_at_ms;
                    probe.last_alerted_at_ms = None;
                    probe.last_alerted_captured_at_ms = None;
                    probe.alert_count = 0;
                    return;
                }

                // Round 2: both SHA-256 and transcript bytes stayed identical across >= 5m,
                // backed by a genuinely fresh pane capture (never a stale cached snapshot).
                if now_ms.saturating_sub(probe.round1_at_ms) < self.config.stuck_check_interval_ms {
                    return;
                }
                if probe.alert_count >= MAX_STUCK_ALERTS_PER_EPISODE {
                    return;
                }
                if captured_at_ms <= probe.round1_captured_at_ms
                    || probe
                        .last_alerted_captured_at_ms
                        .is_some_and(|last_cap| captured_at_ms <= last_cap)
                {
                    return;
                }
                let in_cooldown = probe.last_alerted_at_ms.is_some_and(|last| {
                    now_ms.saturating_sub(last) < self.config.stuck_alert_cooldown_ms
                        || captured_at_ms.saturating_sub(last) < self.config.stuck_alert_cooldown_ms
                });
                if !in_cooldown {
                    probe.last_alerted_at_ms = Some(now_ms);
                    probe.last_alerted_captured_at_ms = Some(captured_at_ms);
                    probe.alert_count = probe.alert_count.saturating_add(1);
                    actions.push(PatrolAction::SessionStuck {
                        slot_id: session.slot_id.clone(),
                        name: session.name.clone(),
                        fingerprint_sha256: hash,
                        stuck_since_ms: probe.round1_at_ms,
                    });
                }
            }
        }
    }

    fn eval_quota(
        &mut self,
        now_ms: i64,
        recent_quota_failures: &[QuotaFailureSample],
        actions: &mut Vec<PatrolAction>,
    ) {
        let window_ms = self.config.quota_probe_window_ms.max(0);
        let in_window: Vec<&QuotaFailureSample> = recent_quota_failures
            .iter()
            .filter(|f| f.at_ms <= now_ms && now_ms.saturating_sub(f.at_ms) <= window_ms)
            .collect();

        let failure_count = in_window.len();
        self.quota_probe.last_failure_count = failure_count;
        if failure_count == 0 {
            return;
        }

        let has_explicit_quota = in_window
            .iter()
            .any(|f| f.status == Some(429) || f.is_quota_or_unavailable);
        let threshold_reached =
            failure_count >= self.config.quota_failure_threshold.max(1) || has_explicit_quota;
        if !threshold_reached {
            return;
        }

        let in_cooldown = self.quota_probe.last_warned_at_ms.is_some_and(|last| {
            now_ms.saturating_sub(last) < self.config.quota_warning_cooldown_ms
        });
        if in_cooldown {
            return;
        }

        let latest = in_window.iter().copied().max_by_key(|f| f.at_ms);
        self.quota_probe.last_warned_at_ms = Some(now_ms);
        actions.push(PatrolAction::QuotaWarning {
            failure_count,
            latest_status: latest.and_then(|f| f.status),
            latest_model: latest.and_then(|f| f.model.clone()),
            window_secs: (window_ms / 1_000) as u64,
        });
    }

    fn eval_idle_archive(
        &mut self,
        now_ms: i64,
        session: &SessionSnapshot,
        actions: &mut Vec<PatrolAction>,
    ) {
        if !self.config.idle_archive.enabled || self.config.idle_archive.idle_after_secs <= 0 {
            return;
        }
        if session.running
            || !session.archivable_closed
            || session.in_turn
            || session.has_open_ask
            || session.has_active_subagent
        {
            self.archived_emitted.remove(&session.slot_id);
            return;
        }
        let threshold_ms = self
            .config
            .idle_archive
            .idle_after_secs
            .saturating_mul(1_000);
        let idle_ms = now_ms.saturating_sub(session.last_activity_ms);
        if idle_ms >= threshold_ms && self.archived_emitted.insert(session.slot_id.clone()) {
            actions.push(PatrolAction::ArchiveIdle {
                slot_id: session.slot_id.clone(),
                name: session.name.clone(),
                idle_secs: (idle_ms / 1_000) as u64,
            });
        }
    }
}

// ---------------------------------------------------------------- 0-Token Session Hygiene Engine

/// Default idle threshold before reaping an ephemeral dated/one-shot running session (24 hours).
pub const HYGIENE_EPHEMERAL_IDLE_REAP_SECS: i64 = 24 * 3600;
/// Default idle threshold before archiving a stale interrupted non-Moss session (72 hours).
pub const HYGIENE_INTERRUPTED_ARCHIVE_AFTER_SECS: i64 = 72 * 3600;
/// Default idle threshold before archiving a stale closed non-Moss session (2 hours).
pub const HYGIENE_CLOSED_ARCHIVE_AFTER_SECS: i64 = 2 * 3600;
/// Default idle threshold before flagging an idle running child session as abandoned (48 hours).
pub const HYGIENE_ABANDONED_CHILD_IDLE_SECS: i64 = 48 * 3600;
/// Default idle threshold before archiving a non-running Moss slot when no live Moss exists (24 hours).
pub const HYGIENE_SUPERSEDED_MOSS_IDLE_SECS: i64 = 24 * 3600;
/// Default cooldown between lifecycle nudges sent to the same parent session (24 hours).
pub const HYGIENE_PARENT_NUDGE_COOLDOWN_MS: i64 = 24 * 3600 * 1000;

/// Return `true` when `name` matches an ephemeral, scheduled, or dated-run session name:
/// - Contains an 8-digit calendar date `20\d{2}(0[1-9]|1[0-2])(0[1-9]|[12]\d|3[01])`
///   bounded by start/end or a non-ASCII-alphanumeric separator (`-`, `_`, `.`, `/`, space).
/// - Or contains an ISO date `20\d{2}-(0[1-9]|1[0-2])-(0[1-9]|[12]\d|3[01])`
///   bounded by start/end or a non-ASCII-alphanumeric separator.
/// - Or contains case-insensitive token markers: `-daily-job`, `_daily_job`,
///   `-ephemeral-`, `_ephemeral_`, `-oneshot-`, `-one-shot-` (including trailing
///   `-daily-job` / `_daily_job`).
pub fn is_ephemeral_run_name(name: &str) -> bool {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return false;
    }

    let bytes = trimmed.as_bytes();
    if bytes.len() >= 8 {
        for i in 0..=bytes.len() - 8 {
            if is_valid_20xx_ymd(&bytes[i..i + 4], &bytes[i + 4..i + 6], &bytes[i + 6..i + 8]) {
                let left_ok = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
                let right_ok = i + 8 == bytes.len() || !bytes[i + 8].is_ascii_alphanumeric();
                if left_ok && right_ok {
                    return true;
                }
            }
        }
    }

    if bytes.len() >= 10 {
        for i in 0..=bytes.len() - 10 {
            if bytes[i + 4] == b'-'
                && bytes[i + 7] == b'-'
                && is_valid_20xx_ymd(
                    &bytes[i..i + 4],
                    &bytes[i + 5..i + 7],
                    &bytes[i + 8..i + 10],
                )
            {
                let left_ok = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
                let right_ok = i + 10 == bytes.len() || !bytes[i + 10].is_ascii_alphanumeric();
                if left_ok && right_ok {
                    return true;
                }
            }
        }
    }

    let lower = trimmed.to_ascii_lowercase();
    const EPHEMERAL_MARKERS: &[&str] = &[
        "-daily-job",
        "_daily_job",
        "-ephemeral-",
        "_ephemeral_",
        "-oneshot-",
        "-one-shot-",
    ];
    EPHEMERAL_MARKERS.iter().any(|m| lower.contains(m))
}

fn is_valid_20xx_ymd(y: &[u8], m: &[u8], d: &[u8]) -> bool {
    if y.len() != 4 || m.len() != 2 || d.len() != 2 {
        return false;
    }
    if y[0] != b'2' || y[1] != b'0' || !y[2].is_ascii_digit() || !y[3].is_ascii_digit() {
        return false;
    }
    if !m[0].is_ascii_digit()
        || !m[1].is_ascii_digit()
        || !d[0].is_ascii_digit()
        || !d[1].is_ascii_digit()
    {
        return false;
    }
    let month = (m[0] - b'0') * 10 + (m[1] - b'0');
    let day = (d[0] - b'0') * 10 + (d[1] - b'0');
    (1..=12).contains(&month) && (1..=31).contains(&day)
}

/// Clock-injectable policy thresholds for [`SessionHygieneEngine`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionHygieneConfig {
    pub enabled: bool,
    pub ephemeral_idle_reap_secs: i64,
    pub interrupted_archive_after_secs: i64,
    pub closed_archive_after_secs: i64,
    pub abandoned_child_idle_secs: i64,
    pub superseded_moss_idle_secs: i64,
    pub parent_nudge_cooldown_ms: i64,
}

impl Default for SessionHygieneConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            ephemeral_idle_reap_secs: HYGIENE_EPHEMERAL_IDLE_REAP_SECS,
            interrupted_archive_after_secs: HYGIENE_INTERRUPTED_ARCHIVE_AFTER_SECS,
            closed_archive_after_secs: HYGIENE_CLOSED_ARCHIVE_AFTER_SECS,
            abandoned_child_idle_secs: HYGIENE_ABANDONED_CHILD_IDLE_SECS,
            superseded_moss_idle_secs: HYGIENE_SUPERSEDED_MOSS_IDLE_SECS,
            parent_nudge_cooldown_ms: HYGIENE_PARENT_NUDGE_COOLDOWN_MS,
        }
    }
}

/// Effective lifecycle status of a slot fed into [`SessionHygieneEngine`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HygieneSlotStatus {
    Running,
    Interrupted,
    Closed,
}

/// Read-only point-in-time snapshot of one registry slot for [`SessionHygieneEngine`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HygieneSlotInput {
    pub slot_id: String,
    pub name: String,
    pub status: HygieneSlotStatus,
    pub is_moss: bool,
    pub is_archived: bool,
    pub busy: bool,
    pub has_open_ask: bool,
    pub has_attention: bool,
    pub has_active_subagent: bool,
    pub has_active_scheduled_task: bool,
    pub is_attached: bool,
    pub is_watchdog_holder: bool,
    pub last_active_ms: i64,
    pub parent_slot_id: Option<String>,
}

/// Summary of one leaked or cleaned-up subordinate session reported to its parent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeakedChildSummary {
    pub slot_id: String,
    pub name: String,
    pub idle_secs: u64,
    /// `"reaped_ephemeral"`, `"archived_interrupted"`, or `"abandoned_idle"`.
    pub kind: String,
}

/// Deterministic action emitted by [`SessionHygieneEngine::evaluate`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HygieneAction {
    ArchiveSupersededMoss {
        slot_id: String,
    },
    ArchiveStaleClosed {
        slot_id: String,
        name: String,
        idle_secs: u64,
    },
    ArchiveStaleInterrupted {
        slot_id: String,
        name: String,
        idle_secs: u64,
    },
    ReapExpiredEphemeral {
        slot_id: String,
        name: String,
        idle_secs: u64,
        parent_slot_id: Option<String>,
    },
    ParentLifecycleNudge {
        parent_slot_id: String,
        leaked_children: Vec<LeakedChildSummary>,
    },
}

/// Pure, clock-injected, 0-Token session hygiene state machine.
#[derive(Debug, Default)]
pub struct SessionHygieneEngine {
    config: SessionHygieneConfig,
    emitted_archive: HashSet<String>,
    emitted_reap: HashSet<String>,
    last_parent_nudge_ms: HashMap<String, i64>,
}

impl SessionHygieneEngine {
    pub fn new(config: SessionHygieneConfig) -> Self {
        Self {
            config,
            ..Self::default()
        }
    }

    pub fn config(&self) -> &SessionHygieneConfig {
        &self.config
    }

    /// Evaluate all deterministic 0-Token session hygiene rules at `now_ms`.
    pub fn evaluate(&mut self, now_ms: i64, slots: &[HygieneSlotInput]) -> Vec<HygieneAction> {
        if !self.config.enabled {
            return Vec::new();
        }

        let non_archived_ids: HashSet<&str> = slots
            .iter()
            .filter(|s| !s.is_archived)
            .map(|s| s.slot_id.as_str())
            .collect();
        self.emitted_archive
            .retain(|id| non_archived_ids.contains(id.as_str()));
        self.emitted_reap
            .retain(|id| non_archived_ids.contains(id.as_str()));

        let has_running_moss = slots
            .iter()
            .any(|s| s.is_moss && !s.is_archived && s.status == HygieneSlotStatus::Running);

        let mut live_slot_ids: HashSet<&str> = slots
            .iter()
            .filter(|s| !s.is_archived && s.status == HygieneSlotStatus::Running)
            .map(|s| s.slot_id.as_str())
            .collect();
        if has_running_moss {
            live_slot_ids.insert("moss");
        }

        let mut actions = Vec::new();
        let mut leaked_by_parent: BTreeMap<String, Vec<LeakedChildSummary>> = BTreeMap::new();

        for s in slots.iter().filter(|s| !s.is_archived) {
            let idle_ms = now_ms.saturating_sub(s.last_active_ms).max(0);
            let idle_secs = (idle_ms / 1_000) as u64;
            let parent_id = s
                .parent_slot_id
                .as_deref()
                .map(str::trim)
                .filter(|p| !p.is_empty() && *p != s.slot_id);

            if s.is_moss {
                if s.status == HygieneSlotStatus::Running {
                    self.emitted_archive.remove(&s.slot_id);
                    continue;
                }
                let idle_exceeded = self.config.superseded_moss_idle_secs > 0
                    && idle_ms >= self.config.superseded_moss_idle_secs.saturating_mul(1_000);
                if (has_running_moss || idle_exceeded)
                    && self.emitted_archive.insert(s.slot_id.clone())
                {
                    actions.push(HygieneAction::ArchiveSupersededMoss {
                        slot_id: s.slot_id.clone(),
                    });
                }
                continue;
            }

            match s.status {
                HygieneSlotStatus::Closed => {
                    self.emitted_reap.remove(&s.slot_id);
                    let eligible = !s.busy
                        && !s.has_open_ask
                        && !s.has_active_subagent
                        && self.config.closed_archive_after_secs > 0
                        && idle_ms >= self.config.closed_archive_after_secs.saturating_mul(1_000);
                    if eligible {
                        if self.emitted_archive.insert(s.slot_id.clone()) {
                            actions.push(HygieneAction::ArchiveStaleClosed {
                                slot_id: s.slot_id.clone(),
                                name: s.name.clone(),
                                idle_secs,
                            });
                        }
                    } else {
                        self.emitted_archive.remove(&s.slot_id);
                    }
                }
                HygieneSlotStatus::Interrupted => {
                    self.emitted_reap.remove(&s.slot_id);
                    let eligible = !s.has_open_ask
                        && self.config.interrupted_archive_after_secs > 0
                        && idle_ms
                            >= self
                                .config
                                .interrupted_archive_after_secs
                                .saturating_mul(1_000);
                    if eligible {
                        if self.emitted_archive.insert(s.slot_id.clone()) {
                            actions.push(HygieneAction::ArchiveStaleInterrupted {
                                slot_id: s.slot_id.clone(),
                                name: s.name.clone(),
                                idle_secs,
                            });
                            if let Some(parent) = parent_id {
                                leaked_by_parent
                                    .entry(parent.to_string())
                                    .or_default()
                                    .push(LeakedChildSummary {
                                        slot_id: s.slot_id.clone(),
                                        name: s.name.clone(),
                                        idle_secs,
                                        kind: "archived_interrupted".to_string(),
                                    });
                            }
                        }
                    } else {
                        self.emitted_archive.remove(&s.slot_id);
                    }
                }
                HygieneSlotStatus::Running => {
                    self.emitted_archive.remove(&s.slot_id);
                    let protected = s.busy
                        || s.has_open_ask
                        || s.has_attention
                        || s.has_active_subagent
                        || s.has_active_scheduled_task
                        || s.is_attached
                        || s.is_watchdog_holder;
                    if protected {
                        self.emitted_reap.remove(&s.slot_id);
                        continue;
                    }
                    let ephemeral_due = is_ephemeral_run_name(&s.name)
                        && self.config.ephemeral_idle_reap_secs > 0
                        && idle_ms >= self.config.ephemeral_idle_reap_secs.saturating_mul(1_000);
                    if ephemeral_due {
                        if self.emitted_reap.insert(s.slot_id.clone()) {
                            actions.push(HygieneAction::ReapExpiredEphemeral {
                                slot_id: s.slot_id.clone(),
                                name: s.name.clone(),
                                idle_secs,
                                parent_slot_id: s.parent_slot_id.clone(),
                            });
                            if let Some(parent) = parent_id {
                                leaked_by_parent
                                    .entry(parent.to_string())
                                    .or_default()
                                    .push(LeakedChildSummary {
                                        slot_id: s.slot_id.clone(),
                                        name: s.name.clone(),
                                        idle_secs,
                                        kind: "reaped_ephemeral".to_string(),
                                    });
                            }
                        }
                    } else {
                        self.emitted_reap.remove(&s.slot_id);
                        let abandoned_due = parent_id.is_some()
                            && self.config.abandoned_child_idle_secs > 0
                            && idle_ms
                                >= self.config.abandoned_child_idle_secs.saturating_mul(1_000);
                        if abandoned_due {
                            if let Some(parent) = parent_id {
                                leaked_by_parent
                                    .entry(parent.to_string())
                                    .or_default()
                                    .push(LeakedChildSummary {
                                        slot_id: s.slot_id.clone(),
                                        name: s.name.clone(),
                                        idle_secs,
                                        kind: "abandoned_idle".to_string(),
                                    });
                            }
                        }
                    }
                }
            }
        }

        for (parent_slot_id, leaked_children) in leaked_by_parent {
            if leaked_children.is_empty() {
                continue;
            }
            if parent_slot_id != "moss" && !live_slot_ids.contains(parent_slot_id.as_str()) {
                continue;
            }
            let in_cooldown = self
                .last_parent_nudge_ms
                .get(&parent_slot_id)
                .is_some_and(|&last| {
                    now_ms.saturating_sub(last) < self.config.parent_nudge_cooldown_ms
                });
            if in_cooldown {
                continue;
            }
            self.last_parent_nudge_ms
                .insert(parent_slot_id.clone(), now_ms);
            actions.push(HygieneAction::ParentLifecycleNudge {
                parent_slot_id,
                leaked_children,
            });
        }

        actions
    }
}

// ---------------------------------------------------------------- Pure-Rust 5-Field Cron

/// Wall-clock local date/time fields used for deterministic [`CronSchedule`] evaluation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CronDateTime {
    /// `0..=59`
    pub minute: u8,
    /// `0..=23`
    pub hour: u8,
    /// Day of month `1..=31`
    pub dom: u8,
    /// Month `1..=12`
    pub month: u8,
    /// Day of week `0..=6` (`0` = Sunday, `6` = Saturday)
    pub dow: u8,
}

impl CronDateTime {
    /// Convert a [`time::OffsetDateTime`] into [`CronDateTime`].
    pub fn from_offset_datetime(dt: time::OffsetDateTime) -> Self {
        Self {
            minute: dt.minute(),
            hour: dt.hour(),
            dom: dt.day(),
            month: u8::from(dt.month()),
            dow: dt.weekday().number_days_from_sunday(),
        }
    }

    /// Convert a Unix millisecond timestamp into local wall-clock [`CronDateTime`]
    /// using `libc::localtime_r`.
    pub fn from_local_unix_ms(unix_ms: i64) -> Self {
        let secs = unix_ms.div_euclid(1_000) as libc::time_t;
        // SAFETY: `localtime_r` initializes `tm` via a valid stack out-pointer.
        let tm = unsafe {
            let mut tm: libc::tm = std::mem::zeroed();
            libc::localtime_r(&secs, &mut tm);
            tm
        };
        Self {
            minute: tm.tm_min.clamp(0, 59) as u8,
            hour: tm.tm_hour.clamp(0, 23) as u8,
            dom: tm.tm_mday.clamp(1, 31) as u8,
            month: (tm.tm_mon + 1).clamp(1, 12) as u8,
            dow: tm.tm_wday.clamp(0, 6) as u8,
        }
    }

    /// Convert a minute epoch slot (`floor(unix_ms / 60_000)`) into local wall-clock [`CronDateTime`].
    pub fn from_local_minute_slot(slot: i64) -> Self {
        Self::from_local_unix_ms(slot.saturating_mul(60_000))
    }

    /// Step backward by `delta_minutes` (up to 1,440 minutes) on synthetic [`CronDateTime`] values.
    fn sub_minutes(self, delta_minutes: u32) -> Self {
        let total_mins = i32::from(self.hour) * 60 + i32::from(self.minute);
        let shifted = total_mins - (delta_minutes as i32);
        if shifted >= 0 {
            return Self {
                minute: (shifted % 60) as u8,
                hour: (shifted / 60) as u8,
                ..self
            };
        }
        let days_back = ((-shifted - 1) / 1_440) + 1;
        let day_mins = shifted + days_back * 1_440;
        let dow = ((i32::from(self.dow) - (days_back % 7) + 7) % 7) as u8;
        let mut dom = i32::from(self.dom) - days_back;
        let mut month = self.month;
        while dom < 1 {
            month = if month == 1 { 12 } else { month - 1 };
            dom += i32::from(days_in_month_non_leap(month));
        }
        Self {
            minute: (day_mins % 60) as u8,
            hour: (day_mins / 60) as u8,
            dom: dom.clamp(1, 31) as u8,
            month,
            dow,
        }
    }
}

fn days_in_month_non_leap(month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => 28,
        _ => 31,
    }
}

/// Canonical per-minute epoch slot (`floor(now_ms / 60_000)`) for exact once-per-minute Cron dedup.
pub fn minute_slot(now_ms: i64) -> i64 {
    now_ms.div_euclid(60_000)
}

/// Parse an RFC 3339 timestamp string into Unix milliseconds.
pub fn parse_rfc3339_ms(raw: &str) -> Option<i64> {
    let dt =
        time::OffsetDateTime::parse(raw.trim(), &time::format_description::well_known::Rfc3339)
            .ok()?;
    i64::try_from(dt.unix_timestamp_nanos() / 1_000_000).ok()
}

/// Pure-Rust 5-field Cron schedule matcher (`minute hour dom month dow`).
///
/// Supports `*`, `*/n`, `a`, `a-b`, `a-b/n`, `a/n`, and comma-separated lists
/// across `minute (0-59)`, `hour (0-23)`, `dom (1-31)`, `month (1-12)`, and
/// `dow (0-6, 7 == 0)`. Follows standard POSIX semantics when both `dom` and
/// `dow` are restricted (OR match).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CronSchedule {
    minutes: u64,
    hours: u32,
    days_of_month: u32,
    months: u16,
    days_of_week: u8,
    dom_wildcard: bool,
    dow_wildcard: bool,
}

impl CronSchedule {
    /// Parse a 5-field Cron expression (`minute hour dom month dow`).
    pub fn parse(expr: &str) -> Result<Self> {
        let trimmed = expr.trim();
        if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
            bail!("cron schedule cannot be empty or contain control characters");
        }
        let fields: Vec<&str> = trimmed.split_whitespace().collect();
        if fields.len() != 5 {
            bail!(
                "cron schedule `{trimmed}` must have exactly 5 fields (`minute hour dom month dow`), got {}",
                fields.len()
            );
        }

        let minutes = parse_cron_field(fields[0], 0, 59, false)
            .with_context(|| format!("invalid cron minute field `{}`", fields[0]))?;
        let hours = parse_cron_field(fields[1], 0, 23, false)
            .with_context(|| format!("invalid cron hour field `{}`", fields[1]))?
            as u32;
        let days_of_month = parse_cron_field(fields[2], 1, 31, false)
            .with_context(|| format!("invalid cron day-of-month field `{}`", fields[2]))?
            as u32;
        let months = parse_cron_field(fields[3], 1, 12, false)
            .with_context(|| format!("invalid cron month field `{}`", fields[3]))?
            as u16;
        let days_of_week = parse_cron_field(fields[4], 0, 6, true)
            .with_context(|| format!("invalid cron day-of-week field `{}`", fields[4]))?
            as u8;

        Ok(Self {
            minutes,
            hours,
            days_of_month,
            months,
            days_of_week,
            dom_wildcard: matches!(fields[2], "*" | "*/1"),
            dow_wildcard: matches!(fields[4], "*" | "*/1"),
        })
    }

    /// Return `true` when `(minute, hour, dom, month, dow)` matches this schedule.
    /// `dow` accepts `0..=6` (Sunday = 0) or `7` (also Sunday).
    pub fn matches(&self, minute: u8, hour: u8, dom: u8, month: u8, dow: u8) -> bool {
        if minute > 59
            || hour > 23
            || !(1..=31).contains(&dom)
            || !(1..=12).contains(&month)
            || dow > 7
        {
            return false;
        }
        let norm_dow = if dow == 7 { 0 } else { dow };
        let min_ok = (self.minutes & (1u64 << minute)) != 0;
        let hour_ok = (self.hours & (1u32 << hour)) != 0;
        let month_ok = (self.months & (1u16 << month)) != 0;
        if !(min_ok && hour_ok && month_ok) {
            return false;
        }

        let dom_match = (self.days_of_month & (1u32 << dom)) != 0;
        let dow_match = (self.days_of_week & (1u8 << norm_dow)) != 0;
        match (self.dom_wildcard, self.dow_wildcard) {
            (true, true) => true,
            (true, false) => dow_match,
            (false, true) => dom_match,
            (false, false) => dom_match || dow_match,
        }
    }

    /// Return `true` when `dt` matches this schedule.
    pub fn matches_datetime(&self, dt: CronDateTime) -> bool {
        self.matches(dt.minute, dt.hour, dt.dom, dt.month, dt.dow)
    }
}

/// Compute the next `count` local-wall-clock fire times (Unix milliseconds) for
/// `schedule` strictly after `from_ms` (aligned to full minute boundaries),
/// searching up to 366 days ahead.
pub fn next_fire_times(schedule: &CronSchedule, from_ms: i64, count: usize) -> Vec<i64> {
    if count == 0 {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(count);
    let mut ts = (from_ms.div_euclid(60_000).saturating_add(1)).saturating_mul(60_000);
    let max_ts = ts.saturating_add(366 * 24 * 60 * 60_000);
    while ts <= max_ts && out.len() < count {
        let dt = CronDateTime::from_local_unix_ms(ts);
        if schedule.matches_datetime(dt) {
            out.push(ts);
            ts = ts.saturating_add(60_000);
            continue;
        }
        // Fast-forward when hour/month/day do not match to keep search sub-millisecond.
        if (schedule.months & (1u16 << dt.month)) == 0 {
            ts = ts.saturating_add(24 * 60 * 60_000);
            ts = ts.saturating_sub(i64::from(dt.hour) * 3_600_000 + i64::from(dt.minute) * 60_000);
            continue;
        }
        let dom_match = (schedule.days_of_month & (1u32 << dt.dom)) != 0;
        let dow_match = (schedule.days_of_week & (1u8 << dt.dow)) != 0;
        let day_ok = match (schedule.dom_wildcard, schedule.dow_wildcard) {
            (true, true) => true,
            (true, false) => dow_match,
            (false, true) => dom_match,
            (false, false) => dom_match || dow_match,
        };
        if !day_ok {
            let mins_left_today = (24 - i64::from(dt.hour)) * 60 - i64::from(dt.minute);
            ts = ts.saturating_add(mins_left_today.max(1) * 60_000);
            continue;
        }
        if (schedule.hours & (1u32 << dt.hour)) == 0 {
            let mins_left_hour = 60 - i64::from(dt.minute);
            ts = ts.saturating_add(mins_left_hour.max(1) * 60_000);
            continue;
        }
        ts = ts.saturating_add(60_000);
    }
    out
}

fn parse_cron_field(field: &str, min: u8, max: u8, is_dow: bool) -> Result<u64> {
    if field.is_empty() {
        bail!("empty cron field");
    }
    let mut mask = 0u64;
    let raw_max = if is_dow { 7 } else { max };

    for part in field.split(',') {
        if part.is_empty() {
            bail!("empty list item in `{field}`");
        }
        let mut slash_iter = part.split('/');
        let base = slash_iter.next().unwrap_or("");
        let step_opt = slash_iter.next();
        if slash_iter.next().is_some() {
            bail!("multiple `/` in `{part}`");
        }
        let step: u8 = match step_opt {
            Some(s) => {
                let parsed = parse_cron_u8(s)?;
                if parsed == 0 {
                    bail!("step cannot be 0 in `{part}`");
                }
                parsed
            }
            None => 1,
        };

        let (start, end) = if base == "*" {
            (min, max)
        } else if let Some((a_str, b_str)) = base.split_once('-') {
            let a = parse_cron_bounded(a_str, min, raw_max)?;
            let b = parse_cron_bounded(b_str, min, raw_max)?;
            if a > b {
                bail!("range start `{a}` exceeds end `{b}` in `{part}`");
            }
            (a, b)
        } else {
            let v = parse_cron_bounded(base, min, raw_max)?;
            if step_opt.is_some() {
                let upper = if is_dow && v <= max { max } else { raw_max };
                (v, upper)
            } else {
                (v, v)
            }
        };

        let mut cur = start;
        while cur <= end {
            let bit = if is_dow && cur == 7 { 0 } else { cur };
            mask |= 1u64 << bit;
            match cur.checked_add(step) {
                Some(next) => cur = next,
                None => break,
            }
        }
    }

    if mask == 0 {
        bail!("cron field `{field}` matched no values");
    }
    Ok(mask)
}

fn parse_cron_u8(raw: &str) -> Result<u8> {
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
        bail!("expected non-negative integer, got `{raw}`");
    }
    raw.parse::<u8>()
        .with_context(|| format!("integer out of range: `{raw}`"))
}

fn parse_cron_bounded(raw: &str, min: u8, max: u8) -> Result<u8> {
    let v = parse_cron_u8(raw)?;
    if !(min..=max).contains(&v) {
        bail!("value `{v}` outside allowed range {min}..={max}");
    }
    Ok(v)
}

/// Trigger specification for a unified fleet [`CronJob`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CronTrigger {
    /// Standard 5-field POSIX recurring schedule.
    Recurring { schedule: String },
    /// One-shot delayed timer firing once at `now_ms >= run_at_ms`.
    Once {
        run_at_ms: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        completed_at_ms: Option<i64>,
    },
}

/// Delivery target for a unified fleet [`CronJob`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CronTarget {
    /// Deliver through Slack / Moss home channel (default when omitted).
    Slack {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        channel_id: Option<String>,
    },
    /// Deliver prompt directly to a session's Per-Slot inbox (`"moss"` or `<slot_id>`).
    Session { slot_id: String },
}

/// Execution mode for a scheduled [`CronJob`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum CronMode {
    /// Enqueue an isolated `KIND_CRON` LLM turn (zero prior chat pollution).
    Agent { prompt: String },
    /// Run a zero-token deterministic argv command directly (NO shell `-c` by default).
    NoAgent { command: Vec<String> },
}

/// Low-cost OS-native execution strategy for an agent-backed [`CronJob`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CronExecution {
    /// Default when `execution: None` on legacy `jobs.json` — preserves existing behavior.
    LegacySession,
    /// One-shot headless local CLI `-p` turn with `lightContext` and zero chat history.
    Isolated,
    /// 0-token `preflight_cmd` first; only escalates changed/failing output to an `Isolated` turn.
    TwoStage,
    /// Dedicated warm `moss-cron-worker` session that auto-resets clean every N runs.
    RollingWorker,
}

impl CronExecution {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::LegacySession => "legacy_session",
            Self::Isolated => "isolated",
            Self::TwoStage => "two_stage",
            Self::RollingWorker => "rolling_worker",
        }
    }
}

/// Outbound delivery routing for non-silent [`CronJob`] results.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CronDelivery {
    /// Default: deliver non-silent results via Slack.
    Slack,
    /// Append concise timestamped digest to `<moss_home>/brain/daily/YYYY-MM-DD.md`.
    Brain,
    /// Wake Moss OwnerMain only when non-silent.
    EscalateMoss,
}

impl CronDelivery {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Slack => "slack",
            Self::Brain => "brain",
            Self::EscalateMoss => "escalate_moss",
        }
    }
}

/// Routing policy when a [`CronJob`] execution fails or times out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CronFailureDelivery {
    /// Default: log locally only, never spam channels.
    Local,
    /// Notify Owner DM on failure.
    OwnerDm,
    /// Notify the job's target channel on failure.
    Channel,
}

impl CronFailureDelivery {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::OwnerDm => "owner_dm",
            Self::Channel => "channel",
        }
    }
}

/// Catch-up behavior when one or more scheduled recurring ticks were missed while asleep/offline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CronCatchUpPolicy {
    /// Default: skip missed ticks and wait for the next scheduled fire time.
    Skip,
    /// Fire at most once if >=1 scheduled tick was missed between `last_run_slot + 1`
    /// and `minute_slot` (capped to 24h = 1,440 minutes lookback).
    RunOnce,
}

impl CronCatchUpPolicy {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Skip => "skip",
            Self::RunOnce => "run_once",
        }
    }
}

/// Return `true` when `(hour, minute)` falls inside the `HH:MM-HH:MM` active window.
/// Supports both daytime (`08:00-22:00`) and overnight (`22:00-06:00`) ranges;
/// fails closed (`false`) on malformed windows or out-of-range times.
pub fn is_within_active_hours(window: &str, hour: u8, minute: u8) -> bool {
    QuietHours::parse(window).is_ok_and(|qh| qh.contains_hhmm(hour, minute))
}

/// Persisted Cron job entry in `<moss_home>/cron/jobs.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CronJob {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub schedule: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    pub mode: CronMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_channel: Option<String>,
    #[serde(default)]
    pub silent_if_empty: bool,
    /// Minute epoch (`now_ms / 60_000`) of the last execution for exact per-minute dedup.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_run_slot: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_run_at_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_output_hash: Option<String>,
    /// Optional unified trigger (`Recurring` or `Once`). When `None`, falls back to `schedule`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trigger: Option<CronTrigger>,
    /// Optional unified target (`Slack` or `Session`). When `None`, falls back to `target_channel`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<CronTarget>,
    /// Optional originating Slack channel so non-silent results route back cleanly.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin_channel: Option<String>,
    /// Optional originating Slack thread timestamp.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin_thread_ts: Option<String>,
    /// Optional OS-native execution strategy (`None` defaults to `LegacySession`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub execution: Option<CronExecution>,
    /// Optional 0-token argv preflight probe for [`CronExecution::TwoStage`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preflight_cmd: Option<Vec<String>>,
    /// Optional explicit model override for isolated / rolling worker turns.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Optional reasoning effort override for isolated / rolling worker turns.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// Optional turn budget for isolated turns (default 8, clamped 1..=32).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_turns: Option<u32>,
    /// Optional wall-clock timeout in seconds (default 120, clamped 10..=600).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_secs: Option<u64>,
    /// Optional delivery target for non-silent output (`None` defaults to `Slack`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivery: Option<CronDelivery>,
    /// Optional delivery target when execution fails (`None` defaults to `Local`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure_delivery: Option<CronFailureDelivery>,
    /// Optional local active window (`HH:MM-HH:MM`) outside which ticks are suppressed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_hours: Option<String>,
    /// Optional missed-tick catch-up policy (`None` defaults to `Skip`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub catch_up: Option<CronCatchUpPolicy>,
    /// Optional working directory for headless / preflight command execution.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workdir: Option<String>,
}

fn default_true() -> bool {
    true
}

impl CronJob {
    /// Resolve the effective trigger, falling back to legacy `self.schedule`.
    pub fn effective_trigger(&self) -> CronTrigger {
        match &self.trigger {
            Some(t) => t.clone(),
            None => CronTrigger::Recurring {
                schedule: self.schedule.clone(),
            },
        }
    }

    /// Resolve the effective target, falling back to legacy `self.target_channel`.
    pub fn effective_target(&self) -> CronTarget {
        match &self.target {
            Some(t) => t.clone(),
            None => CronTarget::Slack {
                channel_id: self.target_channel.clone(),
            },
        }
    }

    /// Resolve the effective execution strategy (`LegacySession` when unset).
    pub fn effective_execution(&self) -> CronExecution {
        self.execution.unwrap_or(CronExecution::LegacySession)
    }

    /// Resolve the effective non-silent delivery routing (`Slack` when unset).
    pub fn effective_delivery(&self) -> CronDelivery {
        self.delivery.unwrap_or(CronDelivery::Slack)
    }

    /// Resolve the effective failure delivery routing (`Local` when unset).
    pub fn effective_failure_delivery(&self) -> CronFailureDelivery {
        self.failure_delivery.unwrap_or(CronFailureDelivery::Local)
    }

    /// Resolve the effective missed-tick catch-up policy (`Skip` when unset).
    pub fn effective_catch_up(&self) -> CronCatchUpPolicy {
        self.catch_up.unwrap_or(CronCatchUpPolicy::Skip)
    }

    /// Resolve the effective turn budget (default `8`, clamped `1..=32`).
    pub fn effective_max_turns(&self) -> u32 {
        self.max_turns.unwrap_or(8).clamp(1, 32)
    }

    /// Resolve the effective wall-clock timeout in seconds (default `120`, clamped `10..=600`).
    pub fn effective_timeout_secs(&self) -> u64 {
        self.timeout_secs.unwrap_or(120).clamp(10, 600)
    }

    /// Whether this job is a one-shot timer.
    pub fn is_once(&self) -> bool {
        matches!(self.trigger, Some(CronTrigger::Once { .. }))
    }

    /// Whether this job is a one-shot timer that has already fired.
    pub fn is_completed_once(&self) -> bool {
        matches!(
            self.trigger,
            Some(CronTrigger::Once {
                completed_at_ms: Some(_),
                ..
            })
        )
    }

    /// Validate job ID, name, trigger (5-field Cron or Once timestamp), target, origin,
    /// execution metadata, and mode payload.
    pub fn validate(&self) -> Result<()> {
        validate_safe_id("cron job id", &self.id)?;
        let name = self.name.trim();
        if name.is_empty() || name.chars().count() > 120 || name.chars().any(char::is_control) {
            bail!("invalid cron job name `{}`", self.name);
        }
        match self.effective_trigger() {
            CronTrigger::Recurring { schedule } => {
                CronSchedule::parse(&schedule)?;
            }
            CronTrigger::Once { run_at_ms, .. } => {
                if run_at_ms <= 0 {
                    bail!("cron job `{}` one-shot run_at_ms must be positive", self.id);
                }
            }
        }
        if let Some(ref ch) = self.target_channel {
            validate_channel_id(ch.trim())?;
        }
        match self.effective_target() {
            CronTarget::Slack { channel_id } => {
                if let Some(ref ch) = channel_id {
                    validate_channel_id(ch.trim())?;
                }
            }
            CronTarget::Session { slot_id } => {
                validate_safe_id("cron target slot_id", slot_id.trim())?;
            }
        }
        if let Some(ref ch) = self.origin_channel {
            validate_channel_id(ch.trim())?;
        }
        if let Some(ref ts) = self.origin_thread_ts {
            validate_thread_ts(ts.trim())?;
        }
        if let Some(ref window) = self.active_hours {
            QuietHours::parse(window)
                .with_context(|| format!("cron job `{}` invalid active_hours", self.id))?;
        }
        if let Some(ref cmd) = self.preflight_cmd {
            if cmd.is_empty() {
                bail!("cron job `{}` preflight_cmd cannot be empty", self.id);
            }
            let bin = &cmd[0];
            if bin.trim().is_empty() || bin.chars().any(char::is_control) {
                bail!("cron job `{}` has invalid preflight executable", self.id);
            }
            if cmd.iter().any(|arg| arg.contains('\0')) {
                bail!(
                    "cron job `{}` preflight_cmd argument contains NUL byte",
                    self.id
                );
            }
        }
        if let Some(ref model) = self.model {
            let trimmed = model.trim();
            if trimmed.is_empty()
                || trimmed.len() > 128
                || trimmed.starts_with('-')
                || !trimmed.bytes().all(|b| b.is_ascii_graphic())
            {
                bail!("cron job `{}` has invalid model `{model}`", self.id);
            }
        }
        if let Some(ref effort) = self.effort {
            let trimmed = effort.trim();
            if trimmed.is_empty()
                || trimmed.len() > 32
                || !trimmed.bytes().all(|b| b.is_ascii_graphic())
            {
                bail!("cron job `{}` has invalid effort `{effort}`", self.id);
            }
        }
        if let Some(ref wd) = self.workdir {
            if wd.trim().is_empty() || wd.chars().any(char::is_control) {
                bail!("cron job `{}` has invalid workdir `{wd}`", self.id);
            }
        }
        match &self.mode {
            CronMode::Agent { prompt } => {
                if prompt.trim().is_empty() {
                    bail!("cron job `{}` agent prompt cannot be empty", self.id);
                }
                if prompt.len() > MAX_CRON_PROMPT_BYTES {
                    bail!(
                        "cron job `{}` agent prompt exceeds {MAX_CRON_PROMPT_BYTES} bytes",
                        self.id
                    );
                }
            }
            CronMode::NoAgent { command } => {
                if command.is_empty() {
                    bail!("cron job `{}` no-agent command cannot be empty", self.id);
                }
                let bin = &command[0];
                if bin.trim().is_empty() || bin.chars().any(char::is_control) {
                    bail!("cron job `{}` has invalid no-agent executable", self.id);
                }
                if command.iter().any(|arg| arg.contains('\0')) {
                    bail!("cron job `{}` no-agent argument contains NUL byte", self.id);
                }
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct CronStoreFile {
    #[serde(default = "default_cron_schema")]
    schema: u32,
    #[serde(default)]
    jobs: Vec<CronJob>,
}

fn default_cron_schema() -> u32 {
    CRON_STORE_SCHEMA
}

/// Atomic, `flock`-serialized, symlink-safe storage and due-job evaluator for `<moss_home>/cron/jobs.json`.
pub struct CronStore;

impl CronStore {
    /// `<home>/cron/`.
    pub fn dir(home: &Path) -> PathBuf {
        home.join(CRON_DIR)
    }

    /// `<home>/cron/jobs.json`.
    pub fn jobs_path(home: &Path) -> PathBuf {
        home.join(CRON_JOBS_REL)
    }

    /// Load all Cron jobs from `<home>/cron/jobs.json` without following symlinks.
    /// Returns an empty list if `<home>/cron/jobs.json` does not yet exist.
    pub fn load(home: &Path) -> Result<Vec<CronJob>> {
        let Some(cron_dir) = verify_existing_dir_chain(home, &[CRON_DIR])? else {
            return Ok(Vec::new());
        };
        let path = cron_dir.join(CRON_JOBS_FILENAME);
        let Some(raw) = read_regular_no_follow(&path, MAX_CRON_FILE_BYTES)? else {
            return Ok(Vec::new());
        };
        if raw.trim().is_empty() {
            return Ok(Vec::new());
        }
        let jobs = parse_cron_jobs_json(&raw, &path)?;
        for job in &jobs {
            job.validate()?;
        }
        Ok(jobs)
    }

    /// Validate and atomically persist `jobs` to `<home>/cron/jobs.json` (`O_NOFOLLOW`,
    /// `0o600`, `fsync`, atomic rename) while holding an exclusive advisory `flock` on
    /// `<home>/cron/.lock`.
    pub fn save_atomic(home: &Path, jobs: &[CronJob]) -> Result<()> {
        validate_job_list(jobs)?;
        let cron_dir = ensure_real_dir_chain(home, &[CRON_DIR])?;
        let _lock = acquire_dir_lock(&cron_dir, CRON_LOCK_FILENAME)?;
        write_cron_jobs_locked(&cron_dir, jobs)
    }

    /// Run a read-modify-write transaction on `<home>/cron/jobs.json` under the
    /// exclusive advisory `flock` on `<home>/cron/.lock`.
    pub fn mutate_locked<F, R>(home: &Path, mutate: F) -> Result<R>
    where
        F: FnOnce(&mut Vec<CronJob>) -> Result<R>,
    {
        let cron_dir = ensure_real_dir_chain(home, &[CRON_DIR])?;
        let _lock = acquire_dir_lock(&cron_dir, CRON_LOCK_FILENAME)?;
        let path = cron_dir.join(CRON_JOBS_FILENAME);
        let mut jobs = match read_regular_no_follow(&path, MAX_CRON_FILE_BYTES)? {
            Some(raw) if !raw.trim().is_empty() => parse_cron_jobs_json(&raw, &path)?,
            _ => Vec::new(),
        };
        let result = mutate(&mut jobs)?;
        validate_job_list(&jobs)?;
        write_cron_jobs_locked(&cron_dir, &jobs)?;
        Ok(result)
    }

    /// Return every enabled recurring job whose 5-field [`CronSchedule`] matches `now_dt`
    /// and that has NOT already executed in `minute_slot` (respecting `active_hours`).
    pub fn due_jobs(jobs: &[CronJob], now_dt: CronDateTime, minute_slot: i64) -> Vec<&CronJob> {
        jobs.iter()
            .filter(|job| {
                if !job.enabled || job.last_run_slot == Some(minute_slot) {
                    return false;
                }
                if let Some(ref window) = job.active_hours {
                    if !is_within_active_hours(window, now_dt.hour, now_dt.minute) {
                        return false;
                    }
                }
                match job.effective_trigger() {
                    CronTrigger::Recurring { schedule } => CronSchedule::parse(&schedule)
                        .is_ok_and(|parsed| parsed.matches_datetime(now_dt)),
                    CronTrigger::Once { .. } => false,
                }
            })
            .collect()
    }

    /// Return every enabled recurring OR one-shot job due at `(now_ms, now_dt, minute_slot)`,
    /// respecting per-job `active_hours` and [`CronCatchUpPolicy::RunOnce`] (capped to 24h).
    pub fn due_jobs_at(
        jobs: &[CronJob],
        now_ms: i64,
        now_dt: CronDateTime,
        minute_slot: i64,
    ) -> Vec<&CronJob> {
        let use_real_local = CronDateTime::from_local_minute_slot(minute_slot) == now_dt;
        jobs.iter()
            .filter(|job| {
                if !job.enabled {
                    return false;
                }
                if let Some(ref window) = job.active_hours {
                    if !is_within_active_hours(window, now_dt.hour, now_dt.minute) {
                        return false;
                    }
                }
                match job.effective_trigger() {
                    CronTrigger::Recurring { schedule } => {
                        if job.last_run_slot == Some(minute_slot) {
                            return false;
                        }
                        let Ok(parsed) = CronSchedule::parse(&schedule) else {
                            return false;
                        };
                        if parsed.matches_datetime(now_dt) {
                            return true;
                        }
                        if job.effective_catch_up() == CronCatchUpPolicy::RunOnce {
                            if let Some(last_slot) = job.last_run_slot {
                                if minute_slot > last_slot.saturating_add(1) {
                                    let min_slot = last_slot
                                        .max(
                                            minute_slot
                                                .saturating_sub(CRON_CATCH_UP_MAX_LOOKBACK_MINS),
                                        )
                                        .saturating_add(1);
                                    for slot in (min_slot..minute_slot).rev() {
                                        let slot_dt = if use_real_local {
                                            CronDateTime::from_local_minute_slot(slot)
                                        } else {
                                            let delta = u32::try_from(minute_slot - slot)
                                                .unwrap_or(CRON_CATCH_UP_MAX_LOOKBACK_MINS as u32);
                                            now_dt.sub_minutes(delta)
                                        };
                                        if let Some(ref window) = job.active_hours {
                                            if !is_within_active_hours(
                                                window,
                                                slot_dt.hour,
                                                slot_dt.minute,
                                            ) {
                                                continue;
                                            }
                                        }
                                        if parsed.matches_datetime(slot_dt) {
                                            return true;
                                        }
                                    }
                                }
                            }
                        }
                        false
                    }
                    CronTrigger::Once {
                        run_at_ms,
                        completed_at_ms,
                    } => completed_at_ms.is_none() && now_ms >= run_at_ms,
                }
            })
            .collect()
    }

    /// Remove completed one-shot jobs older than [`ONCE_CRON_PRUNE_AFTER_MS`] (24h).
    /// Returns the number of pruned jobs.
    pub fn prune_completed_once(jobs: &mut Vec<CronJob>, now_ms: i64) -> usize {
        let before = jobs.len();
        jobs.retain(|job| match job.trigger {
            Some(CronTrigger::Once {
                completed_at_ms: Some(done_ms),
                ..
            }) => now_ms.saturating_sub(done_ms) < ONCE_CRON_PRUNE_AFTER_MS,
            _ => true,
        });
        before - jobs.len()
    }
}

// ---------------------------------------------------------------- Cron Micro-State Cursor Store

fn default_cron_state_schema() -> u32 {
    CRON_STATE_SCHEMA
}

fn default_empty_json_object() -> serde_json::Value {
    serde_json::json!({})
}

/// External bounded micro-state cursor persisted at `<moss_home>/cron/state/<job_id>.json`.
///
/// Lets stateless isolated or two-stage Cron turns persist small cursors (e.g. last processed
/// ID, preflight content hash, run counters) without keeping a bloated chat history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CronJobState {
    #[serde(default = "default_cron_state_schema")]
    pub schema: u32,
    pub job_id: String,
    #[serde(default)]
    pub updated_at_ms: i64,
    #[serde(default)]
    pub run_count: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_preflight_hash: Option<String>,
    #[serde(default = "default_empty_json_object")]
    pub cursor: serde_json::Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
}

impl CronJobState {
    /// Clean initial micro-state for `job_id` when no state file exists yet.
    pub fn empty(job_id: impl Into<String>) -> Self {
        Self {
            schema: CRON_STATE_SCHEMA,
            job_id: job_id.into(),
            updated_at_ms: 0,
            run_count: 0,
            last_preflight_hash: None,
            cursor: default_empty_json_object(),
            notes: None,
        }
    }
}

/// Atomic, `0o600`, symlink-safe persistence for per-job Cron micro-state files at
/// `<moss_home>/cron/state/<job_id>.json`.
pub struct CronStateStore;

impl CronStateStore {
    /// `<moss_home>/cron/state/<job_id>.json` after strict `job_id` validation.
    pub fn state_path(moss_home: &Path, job_id: &str) -> Result<PathBuf> {
        let valid_id = validate_safe_id("cron job id", job_id)?;
        Ok(moss_home
            .join(CRON_DIR)
            .join(CRON_STATE_DIR)
            .join(format!("{valid_id}.json")))
    }

    /// Load `<moss_home>/cron/state/<job_id>.json` without following symlinks.
    /// Returns an empty initial [`CronJobState`] (`run_count: 0`, `cursor: {}`) when absent.
    pub fn load(moss_home: &Path, job_id: &str) -> Result<CronJobState> {
        let valid_id = validate_safe_id("cron job id", job_id)?;
        let Some(state_dir) = verify_existing_dir_chain(moss_home, &[CRON_DIR, CRON_STATE_DIR])?
        else {
            return Ok(CronJobState::empty(valid_id));
        };
        let path = state_dir.join(format!("{valid_id}.json"));
        let Some(raw) = read_regular_no_follow(&path, CRON_STATE_MAX_BYTES)? else {
            return Ok(CronJobState::empty(valid_id));
        };
        if raw.trim().is_empty() {
            return Ok(CronJobState::empty(valid_id));
        }
        let parsed: CronJobState =
            serde_json::from_str(&raw).with_context(|| format!("parse {}", path.display()))?;
        if parsed.schema != CRON_STATE_SCHEMA {
            bail!(
                "unsupported cron job state schema {} in {} (expected {CRON_STATE_SCHEMA})",
                parsed.schema,
                path.display()
            );
        }
        if parsed.job_id != valid_id {
            bail!(
                "cron job state job_id mismatch in {} (expected `{valid_id}`, got `{}`)",
                path.display(),
                parsed.job_id
            );
        }
        Ok(parsed)
    }

    /// Atomically persist [`CronJobState`] (`0o600`, `O_NOFOLLOW`, `fsync`, rename)
    /// enforcing the [`CRON_STATE_MAX_BYTES`] (8 KiB) size cap.
    pub fn save(moss_home: &Path, state: &CronJobState) -> Result<()> {
        let valid_id = validate_safe_id("cron job id", &state.job_id)?;
        let mut payload = state.clone();
        payload.schema = CRON_STATE_SCHEMA;
        let mut text =
            serde_json::to_string_pretty(&payload).context("serialize cron job state JSON")?;
        text.push('\n');
        if text.len() > CRON_STATE_MAX_BYTES {
            bail!(
                "cron job state `{valid_id}` exceeds maximum size ({} > {CRON_STATE_MAX_BYTES} bytes)",
                text.len()
            );
        }
        let state_dir = ensure_real_dir_chain(moss_home, &[CRON_DIR, CRON_STATE_DIR])?;
        let filename = format!("{valid_id}.json");
        write_atomic_file_no_follow(&state_dir, &filename, text.as_bytes())
    }

    /// Delete `<moss_home>/cron/state/<job_id>.json` without following symlinks.
    /// Succeeds as a no-op if the directory or state file does not exist.
    pub fn delete(moss_home: &Path, job_id: &str) -> Result<()> {
        let valid_id = validate_safe_id("cron job id", job_id)?;
        let Some(state_dir) = verify_existing_dir_chain(moss_home, &[CRON_DIR, CRON_STATE_DIR])?
        else {
            return Ok(());
        };
        let target = state_dir.join(format!("{valid_id}.json"));
        if !refuse_symlink_at(&target, false)? {
            return Ok(());
        }
        match std::fs::remove_file(&target) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e).with_context(|| format!("remove {}", target.display())),
        }
    }
}

/// Extract an optional `<cron_state>{...}</cron_state>` JSON object block from agent stdout.
///
/// Returns `(cleaned_human_output, Some(json_object))` when a valid JSON object block is
/// present (preferring the last valid block if earlier prose mentions the tags), or
/// `(raw.trim().to_string(), None)` when no valid JSON object block exists.
pub fn extract_cron_state_block(raw: &str) -> (String, Option<serde_json::Value>) {
    const OPEN_TAG: &str = "<cron_state>";
    const CLOSE_TAG: &str = "</cron_state>";

    let mut found: Option<(usize, usize, serde_json::Value)> = None;
    let mut search_from = 0usize;
    while let Some(rel_open) = raw[search_from..].find(OPEN_TAG) {
        let open_start = search_from + rel_open;
        let open_end = open_start + OPEN_TAG.len();
        let Some(rel_close) = raw[open_end..].find(CLOSE_TAG) else {
            break;
        };
        let close_start = open_end + rel_close;
        let close_end = close_start + CLOSE_TAG.len();
        let inner = raw[open_end..close_start].trim();
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(inner) {
            if val.is_object() {
                found = Some((open_start, close_end, val));
            }
        }
        search_from = close_end;
    }

    if let Some((start, end, val)) = found {
        let before = raw[..start].trim();
        let after = raw[end..].trim();
        let cleaned = match (before.is_empty(), after.is_empty()) {
            (true, true) => String::new(),
            (false, true) => before.to_string(),
            (true, false) => after.to_string(),
            (false, false) => format!("{before}\n{after}"),
        };
        (cleaned, Some(val))
    } else {
        (raw.trim().to_string(), None)
    }
}

// ---------------------------------------------------------------- Cron Proposals (1-Tap Approval)

/// Approval lifecycle state of a [`CronProposal`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CronProposalStatus {
    Pending,
    Approved,
    Rejected,
}

fn default_cron_proposal_schema() -> u32 {
    CRON_PROPOSAL_SCHEMA
}

/// Pending 1-Tap approval proposal stored under `<state>/daemon/cron-proposals/<ulid>.json`.
///
/// INVARIANT: `CronProposal` ONLY represents `CronMode::Agent` jobs (`prompt: String`).
/// `CronMode::NoAgent` shell commands are NEVER proposable by agents.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CronProposal {
    #[serde(default = "default_cron_proposal_schema")]
    pub schema: u32,
    pub id: String,
    pub name: String,
    pub trigger: CronTrigger,
    pub target: CronTarget,
    pub prompt: String,
    pub proposed_by: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin_channel: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin_thread_ts: Option<String>,
    #[serde(default)]
    pub next_fires: Vec<i64>,
    pub created_at_ms: i64,
    pub status: CronProposalStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decided_by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decided_at_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_job_id: Option<String>,
}

impl CronProposal {
    pub fn validate(&self) -> Result<()> {
        if self.schema != CRON_PROPOSAL_SCHEMA {
            bail!(
                "unsupported cron proposal schema {} (expected {CRON_PROPOSAL_SCHEMA})",
                self.schema
            );
        }
        validate_safe_id("cron proposal id", &self.id)?;
        let name = self.name.trim();
        if name.is_empty() || name.chars().count() > 120 || name.chars().any(char::is_control) {
            bail!("invalid cron proposal name `{}`", self.name);
        }
        if self.prompt.trim().is_empty() {
            bail!("cron proposal `{}` prompt cannot be empty", self.id);
        }
        if self.prompt.len() > MAX_CRON_PROMPT_BYTES {
            bail!(
                "cron proposal `{}` prompt exceeds {MAX_CRON_PROMPT_BYTES} bytes",
                self.id
            );
        }
        if self.proposed_by.trim().is_empty() || self.proposed_by.chars().any(char::is_control) {
            bail!("invalid proposed_by `{}`", self.proposed_by);
        }
        match &self.trigger {
            CronTrigger::Recurring { schedule } => {
                CronSchedule::parse(schedule)?;
            }
            CronTrigger::Once { run_at_ms, .. } => {
                if *run_at_ms <= 0 {
                    bail!("cron proposal `{}` run_at_ms must be positive", self.id);
                }
            }
        }
        match &self.target {
            CronTarget::Slack { channel_id } => {
                if let Some(ref ch) = channel_id {
                    validate_channel_id(ch.trim())?;
                }
            }
            CronTarget::Session { slot_id } => {
                validate_safe_id("cron proposal target slot_id", slot_id.trim())?;
            }
        }
        if let Some(ref ch) = self.origin_channel {
            validate_channel_id(ch.trim())?;
        }
        if let Some(ref ts) = self.origin_thread_ts {
            validate_thread_ts(ts.trim())?;
        }
        Ok(())
    }
}

/// Atomic, symlink-safe, `flock`-serialized store for `<state>/daemon/cron-proposals/`.
pub struct CronProposalStore;

impl CronProposalStore {
    /// `<state>/daemon/cron-proposals/`.
    pub fn dir(state_dir: &Path) -> PathBuf {
        crate::daemon::Paths::new(state_dir)
            .dir
            .join(CRON_PROPOSALS_DIR)
    }

    /// Validate and atomically persist a new pending [`CronProposal`].
    pub fn propose(state_dir: &Path, mut proposal: CronProposal) -> Result<CronProposal> {
        if proposal.id.trim().is_empty() {
            proposal.id = ulid::Ulid::generate().to_string();
        }
        proposal.schema = CRON_PROPOSAL_SCHEMA;
        proposal.status = CronProposalStatus::Pending;
        proposal.decided_by = None;
        proposal.decided_at_ms = None;
        proposal.created_job_id = None;
        proposal.validate()?;
        if proposal.next_fires.is_empty() {
            proposal.next_fires = match &proposal.trigger {
                CronTrigger::Recurring { schedule } => CronSchedule::parse(schedule)
                    .map(|s| next_fire_times(&s, proposal.created_at_ms, 3))
                    .unwrap_or_default(),
                CronTrigger::Once { run_at_ms, .. } => vec![*run_at_ms],
            };
        }
        let dir = ensure_cron_proposals_dir_no_symlink(state_dir)?;
        let _lock = acquire_dir_lock(&dir, CRON_LOCK_FILENAME)?;
        let filename = format!("{}.json", proposal.id);
        let mut text =
            serde_json::to_string_pretty(&proposal).context("serialize cron proposal JSON")?;
        text.push('\n');
        write_atomic_file_no_follow(&dir, &filename, text.as_bytes())?;
        Ok(proposal)
    }

    /// Read a single [`CronProposal`] by ID without following symlinks.
    pub fn get(state_dir: &Path, id: &str) -> Result<Option<CronProposal>> {
        let valid_id = validate_safe_id("cron proposal id", id.trim())?;
        if !state_dir.is_absolute() {
            bail!("{}", crate::store_dir::NOT_ABSOLUTE);
        }
        let Some(dir) = verify_existing_dir_chain(state_dir, &["daemon", CRON_PROPOSALS_DIR])?
        else {
            return Ok(None);
        };
        let path = dir.join(format!("{valid_id}.json"));
        let Some(raw) = read_regular_no_follow(&path, MAX_NOTICE_FILE_BYTES)? else {
            return Ok(None);
        };
        let parsed: CronProposal =
            serde_json::from_str(&raw).with_context(|| format!("parse {}", path.display()))?;
        if parsed.id != valid_id {
            bail!("cron proposal id mismatch in {}", path.display());
        }
        Ok(Some(parsed))
    }

    /// List all `Pending` cron proposals sorted chronologically by `(created_at_ms, id)`.
    pub fn list_pending(state_dir: &Path) -> Result<Vec<CronProposal>> {
        if !state_dir.is_absolute() {
            bail!("{}", crate::store_dir::NOT_ABSOLUTE);
        }
        let Some(dir) = verify_existing_dir_chain(state_dir, &["daemon", CRON_PROPOSALS_DIR])?
        else {
            return Ok(Vec::new());
        };
        let mut out = Vec::new();
        for entry in std::fs::read_dir(&dir)
            .with_context(|| format!("read cron proposals dir {}", dir.display()))?
        {
            let entry = entry?;
            let fname = entry.file_name();
            let Some(name) = fname.to_str() else {
                continue;
            };
            if name.starts_with('.') || !name.ends_with(".json") {
                continue;
            }
            let stem = &name[..name.len() - 5];
            if validate_safe_id("cron proposal id", stem).is_err() {
                continue;
            }
            let path = entry.path();
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if !meta.file_type().is_file() {
                continue;
            }
            let Ok(Some(raw)) = read_regular_no_follow(&path, MAX_NOTICE_FILE_BYTES) else {
                continue;
            };
            let Ok(parsed) = serde_json::from_str::<CronProposal>(&raw) else {
                continue;
            };
            if parsed.id == stem
                && parsed.status == CronProposalStatus::Pending
                && parsed.validate().is_ok()
            {
                out.push(parsed);
            }
        }
        out.sort_by(|a, b| {
            a.created_at_ms
                .cmp(&b.created_at_ms)
                .then_with(|| a.id.cmp(&b.id))
        });
        Ok(out)
    }

    /// Atomically approve or reject a `Pending` proposal. On approval, creates a
    /// `CronMode::Agent` [`CronJob`] in `CronStore` under lock and records its job ID.
    pub fn decide(
        state_dir: &Path,
        home: &Path,
        id: &str,
        approve: bool,
        actor: &str,
    ) -> Result<(CronProposal, Option<CronJob>)> {
        let valid_id = validate_safe_id("cron proposal id", id.trim())?;
        let actor_clean = actor.trim();
        if actor_clean.is_empty() || actor_clean.chars().any(char::is_control) {
            bail!("invalid cron proposal decision actor `{actor}`");
        }
        let dir = ensure_cron_proposals_dir_no_symlink(state_dir)?;
        let _lock = acquire_dir_lock(&dir, CRON_LOCK_FILENAME)?;
        let filename = format!("{valid_id}.json");
        let path = dir.join(&filename);
        let Some(raw) = read_regular_no_follow(&path, MAX_NOTICE_FILE_BYTES)? else {
            bail!("cron proposal `{valid_id}` not found");
        };
        let mut proposal: CronProposal =
            serde_json::from_str(&raw).with_context(|| format!("parse {}", path.display()))?;
        if proposal.id != valid_id {
            bail!("cron proposal id mismatch for `{valid_id}`");
        }
        if proposal.status != CronProposalStatus::Pending {
            bail!(
                "cron proposal `{valid_id}` is already decided ({:?})",
                proposal.status
            );
        }
        proposal.validate()?;
        let now_ms = crate::slot::now_ms();
        let created_job = if approve {
            let schedule_str = match &proposal.trigger {
                CronTrigger::Recurring { schedule } => schedule.clone(),
                CronTrigger::Once { .. } => String::new(),
            };
            let target_channel = match &proposal.target {
                CronTarget::Slack { channel_id } => channel_id.clone(),
                CronTarget::Session { .. } => None,
            };
            let job = CronJob {
                id: format!("cron-{}", ulid::Ulid::generate().to_string().to_lowercase()),
                name: proposal.name.clone(),
                schedule: schedule_str,
                enabled: true,
                mode: CronMode::Agent {
                    prompt: proposal.prompt.clone(),
                },
                target_channel,
                silent_if_empty: true,
                last_run_slot: None,
                last_run_at_ms: None,
                last_output_hash: None,
                trigger: Some(proposal.trigger.clone()),
                target: Some(proposal.target.clone()),
                origin_channel: proposal.origin_channel.clone(),
                origin_thread_ts: proposal.origin_thread_ts.clone(),
                execution: None,
                preflight_cmd: None,
                model: None,
                effort: None,
                max_turns: None,
                timeout_secs: None,
                delivery: None,
                failure_delivery: None,
                active_hours: None,
                catch_up: None,
                workdir: None,
            };
            job.validate()?;
            CronStore::mutate_locked(home, |jobs| {
                jobs.push(job.clone());
                Ok(())
            })?;
            proposal.status = CronProposalStatus::Approved;
            proposal.created_job_id = Some(job.id.clone());
            Some(job)
        } else {
            proposal.status = CronProposalStatus::Rejected;
            None
        };
        proposal.decided_by = Some(actor_clean.to_string());
        proposal.decided_at_ms = Some(now_ms);
        let mut text =
            serde_json::to_string_pretty(&proposal).context("serialize cron proposal JSON")?;
        text.push('\n');
        write_atomic_file_no_follow(&dir, &filename, text.as_bytes())?;
        Ok((proposal, created_job))
    }
}

/// `<state>/daemon/cron-proposals/`.
pub fn cron_proposals_dir(state_dir: &Path) -> PathBuf {
    CronProposalStore::dir(state_dir)
}

/// Top-level convenience wrapper around [`CronProposalStore::propose`].
pub fn propose_cron(state_dir: &Path, proposal: CronProposal) -> Result<CronProposal> {
    CronProposalStore::propose(state_dir, proposal)
}

/// Top-level convenience wrapper around [`CronProposalStore::list_pending`].
pub fn list_pending_cron_proposals(state_dir: &Path) -> Result<Vec<CronProposal>> {
    CronProposalStore::list_pending(state_dir)
}

/// Top-level convenience wrapper around [`CronProposalStore::get`].
pub fn get_cron_proposal(state_dir: &Path, id: &str) -> Result<Option<CronProposal>> {
    CronProposalStore::get(state_dir, id)
}

/// Top-level convenience wrapper around [`CronProposalStore::decide`].
pub fn decide_cron_proposal(
    state_dir: &Path,
    home: &Path,
    id: &str,
    approve: bool,
    actor: &str,
) -> Result<(CronProposal, Option<CronJob>)> {
    CronProposalStore::decide(state_dir, home, id, approve, actor)
}

fn ensure_cron_proposals_dir_no_symlink(state_dir: &Path) -> Result<PathBuf> {
    let daemon_dir = ensure_daemon_dir_no_symlink(state_dir)?;
    let dir = daemon_dir.join(CRON_PROPOSALS_DIR);
    if !refuse_symlink_at(&dir, true)? {
        match DirBuilder::new().mode(0o700).create(&dir) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                let _ = refuse_symlink_at(&dir, true)?;
            }
            Err(e) => return Err(e).with_context(|| format!("create {}", dir.display())),
        }
    } else {
        crate::store_dir::make_private(&dir, 0o700);
    }
    Ok(dir)
}

fn parse_cron_jobs_json(raw: &str, path: &Path) -> Result<Vec<CronJob>> {
    match serde_json::from_str::<CronStoreFile>(raw) {
        Ok(file) => Ok(file.jobs),
        Err(_) => serde_json::from_str::<Vec<CronJob>>(raw)
            .with_context(|| format!("parse {}", path.display())),
    }
}

fn validate_job_list(jobs: &[CronJob]) -> Result<()> {
    let mut seen = HashSet::with_capacity(jobs.len());
    for job in jobs {
        job.validate()?;
        if !seen.insert(job.id.as_str()) {
            bail!("duplicate cron job id `{}`", job.id);
        }
    }
    Ok(())
}

fn write_cron_jobs_locked(cron_dir: &Path, jobs: &[CronJob]) -> Result<()> {
    let payload = CronStoreFile {
        schema: CRON_STORE_SCHEMA,
        jobs: jobs.to_vec(),
    };
    let mut text = serde_json::to_string_pretty(&payload).context("serialize cron jobs JSON")?;
    text.push('\n');
    write_atomic_file_no_follow(cron_dir, CRON_JOBS_FILENAME, text.as_bytes())
}

// ---------------------------------------------------------------- 30-Minute Semantic Dedup

#[derive(Debug, Clone)]
struct DedupEntry {
    fingerprint: String,
    tokens: BTreeSet<String>,
    recorded_at_ms: i64,
}

/// 30-minute semantic deduplication cache combining normalized SHA-256
/// fingerprinting with Jaccard token similarity (`>= 0.75`).
///
/// Strips timestamps (`HH:MM(:SS)?`), ISO dates (`YYYY-MM-DD(T...)?`), pure
/// numbers, numeric unit prefixes (e.g. `91%`, `452GB`), and punctuation before
/// comparing, so recurring alerts that differ only in timestamps or counters are
/// suppressed within the sliding window.
#[derive(Debug)]
pub struct SemanticDedupCache {
    window_ms: i64,
    similarity_threshold: f64,
    entries: HashMap<String, Vec<DedupEntry>>,
}

impl Default for SemanticDedupCache {
    fn default() -> Self {
        Self::new(SEMANTIC_DEDUP_WINDOW_MS, SEMANTIC_JACCARD_THRESHOLD)
    }
}

impl SemanticDedupCache {
    pub fn new(window_ms: i64, similarity_threshold: f64) -> Self {
        Self {
            window_ms: window_ms.max(0),
            similarity_threshold: similarity_threshold.clamp(0.0, 1.0),
            entries: HashMap::new(),
        }
    }

    /// Prune all entries older than or equal to `window_ms` relative to `now_ms`.
    pub fn prune(&mut self, now_ms: i64) {
        let window = self.window_ms;
        self.entries.retain(|_, list| {
            list.retain(|e| now_ms.saturating_sub(e.recorded_at_ms) < window);
            !list.is_empty()
        });
    }

    /// Total cached non-expired entries across all scopes.
    pub fn len(&self) -> usize {
        self.entries.values().map(Vec::len).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Check whether `text` under `scope_key` is semantically novel at `now_ms`.
    ///
    /// Returns `true` (and records it) when novel / should be delivered; returns
    /// `false` when an equivalent or sufficiently similar (`Jaccard >= 0.75`)
    /// message was already delivered within `window_ms`.
    pub fn check_and_record(&mut self, scope_key: &str, text: &str, now_ms: i64) -> bool {
        self.prune(now_ms);
        let (fingerprint, tokens) = normalize_for_dedup(text);

        let list = self.entries.entry(scope_key.to_string()).or_default();
        for existing in list.iter() {
            if existing.fingerprint == fingerprint {
                return false;
            }
            if !existing.tokens.is_empty()
                && !tokens.is_empty()
                && jaccard_similarity(&existing.tokens, &tokens) >= self.similarity_threshold
            {
                return false;
            }
        }

        if list.len() >= MAX_DEDUP_ENTRIES_PER_SCOPE {
            list.remove(0);
        }
        list.push(DedupEntry {
            fingerprint,
            tokens,
            recorded_at_ms: now_ms,
        });
        true
    }
}

fn normalize_for_dedup(text: &str) -> (String, BTreeSet<String>) {
    let stripped = strip_dates_and_times(text);
    let mut tokens = BTreeSet::new();
    let mut current = String::new();

    let flush_word = |buf: &mut String, out: &mut BTreeSet<String>| {
        if buf.is_empty() {
            return;
        }
        let lower = buf.to_lowercase();
        buf.clear();
        if lower.chars().all(|c| c.is_ascii_digit()) {
            return;
        }
        // Normalize glued numeric units like `45s`, `452gb`, `120ms` -> `s`, `gb`, `ms`
        // while keeping identifier tokens starting with a letter (`k8s`, `s3`, `http2`).
        let trimmed_digits = lower.trim_start_matches(|c: char| c.is_ascii_digit());
        if trimmed_digits.len() < lower.len() {
            if !trimmed_digits.is_empty()
                && trimmed_digits.len() <= 4
                && trimmed_digits.chars().all(|c| c.is_ascii_alphabetic())
            {
                out.insert(trimmed_digits.to_string());
            }
            return;
        }
        out.insert(lower);
    };

    let mut cjk_run: Vec<char> = Vec::new();
    let flush_cjk = |run: &mut Vec<char>, out: &mut BTreeSet<String>| {
        if run.is_empty() {
            return;
        }
        if run.len() == 1 {
            out.insert(run[0].to_string());
        } else {
            for pair in run.windows(2) {
                let mut bigram = String::with_capacity(pair[0].len_utf8() + pair[1].len_utf8());
                bigram.push(pair[0]);
                bigram.push(pair[1]);
                out.insert(bigram);
            }
        }
        run.clear();
    };

    for ch in stripped.chars() {
        if is_cjk(ch) {
            flush_word(&mut current, &mut tokens);
            cjk_run.push(ch);
        } else if ch.is_alphanumeric() {
            flush_cjk(&mut cjk_run, &mut tokens);
            current.push(ch);
        } else {
            flush_word(&mut current, &mut tokens);
            flush_cjk(&mut cjk_run, &mut tokens);
        }
    }
    flush_word(&mut current, &mut tokens);
    flush_cjk(&mut cjk_run, &mut tokens);

    let canonical = if tokens.is_empty() {
        text.trim().to_lowercase()
    } else {
        tokens
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join(" ")
    };
    (sha256_hex(canonical.as_bytes()), tokens)
}

fn jaccard_similarity(a: &BTreeSet<String>, b: &BTreeSet<String>) -> f64 {
    let union = a.union(b).count();
    if union == 0 {
        return 0.0;
    }
    let inter = a.intersection(b).count();
    inter as f64 / union as f64
}

fn is_cjk(c: char) -> bool {
    matches!(
        c as u32,
        0x4E00..=0x9FFF
            | 0x3400..=0x4DBF
            | 0xF900..=0xFAFF
            | 0x3040..=0x309F
            | 0x30A0..=0x30FF
            | 0xAC00..=0xD7AF
    )
}

fn strip_dates_and_times(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0usize;

    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let prev_alnum = i > 0 && bytes[i - 1].is_ascii_alphanumeric();
            if !prev_alnum {
                if let Some(len) = match_iso_date_or_datetime(bytes, i) {
                    out.push(' ');
                    i += len;
                    continue;
                }
                if let Some(len) = match_clock_time(bytes, i) {
                    out.push(' ');
                    i += len;
                    continue;
                }
            }
        }
        let ch = s[i..].chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn match_iso_date_or_datetime(b: &[u8], start: usize) -> Option<usize> {
    // Match YYYY-MM-DD or YYYY/MM/DD.
    if start + 10 > b.len() {
        return None;
    }
    let sep = b[start + 4];
    if sep != b'-' && sep != b'/' {
        return None;
    }
    if b[start + 7] != sep {
        return None;
    }
    if !b[start..start + 4].iter().all(u8::is_ascii_digit)
        || !b[start + 5..start + 7].iter().all(u8::is_ascii_digit)
        || !b[start + 8..start + 10].iter().all(u8::is_ascii_digit)
    {
        return None;
    }
    let month = (b[start + 5] - b'0') * 10 + (b[start + 6] - b'0');
    let day = (b[start + 8] - b'0') * 10 + (b[start + 9] - b'0');
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let mut end = start + 10;
    // Optional `T` / `t` followed by `HH:MM(:SS)?(.frac)?(Z|[+-]HH:?MM)?`.
    if let Some(time_len) = (end < b.len() && matches!(b[end], b'T' | b't'))
        .then(|| match_clock_time_raw(b, end + 1))
        .flatten()
    {
        end += 1 + time_len;
        if end < b.len() && matches!(b[end], b'Z' | b'z') {
            end += 1;
        } else if end + 5 <= b.len() && matches!(b[end], b'+' | b'-') {
            if end + 6 <= b.len()
                && b[end + 1].is_ascii_digit()
                && b[end + 2].is_ascii_digit()
                && b[end + 3] == b':'
                && b[end + 4].is_ascii_digit()
                && b[end + 5].is_ascii_digit()
            {
                end += 6;
            } else if b[end + 1..end + 5].iter().all(u8::is_ascii_digit) {
                end += 5;
            }
        }
    }
    if end < b.len() && b[end].is_ascii_alphanumeric() {
        return None;
    }
    Some(end - start)
}

fn match_clock_time(b: &[u8], start: usize) -> Option<usize> {
    let len = match_clock_time_raw(b, start)?;
    let end = start + len;
    if end < b.len() && (b[end].is_ascii_alphanumeric() || b[end] == b':') {
        return None;
    }
    Some(len)
}

fn match_clock_time_raw(b: &[u8], start: usize) -> Option<usize> {
    // Match HH:MM(:SS)?(.digits)? with 2-digit HH (00..=23) and MM (00..=59).
    if start + 5 > b.len() || b[start + 2] != b':' {
        return None;
    }
    if !b[start].is_ascii_digit()
        || !b[start + 1].is_ascii_digit()
        || !b[start + 3].is_ascii_digit()
        || !b[start + 4].is_ascii_digit()
    {
        return None;
    }
    let hour = (b[start] - b'0') * 10 + (b[start + 1] - b'0');
    let minute = (b[start + 3] - b'0') * 10 + (b[start + 4] - b'0');
    if hour > 23 || minute > 59 {
        return None;
    }
    let mut end = start + 5;
    if end + 3 <= b.len()
        && b[end] == b':'
        && b[end + 1].is_ascii_digit()
        && b[end + 2].is_ascii_digit()
    {
        let sec = (b[end + 1] - b'0') * 10 + (b[end + 2] - b'0');
        if sec <= 59 {
            end += 3;
            if end + 1 < b.len() && b[end] == b'.' && b[end + 1].is_ascii_digit() {
                end += 1;
                while end < b.len() && b[end].is_ascii_digit() {
                    end += 1;
                }
            }
        }
    }
    Some(end - start)
}

// ---------------------------------------------------------------- Atomic Proactive Notice Queue

/// Category of an outbound proactive notice queued under `<state>/daemon/proactive-notices/`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProactiveNoticeKind {
    DelegationStarted,
    SessionCompleted,
    SessionStuck,
    QuotaWarning,
    SessionArchived,
    StaleBinary,
    EnvHygiene,
    DiskWarning,
    WatchdogStale,
    Heartbeat,
    Cron,
    TopicShare,
}

/// One queued proactive notification persisted atomically under `<state>/daemon/proactive-notices/<id>.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProactiveNotice {
    #[serde(default = "default_notice_schema")]
    pub schema: u32,
    pub id: String,
    pub kind: ProactiveNoticeKind,
    pub title: String,
    pub body: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_channel: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_thread_ts: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dedup_key: Option<String>,
    pub created_at_ms: i64,
}

fn default_notice_schema() -> u32 {
    PROACTIVE_NOTICE_SCHEMA
}

/// Generate a chronologically sortable notice ID (`<13-digit ms>-<ulid>`).
pub fn new_notice_id(now_ms: i64) -> String {
    format!("{:013}-{}", now_ms.max(0), ulid::Ulid::generate())
}

/// `<state>/daemon/proactive-notices/`.
pub fn notices_dir(state_dir: &Path) -> PathBuf {
    crate::daemon::Paths::new(state_dir)
        .dir
        .join(PROACTIVE_NOTICES_DIR)
}

/// Validate a notice ID used as `<id>.json` inside `<state>/daemon/proactive-notices/`.
pub fn validate_notice_id(raw: &str) -> Result<&str> {
    validate_safe_id("proactive notice id", raw)
}

/// Validate, redact, and atomically enqueue a [`ProactiveNotice`] under
/// `<state>/daemon/proactive-notices/<id>.json` (`O_NOFOLLOW`, `0o600`, `fsync`, rename).
pub fn enqueue_notice(state_dir: &Path, notice: &ProactiveNotice) -> Result<PathBuf> {
    let clean = sanitize_and_validate_notice(notice)?;
    let dir = ensure_notices_dir_no_symlink(state_dir)?;
    let filename = format!("{}.json", clean.id);
    let mut text =
        serde_json::to_string_pretty(&clean).context("serialize proactive notice JSON")?;
    text.push('\n');
    write_atomic_file_no_follow(&dir, &filename, text.as_bytes())?;
    Ok(dir.join(filename))
}

/// List all valid pending proactive notices in `<state>/daemon/proactive-notices/`,
/// sorted chronologically by `(created_at_ms, id)`.
///
/// Refuses symlinks on `state_dir`, `<state>/daemon`, and `<state>/daemon/proactive-notices`,
/// skips non-regular files / symlinks inside the queue directory, and reads files with `O_NOFOLLOW`.
pub fn list_pending_notices(state_dir: &Path) -> Result<Vec<ProactiveNotice>> {
    if !state_dir.is_absolute() {
        bail!("{}", crate::store_dir::NOT_ABSOLUTE);
    }
    let Some(dir) = verify_existing_dir_chain(state_dir, &["daemon", PROACTIVE_NOTICES_DIR])?
    else {
        return Ok(Vec::new());
    };

    let mut out = Vec::new();
    for entry in
        std::fs::read_dir(&dir).with_context(|| format!("read notices dir {}", dir.display()))?
    {
        let entry = entry?;
        let fname = entry.file_name();
        let Some(name) = fname.to_str() else {
            continue;
        };
        if name.starts_with('.') || !name.ends_with(".json") {
            continue;
        }
        let stem = &name[..name.len() - 5];
        if validate_notice_id(stem).is_err() {
            continue;
        }
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if !meta.file_type().is_file() {
            continue;
        }
        let Ok(Some(raw)) = read_regular_no_follow(&path, MAX_NOTICE_FILE_BYTES) else {
            continue;
        };
        let Ok(parsed) = serde_json::from_str::<ProactiveNotice>(&raw) else {
            continue;
        };
        if parsed.id != stem {
            continue;
        }
        if let Ok(valid) = sanitize_and_validate_notice(&parsed) {
            out.push(valid);
        }
    }

    out.sort_by(|a, b| {
        a.created_at_ms
            .cmp(&b.created_at_ms)
            .then_with(|| a.id.cmp(&b.id))
    });
    Ok(out)
}

/// Acknowledge and unlink `<state>/daemon/proactive-notices/<id>.json` without
/// following symlinks. Returns `Ok(true)` if removed, `Ok(false)` if already absent.
pub fn ack_notice(state_dir: &Path, id: &str) -> Result<bool> {
    let valid_id = validate_notice_id(id)?;
    if !state_dir.is_absolute() {
        bail!("{}", crate::store_dir::NOT_ABSOLUTE);
    }
    let Some(dir) = verify_existing_dir_chain(state_dir, &["daemon", PROACTIVE_NOTICES_DIR])?
    else {
        return Ok(false);
    };
    let target = dir.join(format!("{valid_id}.json"));
    if !refuse_symlink_at(&target, false)? {
        return Ok(false);
    }
    match std::fs::remove_file(&target) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e).with_context(|| format!("remove {}", target.display())),
    }
}

fn sanitize_and_validate_notice(notice: &ProactiveNotice) -> Result<ProactiveNotice> {
    if notice.schema != PROACTIVE_NOTICE_SCHEMA {
        bail!(
            "unsupported proactive notice schema {} (expected {PROACTIVE_NOTICE_SCHEMA})",
            notice.schema
        );
    }
    let id = validate_notice_id(notice.id.trim())?.to_string();
    let title = sanitize_single_line(&notice.title, MAX_NOTICE_TITLE_CHARS);
    if title.is_empty() {
        bail!("proactive notice `{id}` title cannot be empty");
    }
    let body = sanitize_multiline_body(&notice.body, MAX_NOTICE_BODY_BYTES);
    if body.is_empty() {
        bail!("proactive notice `{id}` body cannot be empty");
    }
    let target_channel = match notice.target_channel.as_deref() {
        Some(raw) if !raw.trim().is_empty() => {
            let trimmed = raw.trim();
            validate_channel_id(trimmed)?;
            Some(trimmed.to_string())
        }
        _ => None,
    };
    let target_thread_ts = match notice.target_thread_ts.as_deref() {
        Some(raw) if !raw.trim().is_empty() => {
            let trimmed = raw.trim();
            validate_thread_ts(trimmed)?;
            Some(trimmed.to_string())
        }
        _ => None,
    };
    let dedup_key = notice
        .dedup_key
        .as_deref()
        .map(|s| sanitize_single_line(s, 160))
        .filter(|s| !s.is_empty());

    Ok(ProactiveNotice {
        schema: PROACTIVE_NOTICE_SCHEMA,
        id,
        kind: notice.kind,
        title,
        body,
        target_channel,
        target_thread_ts,
        dedup_key,
        created_at_ms: notice.created_at_ms,
    })
}

fn sanitize_single_line(raw: &str, max_chars: usize) -> String {
    let redacted = redact_text(raw);
    let mut out = String::with_capacity(redacted.len().min(max_chars));
    let mut prev_space = false;
    for ch in redacted.chars() {
        if matches!(ch, '\n' | '\r' | '\t') {
            if !prev_space && !out.is_empty() {
                out.push(' ');
                prev_space = true;
            }
            continue;
        }
        if ch.is_control() {
            continue;
        }
        out.push(ch);
        prev_space = ch.is_whitespace();
    }
    out.trim().chars().take(max_chars).collect()
}

fn sanitize_multiline_body(raw: &str, max_bytes: usize) -> String {
    let redacted = redact_text(raw);
    let cleaned: String = redacted
        .chars()
        .filter(|c| !c.is_control() || *c == '\n' || *c == '\t')
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.len() <= max_bytes {
        return trimmed.to_string();
    }
    let mut end = max_bytes;
    while end > 0 && !trimmed.is_char_boundary(end) {
        end -= 1;
    }
    trimmed[..end].trim_end().to_string()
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

fn ensure_notices_dir_no_symlink(state_dir: &Path) -> Result<PathBuf> {
    let daemon_dir = ensure_daemon_dir_no_symlink(state_dir)?;
    let dir = daemon_dir.join(PROACTIVE_NOTICES_DIR);
    if !refuse_symlink_at(&dir, true)? {
        match DirBuilder::new().mode(0o700).create(&dir) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                let _ = refuse_symlink_at(&dir, true)?;
            }
            Err(e) => return Err(e).with_context(|| format!("create {}", dir.display())),
        }
    } else {
        crate::store_dir::make_private(&dir, 0o700);
    }
    Ok(dir)
}

// ---------------------------------------------------------------- Daemon Runtime Status Snapshots

/// `<state>/daemon/patrol-status.json`.
pub fn patrol_status_path(state: &Path) -> PathBuf {
    crate::daemon::Paths::new(state)
        .dir
        .join(PATROL_STATUS_FILE)
}

/// Atomically persist [`PatrolStatusSnapshot`] to `<state>/daemon/patrol-status.json`
/// with `0o600` permissions, `O_NOFOLLOW`, `fsync`, and symlink refusal.
pub fn write_patrol_status(state: &Path, snap: &PatrolStatusSnapshot) -> Result<()> {
    let daemon_dir = ensure_daemon_dir_no_symlink(state)?;
    let mut payload = snap.clone();
    payload.schema = PATROL_STATUS_SCHEMA;
    let mut text =
        serde_json::to_string_pretty(&payload).context("serialize patrol-status JSON")?;
    text.push('\n');
    write_atomic_file_no_follow(&daemon_dir, PATROL_STATUS_FILE, text.as_bytes())
}

/// Read `<state>/daemon/patrol-status.json` without following symlinks.
/// Returns `None` gracefully when absent, unreadable, symlinked, or malformed.
pub fn read_patrol_status(state: &Path) -> Option<PatrolStatusSnapshot> {
    if !state.is_absolute() {
        return None;
    }
    let daemon_dir = verify_existing_dir_chain(state, &["daemon"]).ok()??;
    let path = daemon_dir.join(PATROL_STATUS_FILE);
    let raw = read_regular_no_follow(&path, MAX_STATUS_FILE_BYTES).ok()??;
    serde_json::from_str(&raw).ok()
}

/// Persisted status entry for one Watch module inside `<state>/daemon/watch-status.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WatchModuleStatus {
    pub id: String,
    pub label: String,
    pub cadence: String,
    /// `"ok"` | `"warn"` | `"alert"` | `"idle"`
    pub status: String,
    pub last_run_at: Option<String>,
    pub summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// Persisted snapshot of all 5 unified 0-Token Watch modules under `<state>/daemon/watch-status.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WatchStatusSnapshot {
    pub schema: u32,
    pub updated_at: String,
    pub mode: String,
    pub auto_upgrade: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maintenance_window: Option<String>,
    #[serde(default)]
    pub modules: Vec<WatchModuleStatus>,
}

/// `<state>/daemon/watch-status.json`.
pub fn watch_status_path(state: &Path) -> PathBuf {
    crate::daemon::Paths::new(state).dir.join(WATCH_STATUS_FILE)
}

/// Atomically persist [`WatchStatusSnapshot`] to `<state>/daemon/watch-status.json`
/// with `0o600` permissions, `O_NOFOLLOW`, `fsync`, and symlink refusal.
pub fn write_watch_status(state: &Path, snap: &WatchStatusSnapshot) -> Result<()> {
    let daemon_dir = ensure_daemon_dir_no_symlink(state)?;
    let mut payload = snap.clone();
    payload.schema = WATCH_STATUS_SCHEMA;
    let mut text = serde_json::to_string_pretty(&payload).context("serialize watch-status JSON")?;
    text.push('\n');
    write_atomic_file_no_follow(&daemon_dir, WATCH_STATUS_FILE, text.as_bytes())
}

/// Read `<state>/daemon/watch-status.json` without following symlinks.
pub fn read_watch_status(state: &Path) -> Option<WatchStatusSnapshot> {
    if !state.is_absolute() {
        return None;
    }
    let daemon_dir = verify_existing_dir_chain(state, &["daemon"]).ok()??;
    let path = daemon_dir.join(WATCH_STATUS_FILE);
    let raw = read_regular_no_follow(&path, MAX_STATUS_FILE_BYTES).ok()??;
    serde_json::from_str(&raw).ok()
}

/// `<state>/daemon/workers-status.json`.
pub fn workers_status_path(state: &Path) -> PathBuf {
    crate::daemon::Paths::new(state)
        .dir
        .join(WORKERS_STATUS_FILE)
}

/// Atomically persist [`WorkersStatusSnapshot`] to `<state>/daemon/workers-status.json`
/// with `0o600` permissions, `O_NOFOLLOW`, `fsync`, and symlink refusal.
pub fn write_workers_status(state: &Path, snap: &WorkersStatusSnapshot) -> Result<()> {
    let daemon_dir = ensure_daemon_dir_no_symlink(state)?;
    let mut payload = snap.clone();
    payload.schema = WORKERS_STATUS_SCHEMA;
    let mut text =
        serde_json::to_string_pretty(&payload).context("serialize workers-status JSON")?;
    text.push('\n');
    write_atomic_file_no_follow(&daemon_dir, WORKERS_STATUS_FILE, text.as_bytes())
}

/// Read `<state>/daemon/workers-status.json` without following symlinks.
/// Returns `None` gracefully when absent, unreadable, symlinked, or malformed.
pub fn read_workers_status(state: &Path) -> Option<WorkersStatusSnapshot> {
    if !state.is_absolute() {
        return None;
    }
    let daemon_dir = verify_existing_dir_chain(state, &["daemon"]).ok()??;
    let path = daemon_dir.join(WORKERS_STATUS_FILE);
    let raw = read_regular_no_follow(&path, MAX_STATUS_FILE_BYTES).ok()??;
    serde_json::from_str(&raw).ok()
}

// ---------------------------------------------------------------- Low-level O_NOFOLLOW & flock Helpers

fn validate_safe_id<'a>(label: &str, raw: &'a str) -> Result<&'a str> {
    if raw.is_empty() || raw.len() > MAX_ID_LEN {
        bail!("{label} must be 1..={MAX_ID_LEN} ASCII characters");
    }
    let bytes = raw.as_bytes();
    if !bytes[0].is_ascii_alphanumeric() {
        bail!("{label} `{raw}` must start with an ASCII letter or digit");
    }
    if !bytes
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || *b == b'-' || *b == b'_')
    {
        bail!("{label} `{raw}` contains invalid characters");
    }
    Ok(raw)
}

fn validate_single_component(part: &str) -> Result<()> {
    if part.is_empty()
        || part == "."
        || part == ".."
        || part.contains('/')
        || part.contains('\\')
        || part.contains('\0')
    {
        bail!("invalid path component `{part}`");
    }
    Ok(())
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

fn verify_existing_dir_chain(root: &Path, rel_parts: &[&str]) -> Result<Option<PathBuf>> {
    if !refuse_symlink_at(root, true)? {
        return Ok(None);
    }
    let mut cur = root.to_path_buf();
    for part in rel_parts {
        validate_single_component(part)?;
        cur.push(part);
        if !refuse_symlink_at(&cur, true)? {
            return Ok(None);
        }
    }
    Ok(Some(cur))
}

fn ensure_real_dir_chain(root: &Path, rel_parts: &[&str]) -> Result<PathBuf> {
    match std::fs::symlink_metadata(root) {
        Ok(meta) if meta.file_type().is_dir() => {}
        Ok(_) => bail!("refusing symlink or non-directory {}", root.display()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(root)
                .with_context(|| format!("create {}", root.display()))?;
        }
        Err(e) => return Err(e).with_context(|| format!("inspect {}", root.display())),
    }
    let mut cur = root.to_path_buf();
    for part in rel_parts {
        validate_single_component(part)?;
        cur.push(part);
        match std::fs::symlink_metadata(&cur) {
            Ok(meta) if meta.file_type().is_dir() => {}
            Ok(_) => bail!("refusing symlink or non-directory {}", cur.display()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                match DirBuilder::new().mode(0o700).create(&cur) {
                    Ok(()) => {}
                    Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
                        let _ = refuse_symlink_at(&cur, true)?;
                    }
                    Err(err) => {
                        return Err(err).with_context(|| format!("create {}", cur.display()))
                    }
                }
            }
            Err(e) => return Err(e).with_context(|| format!("inspect {}", cur.display())),
        }
    }
    Ok(cur)
}

fn read_regular_no_follow(path: &Path, max_bytes: usize) -> Result<Option<String>> {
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
    let mut bytes = Vec::new();
    file.take((max_bytes + 1) as u64)
        .read_to_end(&mut bytes)
        .with_context(|| format!("read {}", path.display()))?;
    if bytes.len() > max_bytes {
        bail!(
            "{} exceeds maximum allowed size ({max_bytes} bytes)",
            path.display()
        );
    }
    let text = String::from_utf8(bytes)
        .with_context(|| format!("{} is not valid UTF-8", path.display()))?;
    Ok(Some(text))
}

fn write_atomic_file_no_follow(dir: &Path, filename: &str, bytes: &[u8]) -> Result<()> {
    validate_single_component(filename)?;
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

struct DirLockGuard {
    file: std::fs::File,
}

impl Drop for DirLockGuard {
    fn drop(&mut self) {
        // SAFETY: `self.file` holds a valid open file descriptor owned by this guard.
        unsafe {
            libc::flock(self.file.as_raw_fd(), libc::LOCK_UN);
        }
    }
}

fn acquire_dir_lock(dir: &Path, lock_filename: &str) -> Result<DirLockGuard> {
    let lock_path = dir.join(lock_filename);
    let _ = refuse_symlink_at(&lock_path, false)?;
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .custom_flags(libc::O_NOFOLLOW)
        .mode(0o600)
        .open(&lock_path)
        .with_context(|| format!("open lock file {}", lock_path.display()))?;
    let meta = file
        .metadata()
        .with_context(|| format!("stat lock file {}", lock_path.display()))?;
    if !meta.file_type().is_file() {
        bail!("refusing non-regular lock file {}", lock_path.display());
    }
    loop {
        // SAFETY: `file` is a valid open file descriptor.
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

// ---------------------------------------------------------------- Tests

#[cfg(test)]
mod tests {
    use std::os::unix::fs::{symlink, PermissionsExt};

    use super::*;

    fn sample_session(slot_id: &str, name: &str) -> SessionSnapshot {
        SessionSnapshot {
            slot_id: slot_id.into(),
            name: name.into(),
            cwd: format!("/tmp/work/{name}"),
            running: true,
            in_turn: false,
            has_open_ask: false,
            has_active_subagent: false,
            transcript_bytes: 1_024,
            last_activity_ms: 0,
            pane_tail_redacted: Some("working...".into()),
            pane_captured_at_ms: None,
            archivable_closed: false,
            recent_turn_finished_at_ms: None,
        }
    }

    #[test]
    fn two_round_pane_fingerprint_prevents_false_positives() {
        let mut engine = PatrolEngine::default();
        let mut s = sample_session("slot-api", "api");
        s.in_turn = true;
        s.pane_tail_redacted = Some("compiling crate moss-core...\n".into());
        s.transcript_bytes = 4_096;

        let t0 = 1_000_000i64;
        s.pane_captured_at_ms = Some(t0);

        // Round 1 (first static sample): MUST NOT alert.
        assert!(
            engine
                .evaluate(t0, std::slice::from_ref(&s), &[])
                .is_empty(),
            "first static sample must never alert"
        );

        // Just before 5m (4m59s): still waiting for Round 2, MUST NOT alert.
        assert!(engine
            .evaluate(
                t0 + STUCK_CHECK_INTERVAL_MS - 1_000,
                std::slice::from_ref(&s),
                &[],
            )
            .is_empty());

        // Stale capture timestamp at t0 + 5m (no live capture occurred): MUST NOT alert.
        assert!(
            engine
                .evaluate(t0 + STUCK_CHECK_INTERVAL_MS, std::slice::from_ref(&s), &[])
                .is_empty(),
            "stale cached capture must never trigger Round 2 stuck alert"
        );

        // Round 2 at t0 + 5m with a genuinely fresh capture -> alerts!
        let t_round2 = t0 + STUCK_CHECK_INTERVAL_MS;
        s.pane_captured_at_ms = Some(t_round2);
        let expected_hash = sha256_hex("compiling crate moss-core...\n".as_bytes());
        let actions = engine.evaluate(t_round2, std::slice::from_ref(&s), &[]);
        assert_eq!(
            actions,
            vec![PatrolAction::SessionStuck {
                slot_id: "slot-api".into(),
                name: "api".into(),
                fingerprint_sha256: expected_hash.clone(),
                stuck_since_ms: t0,
            }]
        );

        // Next tick inside 30m cooldown -> suppressed.
        s.pane_captured_at_ms = Some(t_round2 + 10_000);
        assert!(engine
            .evaluate(t_round2 + 10_000, std::slice::from_ref(&s), &[])
            .is_empty());

        // After 30m cooldown with STALE pane_captured_at_ms (equal to Round 2 capture) -> NO false positive!
        s.pane_captured_at_ms = Some(t_round2);
        let t_after_cooldown = t_round2 + STUCK_ALERT_COOLDOWN_MS;
        assert!(
            engine
                .evaluate(t_after_cooldown, std::slice::from_ref(&s), &[])
                .is_empty(),
            "stale pane_captured_at_ms after cooldown must never trigger false re-alert"
        );

        // Capture taken 5s BEFORE cooldown expiry (`captured_at_ms - last < cooldown`) -> MUST NOT re-trigger once `now_ms - last >= cooldown`!
        s.pane_captured_at_ms = Some(t_after_cooldown - 5_000);
        assert!(
            engine
                .evaluate(t_after_cooldown, std::slice::from_ref(&s), &[])
                .is_empty(),
            "capture taken 5s before cooldown expiry must never re-trigger SessionStuck"
        );

        // Fresh capture after 30m cooldown -> alerts cleanly again!
        s.pane_captured_at_ms = Some(t_after_cooldown);
        let re_alert = engine.evaluate(t_after_cooldown, std::slice::from_ref(&s), &[]);
        assert_eq!(
            re_alert,
            vec![PatrolAction::SessionStuck {
                slot_id: "slot-api".into(),
                name: "api".into(),
                fingerprint_sha256: expected_hash,
                stuck_since_ms: t0,
            }]
        );

        // Non-tmux or failed capture (`pane_tail_redacted == None`) -> clears probe & NEVER alerts!
        let mut no_pane = sample_session("slot-bg", "bg-job");
        no_pane.in_turn = true;
        no_pane.pane_tail_redacted = None;
        no_pane.pane_captured_at_ms = None;
        assert!(engine
            .evaluate(
                t_after_cooldown + 1_000,
                std::slice::from_ref(&no_pane),
                &[]
            )
            .is_empty());
        assert!(engine
            .evaluate(
                t_after_cooldown + 1_000 + STUCK_CHECK_INTERVAL_MS,
                std::slice::from_ref(&no_pane),
                &[],
            )
            .is_empty());
        assert_eq!(engine.status_snapshot().active_stuck_probes, 0);

        // Pane output change resets the two-round timer immediately.
        let t_change = t_after_cooldown + STUCK_CHECK_INTERVAL_MS + 20_000;
        s.pane_tail_redacted = Some("running tests...\n".into());
        s.pane_captured_at_ms = Some(t_change);
        assert!(engine
            .evaluate(t_change, std::slice::from_ref(&s), &[])
            .is_empty());
        s.pane_captured_at_ms = Some(t_change + STUCK_CHECK_INTERVAL_MS - 1);
        assert!(engine
            .evaluate(
                t_change + STUCK_CHECK_INTERVAL_MS - 1,
                std::slice::from_ref(&s),
                &[],
            )
            .is_empty());

        // Transcript growth before 5m also resets the timer even if pane text stays identical.
        let t_tx = t_change + STUCK_CHECK_INTERVAL_MS - 10_000;
        s.transcript_bytes += 512;
        s.pane_captured_at_ms = Some(t_tx);
        assert!(engine
            .evaluate(t_tx, std::slice::from_ref(&s), &[])
            .is_empty());
        s.pane_captured_at_ms = Some(t_change + STUCK_CHECK_INTERVAL_MS + 1_000);
        assert!(engine
            .evaluate(
                t_change + STUCK_CHECK_INTERVAL_MS + 1_000,
                std::slice::from_ref(&s),
                &[],
            )
            .is_empty());

        // Pending `ask` resets stuck detection immediately.
        s.has_open_ask = true;
        s.pane_captured_at_ms = Some(t_tx + STUCK_CHECK_INTERVAL_MS + 10_000);
        assert!(engine
            .evaluate(
                t_tx + STUCK_CHECK_INTERVAL_MS + 10_000,
                std::slice::from_ref(&s),
                &[],
            )
            .is_empty());
        assert_eq!(engine.status_snapshot().active_stuck_probes, 0);
    }

    #[test]
    fn heartbeat_skips_empty_checklist_and_quiet_hours() {
        // Empty, comment-only, header-only, rule-only, and empty checkbox templates -> 0 LLM calls.
        for empty_md in [
            "",
            "   \n\t\n",
            "# Heartbeat\n<!-- Add checklist items here -->\n---\n- [ ]\n* [ ]  \n",
            "---\nactiveHours: 08:00-23:00\n---\n# Routine\n<!-- nothing yet -->\n- [ ]\n",
            "# Heartbeat\nactiveHours: 08:00-23:00\n***\n+ [x]\n",
        ] {
            assert!(
                !has_actionable_heartbeat(empty_md),
                "expected non-actionable for:\n{empty_md}"
            );
            assert!(!should_run_heartbeat(empty_md, None, 12, 0));
        }

        let actionable = "# Heartbeat\n<!-- daily checks -->\n- [ ] Check disk usage\n";
        assert!(has_actionable_heartbeat(actionable));

        // Overnight quiet_hours: 23:00-08:00 suppresses 23:00..07:59 and permits 08:00..22:59.
        let overnight = QuietHours::parse("23:00-08:00").unwrap();
        assert!(overnight.contains_hhmm(23, 0));
        assert!(overnight.contains_hhmm(0, 30));
        assert!(overnight.contains_hhmm(7, 59));
        assert!(!overnight.contains_hhmm(8, 0));
        assert!(!overnight.contains_hhmm(14, 15));
        assert!(!overnight.contains_hhmm(22, 59));

        assert!(!should_run_heartbeat(actionable, Some(&overnight), 23, 0));
        assert!(!should_run_heartbeat(actionable, Some(&overnight), 2, 15));
        assert!(!should_run_heartbeat(actionable, Some(&overnight), 7, 59));
        assert!(should_run_heartbeat(actionable, Some(&overnight), 8, 0));
        assert!(should_run_heartbeat(actionable, Some(&overnight), 22, 59));

        // Same-day quiet_hours: 01:00-06:00.
        let same_day = QuietHours::parse("01:00-06:00").unwrap();
        assert!(!should_run_heartbeat(actionable, Some(&same_day), 1, 0));
        assert!(!should_run_heartbeat(actionable, Some(&same_day), 5, 59));
        assert!(should_run_heartbeat(actionable, Some(&same_day), 0, 59));
        assert!(should_run_heartbeat(actionable, Some(&same_day), 6, 0));

        // `activeHours` header restricts execution outside the active window.
        let with_active = "activeHours: 09:00-18:00\n# Checks\n- [ ] Verify backup status\n";
        assert_eq!(
            parse_heartbeat_active_hours(with_active),
            Some(QuietHours::parse("09:00-18:00").unwrap())
        );
        assert!(!should_run_heartbeat(with_active, None, 8, 59));
        assert!(should_run_heartbeat(with_active, None, 9, 0));
        assert!(should_run_heartbeat(with_active, None, 17, 59));
        assert!(!should_run_heartbeat(with_active, None, 18, 0));

        // Sentinel silence detection.
        for silent in [
            "",
            "   \n",
            "HEARTBEAT_OK",
            "heartbeat_ok.",
            "`HEARTBEAT_OK`",
            "**HEARTBEAT_OK!**",
            "[SILENT]",
            "[[silent]]",
            "NO_REPLY",
            "HEARTBEAT_OK [[silent]]",
            "NO_REPLY [SILENT]\n",
        ] {
            assert!(
                is_heartbeat_ok_or_silent(silent),
                "expected silent sentinel for `{silent}`"
            );
        }
        for loud in [
            "Disk usage on / is 94%",
            "HEARTBEAT_OK but build failed",
            "[SILENT] Error: daemon exited",
        ] {
            assert!(
                !is_heartbeat_ok_or_silent(loud),
                "real alert must not be muted: `{loud}`"
            );
        }
    }

    #[test]
    fn completion_debounce_filters_subagent_false_idle() {
        let mut engine = PatrolEngine::default();
        let mut s = sample_session("slot-web", "web");
        let t0 = 10_000i64;

        // Turn starts.
        s.in_turn = true;
        assert!(engine
            .evaluate(t0, std::slice::from_ref(&s), &[])
            .is_empty());

        // Parent appears idle while waiting on an active subagent -> MUST NOT complete even after 10s.
        s.in_turn = false;
        s.has_active_subagent = true;
        assert!(engine
            .evaluate(t0 + 1_000, std::slice::from_ref(&s), &[])
            .is_empty());
        assert!(engine
            .evaluate(t0 + 12_000, std::slice::from_ref(&s), &[])
            .is_empty());

        // Subagent finishes; parent briefly goes idle, then flips back in_turn at +2s -> cancels!
        s.has_active_subagent = false;
        assert!(engine
            .evaluate(t0 + 13_000, std::slice::from_ref(&s), &[])
            .is_empty());
        s.in_turn = true;
        assert!(engine
            .evaluate(t0 + 15_000, std::slice::from_ref(&s), &[])
            .is_empty());
        s.in_turn = false;
        assert!(engine
            .evaluate(t0 + 16_000, std::slice::from_ref(&s), &[])
            .is_empty());

        // Transcript advances at +3s -> resets 5s debounce timer to t0 + 19_000.
        s.transcript_bytes += 256;
        assert!(engine
            .evaluate(t0 + 19_000, std::slice::from_ref(&s), &[])
            .is_empty());

        // At t0 + 22_000 (only 3s since transcript write): still waiting.
        assert!(engine
            .evaluate(t0 + 22_000, std::slice::from_ref(&s), &[])
            .is_empty());

        // At t0 + 24_000 (full 5s stable idle, unchanged transcript_bytes, no subagent) -> completes!
        let actions = engine.evaluate(t0 + 24_000, std::slice::from_ref(&s), &[]);
        assert_eq!(
            actions,
            vec![PatrolAction::SessionCompleted {
                slot_id: "slot-web".into(),
                name: "web".into(),
                completed_at_ms: t0 + 24_000,
            }]
        );

        // Subsequent idle ticks do not duplicate the completion.
        assert!(engine
            .evaluate(t0 + 30_000, std::slice::from_ref(&s), &[])
            .is_empty());
    }

    #[test]
    fn recent_turn_finished_event_flows_through_debounce_subagent_filter_and_dedups() {
        let mut engine = PatrolEngine::default();
        let mut s = sample_session("slot-fast", "fast");
        let t0 = 50_000i64;

        // Fast <5s turn finishes between ticks while parent waits on an active subagent:
        // must NOT fire while subagent is active, and must NOT lose the completion!
        s.in_turn = false;
        s.has_active_subagent = true;
        s.recent_turn_finished_at_ms = Some(t0 + 1_500);
        assert!(engine
            .evaluate(t0 + 2_000, std::slice::from_ref(&s), &[])
            .is_empty());

        // Subagent clears at t0 + 4_000 (even with recent_turn_finished_at_ms = None):
        // enters the unified 5s debounce candidate instead of losing the turn!
        s.has_active_subagent = false;
        s.recent_turn_finished_at_ms = None;
        assert!(engine
            .evaluate(t0 + 4_000, std::slice::from_ref(&s), &[])
            .is_empty());
        assert!(engine
            .evaluate(
                t0 + 4_000 + COMPLETION_DEBOUNCE_MS - 1,
                std::slice::from_ref(&s),
                &[],
            )
            .is_empty());

        // Completes cleanly after 5s stable idle.
        let done = engine.evaluate(
            t0 + 4_000 + COMPLETION_DEBOUNCE_MS,
            std::slice::from_ref(&s),
            &[],
        );
        assert_eq!(
            done,
            vec![PatrolAction::SessionCompleted {
                slot_id: "slot-fast".into(),
                name: "fast".into(),
                completed_at_ms: t0 + 4_000 + COMPLETION_DEBOUNCE_MS,
            }]
        );

        // Re-feeding the already-observed finish timestamp MUST NOT re-trigger a duplicate candidate.
        s.recent_turn_finished_at_ms = Some(t0 + 1_500);
        let t_repeat = t0 + 20_000;
        assert!(engine
            .evaluate(t_repeat, std::slice::from_ref(&s), &[])
            .is_empty());
        assert!(engine
            .evaluate(
                t_repeat + COMPLETION_DEBOUNCE_MS,
                std::slice::from_ref(&s),
                &[],
            )
            .is_empty());

        // A genuinely newer fast finish event enters debounce and fires once after 5s.
        s.recent_turn_finished_at_ms = Some(t_repeat + 10_000);
        let t_new = t_repeat + 11_000;
        assert!(engine
            .evaluate(t_new, std::slice::from_ref(&s), &[])
            .is_empty());
        s.recent_turn_finished_at_ms = None;
        let done2 = engine.evaluate(
            t_new + COMPLETION_DEBOUNCE_MS,
            std::slice::from_ref(&s),
            &[],
        );
        assert_eq!(
            done2,
            vec![PatrolAction::SessionCompleted {
                slot_id: "slot-fast".into(),
                name: "fast".into(),
                completed_at_ms: t_new + COMPLETION_DEBOUNCE_MS,
            }]
        );
    }

    #[test]
    fn quota_probe_triggers_on_repeated_or_429_failures_with_cooldown() {
        let mut engine = PatrolEngine::default();
        let t0 = 500_000i64;

        // Single non-quota 500 failure does not trigger.
        let single_500 = [QuotaFailureSample {
            slot_id: "s1".into(),
            status: Some(500),
            model: Some("claude-sonnet".into()),
            at_ms: t0 - 10_000,
            is_quota_or_unavailable: false,
        }];
        assert!(engine.evaluate(t0, &[], &single_500).is_empty());

        // Two failures within 5m window trigger QuotaWarning.
        let two_500s = [
            single_500[0].clone(),
            QuotaFailureSample {
                slot_id: "s2".into(),
                status: Some(503),
                model: Some("claude-opus".into()),
                at_ms: t0 - 1_000,
                is_quota_or_unavailable: false,
            },
        ];
        let actions = engine.evaluate(t0, &[], &two_500s);
        assert_eq!(
            actions,
            vec![PatrolAction::QuotaWarning {
                failure_count: 2,
                latest_status: Some(503),
                latest_model: Some("claude-opus".into()),
                window_secs: 300,
            }]
        );

        // Suppressed during 30m cooldown.
        let fresh_429 = [QuotaFailureSample {
            slot_id: "s1".into(),
            status: Some(429),
            model: Some("claude-opus".into()),
            at_ms: t0 + 60_000,
            is_quota_or_unavailable: true,
        }];
        assert!(engine.evaluate(t0 + 60_000, &[], &fresh_429).is_empty());

        // After 30m cooldown expires, a single 429 triggers immediately.
        let t_after = t0 + QUOTA_WARNING_COOLDOWN_MS;
        let after_429 = [QuotaFailureSample {
            slot_id: "s1".into(),
            status: Some(429),
            model: Some("claude-opus".into()),
            at_ms: t_after - 5_000,
            is_quota_or_unavailable: true,
        }];
        let actions = engine.evaluate(t_after, &[], &after_429);
        assert_eq!(
            actions,
            vec![PatrolAction::QuotaWarning {
                failure_count: 1,
                latest_status: Some(429),
                latest_model: Some("claude-opus".into()),
                window_secs: 300,
            }]
        );
    }

    #[test]
    fn idle_archive_emits_once_after_two_hours_for_inactive_sessions() {
        let mut engine = PatrolEngine::default();
        let mut s = sample_session("slot-idle", "old-task");
        s.running = false;
        s.archivable_closed = true;
        s.last_activity_ms = 100_000;
        let two_hours_ms = IDLE_ARCHIVE_SECS * 1_000;

        // Just under 2h -> no archive.
        assert!(engine
            .evaluate(
                s.last_activity_ms + two_hours_ms - 1_000,
                std::slice::from_ref(&s),
                &[],
            )
            .is_empty());

        // Running session OR non-closed (Interrupted) session -> NEVER archives even after 2h.
        let mut running_snap = s.clone();
        running_snap.running = true;
        assert!(engine
            .evaluate(
                running_snap.last_activity_ms + two_hours_ms + 60_000,
                std::slice::from_ref(&running_snap),
                &[],
            )
            .is_empty());

        let mut interrupted_snap = s.clone();
        interrupted_snap.running = false;
        interrupted_snap.archivable_closed = false;
        assert!(engine
            .evaluate(
                interrupted_snap.last_activity_ms + two_hours_ms + 60_000,
                std::slice::from_ref(&interrupted_snap),
                &[],
            )
            .is_empty());

        // Active in_turn or open ask or active subagent -> never archives.
        let mut active_engine = PatrolEngine::default();
        let mut busy = s.clone();
        busy.in_turn = true;
        assert!(active_engine
            .evaluate(
                busy.last_activity_ms + two_hours_ms + 60_000,
                std::slice::from_ref(&busy),
                &[],
            )
            .is_empty());

        s.has_open_ask = true;
        assert!(engine
            .evaluate(
                s.last_activity_ms + two_hours_ms + 60_000,
                std::slice::from_ref(&s),
                &[],
            )
            .is_empty());
        s.has_open_ask = false;

        // Idle >= 2h and closed -> emits ArchiveIdle once.
        let actions = engine.evaluate(
            s.last_activity_ms + two_hours_ms + 120_000,
            std::slice::from_ref(&s),
            &[],
        );
        assert_eq!(
            actions,
            vec![PatrolAction::ArchiveIdle {
                slot_id: "slot-idle".into(),
                name: "old-task".into(),
                idle_secs: IDLE_ARCHIVE_SECS as u64 + 120,
            }]
        );

        // Subsequent ticks do not re-emit while slot stays in the list.
        assert!(engine
            .evaluate(
                s.last_activity_ms + two_hours_ms + 240_000,
                std::slice::from_ref(&s),
                &[],
            )
            .is_empty());
    }

    #[test]
    fn cron_schedule_matching_store_atomic_and_per_minute_dedup() {
        // 5-field matching: */15, ranges, comma lists, dow 7 == 0.
        let every_15 = CronSchedule::parse("*/15 9-17 * * 1-5").unwrap();
        assert!(every_15.matches(0, 9, 10, 12, 1));
        assert!(every_15.matches(45, 17, 10, 12, 5));
        assert!(!every_15.matches(10, 9, 10, 12, 1));
        assert!(!every_15.matches(0, 18, 10, 12, 1));
        assert!(!every_15.matches(0, 9, 10, 12, 0)); // Sunday excluded

        let weekend = CronSchedule::parse("30 10 * * 5-7").unwrap();
        assert!(weekend.matches(30, 10, 1, 1, 5)); // Fri
        assert!(weekend.matches(30, 10, 1, 1, 6)); // Sat
        assert!(weekend.matches(30, 10, 1, 1, 0)); // Sun (7 == 0)
        assert!(weekend.matches(30, 10, 1, 1, 7)); // Sun as 7
        assert!(!weekend.matches(30, 10, 1, 1, 4)); // Thu

        let stepped = CronSchedule::parse("5-35/10 8,20 15 * 1").unwrap();
        assert!(stepped.matches(5, 8, 15, 6, 3)); // dom=15 matches (OR semantics)
        assert!(stepped.matches(25, 20, 2, 6, 1)); // dow=1 matches (OR semantics)
        assert!(!stepped.matches(25, 20, 2, 6, 2)); // neither dom nor dow matches

        // `*/1` is treated as wildcard for POSIX DOM/DOW semantics.
        let mondays_only = CronSchedule::parse("0 9 */1 * 1").unwrap();
        assert!(mondays_only.matches(0, 9, 10, 6, 1));
        assert!(!mondays_only.matches(0, 9, 10, 6, 2));

        let fifteenth_only = CronSchedule::parse("0 9 15 * */1").unwrap();
        assert!(fifteenth_only.matches(0, 9, 15, 6, 3));
        assert!(!fifteenth_only.matches(0, 9, 16, 6, 3));

        for bad in [
            "",
            "* * * *",
            "* * * * * *",
            "60 * * * *",
            "* 24 * * *",
            "* * 0 * *",
            "* * * 13 *",
            "* * * * 8",
            "*/0 * * * *",
            "10-5 * * * *",
            "1,,2 * * * *",
        ] {
            assert!(
                CronSchedule::parse(bad).is_err(),
                "expected invalid cron expression `{bad}`"
            );
        }

        // Atomic CronStore roundtrip, 0o600 permissions, per-minute dedup, and symlink refusal.
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("moss");
        assert!(CronStore::load(&home).unwrap().is_empty());

        let job = CronJob {
            id: "disk-check".into(),
            name: "Disk usage probe".into(),
            schedule: "*/5 * * * *".into(),
            enabled: true,
            mode: CronMode::NoAgent {
                command: vec!["df".into(), "-h".into()],
            },
            target_channel: Some("C0123456789".into()),
            silent_if_empty: true,
            last_run_slot: None,
            last_run_at_ms: None,
            last_output_hash: None,
            trigger: None,
            target: None,
            origin_channel: None,
            origin_thread_ts: None,
            execution: None,
            preflight_cmd: None,
            model: None,
            effort: None,
            max_turns: None,
            timeout_secs: None,
            delivery: None,
            failure_delivery: None,
            active_hours: None,
            catch_up: None,
            workdir: None,
        };
        CronStore::save_atomic(&home, std::slice::from_ref(&job)).unwrap();

        let jobs_path = CronStore::jobs_path(&home);
        let mode = std::fs::symlink_metadata(&jobs_path)
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600, "cron/jobs.json must be 0600, got {mode:o}");

        let loaded = CronStore::load(&home).unwrap();
        assert_eq!(loaded, vec![job.clone()]);

        let dt = CronDateTime {
            minute: 15,
            hour: 10,
            dom: 7,
            month: 12,
            dow: 1,
        };
        let slot = minute_slot(1_765_000_000_000);
        assert_eq!(CronStore::due_jobs(&loaded, dt, slot).len(), 1);

        // Mark executed for `slot` -> same minute slot is skipped, next matching minute runs.
        CronStore::mutate_locked(&home, |jobs| {
            jobs[0].last_run_slot = Some(slot);
            Ok(())
        })
        .unwrap();
        let updated = CronStore::load(&home).unwrap();
        assert!(CronStore::due_jobs(&updated, dt, slot).is_empty());
        assert_eq!(CronStore::due_jobs(&updated, dt, slot + 5).len(), 1);

        // Refuse symlink at cron/jobs.json.
        let decoy = dir.path().join("decoy.json");
        std::fs::write(&decoy, "[]\n").unwrap();
        std::fs::remove_file(&jobs_path).unwrap();
        symlink(&decoy, &jobs_path).unwrap();
        assert!(CronStore::load(&home).is_err());
        assert!(CronStore::save_atomic(&home, &[job]).is_err());
    }

    #[test]
    fn semantic_dedup_suppresses_similar_within_30m_and_allows_distinct_or_expired() {
        let mut cache = SemanticDedupCache::default();
        let t0 = 1_000_000i64;

        // First alert is novel -> deliver.
        assert!(cache.check_and_record(
            "home",
            "2026-12-07T09:15:02Z Disk /var usage at 91% (452GB used)",
            t0,
        ));

        // Same alert 5 minutes later with different timestamp & numbers -> suppressed!
        assert!(!cache.check_and_record(
            "home",
            "2026-12-07T09:20:44Z Disk /var usage at 93% (461GB used)",
            t0 + 300_000,
        ));

        // Distinct alert in the same scope -> delivered!
        assert!(cache.check_and_record(
            "home",
            "09:21:00 Database connection refused on primary replica",
            t0 + 360_000,
        ));

        // Same alert in a different scope -> delivered!
        assert!(cache.check_and_record(
            "other-channel",
            "2026-12-07T09:22:00Z Disk /var usage at 94% (465GB used)",
            t0 + 420_000,
        ));

        // Chinese alert differing only by time & numbers -> suppressed!
        assert!(cache.check_and_record(
            "home",
            "09:15 告警：磁盘 /var 使用率 91%，剩余 48GB",
            t0 + 450_000,
        ));
        assert!(!cache.check_and_record(
            "home",
            "09:25 告警：磁盘 /var 使用率 94%，剩余 32GB",
            t0 + 500_000,
        ));

        // Chinese polarity reversals (正常 vs 异常, 已恢复 vs 未恢复) MUST NOT be falsely suppressed!
        assert!(cache.check_and_record("polarity", "09:15 服务 api 状态正常", t0 + 510_000));
        assert!(
            cache.check_and_record("polarity", "09:20 服务 api 状态异常", t0 + 520_000),
            "Chinese polarity reversal 正常 -> 异常 must stay below Jaccard threshold"
        );
        assert!(cache.check_and_record("recovery", "09:15 数据库连接已恢复", t0 + 530_000));
        assert!(
            cache.check_and_record("recovery", "09:20 数据库连接未恢复", t0 + 540_000),
            "Chinese polarity reversal 已恢复 -> 未恢复 must stay below Jaccard threshold"
        );

        // After 30-minute window expires -> delivered again!
        assert!(cache.check_and_record(
            "home",
            "2026-12-07T09:46:00Z Disk /var usage at 95% (470GB used)",
            t0 + SEMANTIC_DEDUP_WINDOW_MS,
        ));
    }

    #[test]
    fn proactive_notice_queue_atomic_roundtrip_and_symlink_refusal() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path();

        assert!(list_pending_notices(state).unwrap().is_empty());

        let n1 = ProactiveNotice {
            schema: PROACTIVE_NOTICE_SCHEMA,
            id: new_notice_id(1_765_000_001_000),
            kind: ProactiveNoticeKind::SessionStuck,
            title: "Session api looks stuck".into(),
            body: concat!(
                "No output for 5m; token xox",
                "b-1234567890-abcdef123456 redacted"
            )
            .into(),
            target_channel: Some("C0123456789".into()),
            target_thread_ts: Some("1765000001.000100".into()),
            dedup_key: Some("stuck:slot-api".into()),
            created_at_ms: 1_765_000_001_000,
        };
        let n2 = ProactiveNotice {
            schema: PROACTIVE_NOTICE_SCHEMA,
            id: new_notice_id(1_765_000_000_500),
            kind: ProactiveNoticeKind::Cron,
            title: "Cron check".into(),
            body: "Backup completed cleanly".into(),
            target_channel: None,
            target_thread_ts: None,
            dedup_key: None,
            created_at_ms: 1_765_000_000_500,
        };

        let p1 = enqueue_notice(state, &n1).unwrap();
        let _p2 = enqueue_notice(state, &n2).unwrap();

        let mode = std::fs::symlink_metadata(&p1).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "notice file must be 0600, got {mode:o}");

        // Listed in chronological order, with secrets redacted.
        let pending = list_pending_notices(state).unwrap();
        assert_eq!(pending.len(), 2);
        assert_eq!(pending[0].id, n2.id);
        assert_eq!(pending[1].id, n1.id);
        assert!(!pending[1].body.contains("xoxb-"));
        assert!(pending[1].body.contains("[REDACTED]"));

        // Invalid notice IDs and channel/thread values are rejected.
        let mut bad_id = n2.clone();
        bad_id.id = "../escape".into();
        assert!(enqueue_notice(state, &bad_id).is_err());

        let mut bad_ch = n2.clone();
        bad_ch.target_channel = Some("not-a-channel".into());
        assert!(enqueue_notice(state, &bad_ch).is_err());

        // Ack removes notice cleanly and is idempotent.
        assert!(ack_notice(state, &n1.id).unwrap());
        assert!(!ack_notice(state, &n1.id).unwrap());
        assert_eq!(list_pending_notices(state).unwrap().len(), 1);

        // Symlink at target file is skipped by list and refused by enqueue/ack.
        let decoy = dir.path().join("decoy.json");
        std::fs::write(&decoy, "{}\n").unwrap();
        let sym_id = "0000000000001-symlinktest";
        let sym_path = notices_dir(state).join(format!("{sym_id}.json"));
        symlink(&decoy, &sym_path).unwrap();
        assert_eq!(list_pending_notices(state).unwrap().len(), 1);
        assert!(ack_notice(state, sym_id).is_err());
        let mut collide = n2.clone();
        collide.id = sym_id.into();
        assert!(enqueue_notice(state, &collide).is_err());
        assert!(decoy.exists());

        // Symlink at proactive-notices directory itself is refused by all operations.
        let dir2 = tempfile::tempdir().unwrap();
        let state2 = dir2.path().join("state");
        let outside = dir2.path().join("outside");
        std::fs::create_dir_all(state2.join("daemon")).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        symlink(&outside, notices_dir(&state2)).unwrap();
        assert!(enqueue_notice(&state2, &n2).is_err());
        assert!(list_pending_notices(&state2).is_err());
        assert!(ack_notice(&state2, &n2.id).is_err());
    }

    #[test]
    fn patrol_status_snapshot_roundtrip_permissions_and_symlink_safety() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path();

        // Missing file returns None gracefully.
        assert_eq!(read_patrol_status(state), None);

        let mut hourly = [0u32; 24];
        hourly[9] = 3;
        hourly[14] = 7;
        let snap = PatrolStatusSnapshot {
            schema: PATROL_STATUS_SCHEMA,
            updated_at: "2026-12-07T09:15:00Z".into(),
            last_patrol_at: Some("2026-12-07T09:15:00Z".into()),
            quiet_hours_active: false,
            tracked_sessions: 4,
            nudged_count: 2,
            archived_count: 1,
            last_quota_state: "ok".into(),
            hourly_activity: hourly,
            pending_completions: 1,
            active_stuck_probes: 2,
            archived_emitted: 1,
            last_quota_failure_count: 0,
            last_quota_warned_at_ms: None,
            hygiene_reaped_count: 3,
        };
        write_patrol_status(state, &snap).unwrap();

        let path = patrol_status_path(state);
        let mode = std::fs::symlink_metadata(&path)
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600, "patrol-status.json must be 0600, got {mode:o}");

        let loaded = read_patrol_status(state).expect("read written patrol status");
        assert_eq!(loaded, snap);

        // Corrupt JSON returns None gracefully.
        std::fs::write(&path, "{corrupt json").unwrap();
        assert_eq!(read_patrol_status(state), None);

        // Symlink at patrol-status.json is refused on both write and read.
        let decoy = dir.path().join("decoy-patrol.json");
        std::fs::write(&decoy, "keep\n").unwrap();
        std::fs::remove_file(&path).unwrap();
        symlink(&decoy, &path).unwrap();
        assert!(write_patrol_status(state, &snap).is_err());
        assert_eq!(read_patrol_status(state), None);
        assert_eq!(std::fs::read_to_string(&decoy).unwrap(), "keep\n");
    }

    #[test]
    fn workers_status_snapshot_roundtrip_permissions_and_symlink_safety() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path();

        assert_eq!(read_workers_status(state), None);

        let snap = WorkersStatusSnapshot {
            schema: WORKERS_STATUS_SCHEMA,
            updated_at: "2026-12-07T09:16:00Z".into(),
            workers: vec![
                WorkerPoolEntry {
                    channel_id: "C0123456789".into(),
                    channel_name: Some("eng-release".into()),
                    busy: true,
                    remaining_secs: 600,
                    last_active_at: "2026-12-07T09:15:55Z".into(),
                    started_at_ms: Some(1_796_634_900_000),
                },
                WorkerPoolEntry {
                    channel_id: "C0987654321".into(),
                    channel_name: None,
                    busy: false,
                    remaining_secs: 420,
                    last_active_at: "2026-12-07T09:13:00Z".into(),
                    started_at_ms: None,
                },
            ],
        };
        write_workers_status(state, &snap).unwrap();

        let path = workers_status_path(state);
        let mode = std::fs::symlink_metadata(&path)
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(
            mode, 0o600,
            "workers-status.json must be 0600, got {mode:o}"
        );

        let loaded = read_workers_status(state).expect("read written workers status");
        assert_eq!(loaded, snap);

        // Corrupt JSON returns None gracefully.
        std::fs::write(&path, "not-json").unwrap();
        assert_eq!(read_workers_status(state), None);

        // Symlink refusal.
        let decoy = dir.path().join("decoy-workers.json");
        std::fs::write(&decoy, "keep\n").unwrap();
        std::fs::remove_file(&path).unwrap();
        symlink(&decoy, &path).unwrap();
        assert!(write_workers_status(state, &snap).is_err());
        assert_eq!(read_workers_status(state), None);
        assert_eq!(std::fs::read_to_string(&decoy).unwrap(), "keep\n");
    }

    #[test]
    fn semantic_keys_ignore_volatile_heartbeat_timestamps() {
        let mut p1 = PatrolStatusSnapshot {
            updated_at: "2026-12-07T09:00:00Z".into(),
            last_patrol_at: Some("2026-12-07T09:00:00Z".into()),
            tracked_sessions: 2,
            ..PatrolStatusSnapshot::default()
        };
        let p2 = PatrolStatusSnapshot {
            updated_at: "2026-12-07T09:00:05Z".into(),
            last_patrol_at: Some("2026-12-07T09:00:05Z".into()),
            tracked_sessions: 2,
            ..PatrolStatusSnapshot::default()
        };
        assert_eq!(p1.semantic_key(), p2.semantic_key());
        p1.archived_count = 1;
        assert_ne!(p1.semantic_key(), p2.semantic_key());

        let w1 = WorkersStatusSnapshot {
            schema: WORKERS_STATUS_SCHEMA,
            updated_at: "2026-12-07T09:00:00Z".into(),
            workers: vec![WorkerPoolEntry {
                channel_id: "C0123456789".into(),
                channel_name: Some("ops".into()),
                busy: false,
                remaining_secs: 595,
                last_active_at: "2026-12-07T08:59:00Z".into(),
                started_at_ms: Some(1_796_634_000_000),
            }],
        };
        let mut w2 = w1.clone();
        w2.updated_at = "2026-12-07T09:00:05Z".into();
        w2.workers[0].remaining_secs = 590;
        assert_eq!(w1.semantic_key(), w2.semantic_key());
        w2.workers[0].remaining_secs = 539; // crosses minute boundary (10m -> 9m)
        assert_ne!(w1.semantic_key(), w2.semantic_key());
    }

    #[test]
    fn unified_cron_once_session_target_next_fires_and_proposals_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        let home = dir.path().join("moss");
        std::fs::create_dir_all(&state).unwrap();

        // 1. Legacy 5-field jobs.json without trigger/target/origin deserializes losslessly.
        let cron_dir = CronStore::dir(&home);
        std::fs::create_dir_all(&cron_dir).unwrap();
        std::fs::write(
            CronStore::jobs_path(&home),
            r#"{
              "schema": 1,
              "jobs": [{
                "id": "legacy-job",
                "name": "Legacy check",
                "schedule": "0 9 * * *",
                "enabled": true,
                "mode": { "type": "agent", "prompt": "check status" },
                "target_channel": "C0TEAM001"
              }]
            }"#,
        )
        .unwrap();
        let legacy = CronStore::load(&home).unwrap();
        assert_eq!(legacy.len(), 1);
        assert_eq!(
            legacy[0].effective_trigger(),
            CronTrigger::Recurring {
                schedule: "0 9 * * *".into()
            }
        );
        assert_eq!(
            legacy[0].effective_target(),
            CronTarget::Slack {
                channel_id: Some("C0TEAM001".into())
            }
        );

        // 2. next_fire_times returns 3 monotonically increasing matching timestamps.
        let sched = CronSchedule::parse("*/15 * * * *").unwrap();
        let base_ms = 1_765_768_800_000i64;
        let fires = next_fire_times(&sched, base_ms, 3);
        assert_eq!(fires.len(), 3);
        assert!(fires[0] > base_ms);
        assert_eq!(fires[1] - fires[0], 15 * 60_000);
        assert_eq!(fires[2] - fires[1], 15 * 60_000);

        // 3. Once trigger due evaluation + 24h auto-prune.
        let once_job = CronJob {
            id: "once-ci".into(),
            name: "Re-check CI".into(),
            schedule: String::new(),
            enabled: true,
            mode: CronMode::Agent {
                prompt: "Verify build status".into(),
            },
            target_channel: None,
            silent_if_empty: true,
            last_run_slot: None,
            last_run_at_ms: None,
            last_output_hash: None,
            trigger: Some(CronTrigger::Once {
                run_at_ms: 10_000,
                completed_at_ms: None,
            }),
            target: Some(CronTarget::Session {
                slot_id: "01JEXAMPLE0000000000000001".into(),
            }),
            origin_channel: Some("D0OWNER01".into()),
            origin_thread_ts: Some("1765000001.000100".into()),
            execution: None,
            preflight_cmd: None,
            model: None,
            effort: None,
            max_turns: None,
            timeout_secs: None,
            delivery: None,
            failure_delivery: None,
            active_hours: None,
            catch_up: None,
            workdir: None,
        };
        once_job.validate().unwrap();
        let dt = CronDateTime::from_local_unix_ms(10_000);
        assert!(CronStore::due_jobs_at(std::slice::from_ref(&once_job), 9_999, dt, 0).is_empty());
        assert_eq!(
            CronStore::due_jobs_at(std::slice::from_ref(&once_job), 10_000, dt, 0).len(),
            1
        );

        let mut list = vec![CronJob {
            trigger: Some(CronTrigger::Once {
                run_at_ms: 10_000,
                completed_at_ms: Some(10_000),
            }),
            ..once_job.clone()
        }];
        assert_eq!(
            CronStore::prune_completed_once(&mut list, 10_000 + 60_000),
            0
        );
        assert_eq!(list.len(), 1);
        assert_eq!(
            CronStore::prune_completed_once(&mut list, 10_000 + ONCE_CRON_PRUNE_AFTER_MS),
            1
        );
        assert!(list.is_empty());

        // 4. CronProposalStore: propose -> list -> approve adds job to CronStore -> replay rejected.
        let prop = propose_cron(
            &state,
            CronProposal {
                schema: CRON_PROPOSAL_SCHEMA,
                id: String::new(),
                name: "Morning standup".into(),
                trigger: CronTrigger::Recurring {
                    schedule: "30 9 * * 1-5".into(),
                },
                target: CronTarget::Session {
                    slot_id: "moss".into(),
                },
                prompt: "Summarize open items".into(),
                proposed_by: "moss".into(),
                origin_channel: Some("D0OWNER01".into()),
                origin_thread_ts: None,
                next_fires: Vec::new(),
                created_at_ms: base_ms,
                status: CronProposalStatus::Pending,
                decided_by: None,
                decided_at_ms: None,
                created_job_id: None,
            },
        )
        .unwrap();
        assert_eq!(prop.next_fires.len(), 3);
        let pending = list_pending_cron_proposals(&state).unwrap();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].id, prop.id);

        let (approved, created_job) =
            decide_cron_proposal(&state, &home, &prop.id, true, "U0OWNER").unwrap();
        assert_eq!(approved.status, CronProposalStatus::Approved);
        let job = created_job.expect("approved proposal creates CronJob");
        assert!(matches!(job.mode, CronMode::Agent { .. }));
        assert_eq!(approved.created_job_id.as_deref(), Some(job.id.as_str()));
        assert!(list_pending_cron_proposals(&state).unwrap().is_empty());
        assert!(CronStore::load(&home)
            .unwrap()
            .iter()
            .any(|j| j.id == job.id));

        // Re-deciding an already approved proposal fails closed.
        assert!(decide_cron_proposal(&state, &home, &prop.id, false, "U0OWNER").is_err());

        // Rejecting a proposal does NOT add a CronJob.
        let prop2 = propose_cron(
            &state,
            CronProposal {
                schema: CRON_PROPOSAL_SCHEMA,
                id: String::new(),
                name: "Noisy check".into(),
                trigger: CronTrigger::Once {
                    run_at_ms: base_ms + 600_000,
                    completed_at_ms: None,
                },
                target: CronTarget::Slack { channel_id: None },
                prompt: "Check again".into(),
                proposed_by: "moss".into(),
                origin_channel: None,
                origin_thread_ts: None,
                next_fires: Vec::new(),
                created_at_ms: base_ms,
                status: CronProposalStatus::Pending,
                decided_by: None,
                decided_at_ms: None,
                created_job_id: None,
            },
        )
        .unwrap();
        let (rejected, maybe_job) =
            decide_cron_proposal(&state, &home, &prop2.id, false, "U0OWNER").unwrap();
        assert_eq!(rejected.status, CronProposalStatus::Rejected);
        assert!(maybe_job.is_none());
    }

    #[test]
    fn cron_execution_schema_helpers_active_hours_and_catch_up() {
        // 1. Legacy JSON without new fields uses safe defaults.
        let legacy_json = r#"{
            "id": "legacy-brief",
            "name": "Morning brief",
            "schedule": "0 9 * * *",
            "enabled": true,
            "mode": { "type": "agent", "prompt": "Summarize status" }
        }"#;
        let legacy: CronJob = serde_json::from_str(legacy_json).unwrap();
        legacy.validate().unwrap();
        assert_eq!(legacy.effective_execution(), CronExecution::LegacySession);
        assert_eq!(legacy.effective_delivery(), CronDelivery::Slack);
        assert_eq!(
            legacy.effective_failure_delivery(),
            CronFailureDelivery::Local
        );
        assert_eq!(legacy.effective_catch_up(), CronCatchUpPolicy::Skip);
        assert_eq!(legacy.effective_max_turns(), 8);
        assert_eq!(legacy.effective_timeout_secs(), 120);

        // 2. Full OS-native job serialization roundtrip + clamping helpers.
        let mut rich = legacy.clone();
        rich.id = "two-stage-watch".into();
        rich.execution = Some(CronExecution::TwoStage);
        rich.preflight_cmd = Some(vec!["git".into(), "status".into(), "--short".into()]);
        rich.model = Some("claude-haiku-4-5".into());
        rich.effort = Some("low".into());
        rich.max_turns = Some(99);
        rich.timeout_secs = Some(2);
        rich.delivery = Some(CronDelivery::Brain);
        rich.failure_delivery = Some(CronFailureDelivery::OwnerDm);
        rich.active_hours = Some("08:00-22:00".into());
        rich.catch_up = Some(CronCatchUpPolicy::RunOnce);
        rich.workdir = Some("/tmp/repo".into());
        rich.validate().unwrap();
        assert_eq!(rich.effective_execution(), CronExecution::TwoStage);
        assert_eq!(rich.effective_delivery(), CronDelivery::Brain);
        assert_eq!(
            rich.effective_failure_delivery(),
            CronFailureDelivery::OwnerDm
        );
        assert_eq!(rich.effective_catch_up(), CronCatchUpPolicy::RunOnce);
        assert_eq!(rich.effective_max_turns(), 32);
        assert_eq!(rich.effective_timeout_secs(), 10);

        rich.max_turns = Some(0);
        rich.timeout_secs = Some(9_999);
        assert_eq!(rich.effective_max_turns(), 1);
        assert_eq!(rich.effective_timeout_secs(), 600);

        let serialized = serde_json::to_string(&rich).unwrap();
        assert!(serialized.contains(r#""execution":"two_stage""#));
        assert!(serialized.contains(r#""delivery":"brain""#));
        assert!(serialized.contains(r#""failure_delivery":"owner_dm""#));
        assert!(serialized.contains(r#""catch_up":"run_once""#));
        let roundtrip: CronJob = serde_json::from_str(&serialized).unwrap();
        assert_eq!(roundtrip, rich);

        // Invalid active_hours or empty preflight_cmd fail validation.
        let mut bad_window = rich.clone();
        bad_window.active_hours = Some("08:00-08:00".into());
        assert!(bad_window.validate().is_err());

        let mut bad_cmd = rich.clone();
        bad_cmd.preflight_cmd = Some(Vec::new());
        assert!(bad_cmd.validate().is_err());

        // 3. is_within_active_hours: daytime, overnight, and malformed inputs.
        assert!(is_within_active_hours("08:00-22:00", 8, 0));
        assert!(is_within_active_hours("08:00-22:00", 21, 59));
        assert!(!is_within_active_hours("08:00-22:00", 22, 0));
        assert!(!is_within_active_hours("08:00-22:00", 7, 59));

        assert!(is_within_active_hours("22:00-06:00", 22, 0));
        assert!(is_within_active_hours("22:00-06:00", 2, 30));
        assert!(is_within_active_hours("22:00-06:00", 5, 59));
        assert!(!is_within_active_hours("22:00-06:00", 6, 0));
        assert!(!is_within_active_hours("22:00-06:00", 14, 0));

        assert!(!is_within_active_hours("bad", 12, 0));
        assert!(!is_within_active_hours("08:00-22:00", 24, 0));

        // 4. due_jobs_at respects active_hours.
        let mut daytime_job = legacy.clone();
        daytime_job.schedule = "0 * * * *".into();
        daytime_job.active_hours = Some("08:00-22:00".into());
        let dt_inside = CronDateTime {
            minute: 0,
            hour: 10,
            dom: 10,
            month: 12,
            dow: 4,
        };
        let dt_outside = CronDateTime {
            minute: 0,
            hour: 23,
            dom: 10,
            month: 12,
            dow: 4,
        };
        assert_eq!(
            CronStore::due_jobs_at(std::slice::from_ref(&daytime_job), 0, dt_inside, 5000).len(),
            1
        );
        assert!(
            CronStore::due_jobs_at(std::slice::from_ref(&daytime_job), 0, dt_outside, 5000)
                .is_empty()
        );

        // 5. CronCatchUpPolicy::RunOnce catches missed ticks within 24h using real local slots.
        let base_ms = 1_765_768_800_000i64;
        let base_slot = minute_slot(base_ms);
        let missed_slot = base_slot + 10;
        let missed_dt = CronDateTime::from_local_minute_slot(missed_slot);
        let wake_slot = missed_slot + 15;
        let wake_ms = wake_slot * 60_000;
        let wake_dt = CronDateTime::from_local_minute_slot(wake_slot);

        let mut catchup_job = legacy.clone();
        catchup_job.schedule = format!("{} {} * * *", missed_dt.minute, missed_dt.hour);
        catchup_job.last_run_slot = Some(base_slot);

        // Skip policy does not fire at wake_slot (15 minutes after scheduled minute).
        catchup_job.catch_up = Some(CronCatchUpPolicy::Skip);
        assert!(CronStore::due_jobs_at(
            std::slice::from_ref(&catchup_job),
            wake_ms,
            wake_dt,
            wake_slot,
        )
        .is_empty());

        // RunOnce fires once when a scheduled tick was missed within 24h!
        catchup_job.catch_up = Some(CronCatchUpPolicy::RunOnce);
        assert_eq!(
            CronStore::due_jobs_at(
                std::slice::from_ref(&catchup_job),
                wake_ms,
                wake_dt,
                wake_slot,
            )
            .len(),
            1
        );

        // Once recorded at wake_slot, same slot does not double-fire.
        catchup_job.last_run_slot = Some(wake_slot);
        assert!(CronStore::due_jobs_at(
            std::slice::from_ref(&catchup_job),
            wake_ms,
            wake_dt,
            wake_slot,
        )
        .is_empty());

        // Lookback cap: a tick missed > 24h (1,440 minutes) ago does NOT trigger catch-up.
        let mut stale_job = legacy.clone();
        stale_job.schedule = format!(
            "{} {} {} {} *",
            missed_dt.minute, missed_dt.hour, missed_dt.dom, missed_dt.month
        );
        stale_job.catch_up = Some(CronCatchUpPolicy::RunOnce);
        stale_job.last_run_slot = Some(base_slot);
        let way_later_slot = missed_slot + CRON_CATCH_UP_MAX_LOOKBACK_MINS + 30;
        let way_later_ms = way_later_slot * 60_000;
        let way_later_dt = CronDateTime::from_local_minute_slot(way_later_slot);
        assert!(CronStore::due_jobs_at(
            std::slice::from_ref(&stale_job),
            way_later_ms,
            way_later_dt,
            way_later_slot,
        )
        .is_empty());
    }

    #[test]
    fn cron_state_store_roundtrip_limits_validation_and_extractor() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("moss");

        // 1. Missing state returns clean empty defaults without creating directories.
        let empty = CronStateStore::load(&home, "repo-watcher").unwrap();
        assert_eq!(empty.schema, CRON_STATE_SCHEMA);
        assert_eq!(empty.job_id, "repo-watcher");
        assert_eq!(empty.run_count, 0);
        assert_eq!(empty.cursor, serde_json::json!({}));
        assert_eq!(empty.last_preflight_hash, None);
        assert_eq!(empty.notes, None);

        // 2. Save -> load roundtrip + 0600 permissions.
        let saved = CronJobState {
            schema: CRON_STATE_SCHEMA,
            job_id: "repo-watcher".into(),
            updated_at_ms: 1_765_800_000_000,
            run_count: 4,
            last_preflight_hash: Some("abcdef0123456789".into()),
            cursor: serde_json::json!({"last_pr": 42, "seen": ["a", "b"]}),
            notes: Some("clean".into()),
        };
        CronStateStore::save(&home, &saved).unwrap();
        let path = CronStateStore::state_path(&home, "repo-watcher").unwrap();
        let mode = std::fs::symlink_metadata(&path)
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600, "cron state file must be 0600, got {mode:o}");
        assert_eq!(CronStateStore::load(&home, "repo-watcher").unwrap(), saved);

        // 3. Enforce CRON_STATE_MAX_BYTES (8 KiB).
        let oversized = CronJobState {
            notes: Some("x".repeat(CRON_STATE_MAX_BYTES + 64)),
            ..saved.clone()
        };
        assert!(CronStateStore::save(&home, &oversized).is_err());

        // 4. Reject invalid job_id / path traversal.
        for bad_id in [
            "",
            "../escape",
            "a/b",
            "job\0x",
            "-leading-dash",
            "has space",
        ] {
            assert!(CronStateStore::state_path(&home, bad_id).is_err());
            assert!(CronStateStore::load(&home, bad_id).is_err());
            assert!(CronStateStore::delete(&home, bad_id).is_err());
        }

        // 5. Delete removes state file and is idempotent.
        CronStateStore::delete(&home, "repo-watcher").unwrap();
        assert!(!path.exists());
        CronStateStore::delete(&home, "repo-watcher").unwrap();
        assert_eq!(
            CronStateStore::load(&home, "repo-watcher")
                .unwrap()
                .run_count,
            0
        );

        // 6. Symlink refusal at state file.
        let decoy = dir.path().join("decoy-state.json");
        std::fs::write(&decoy, "{}\n").unwrap();
        symlink(&decoy, &path).unwrap();
        assert!(CronStateStore::load(&home, "repo-watcher").is_err());
        assert!(CronStateStore::save(&home, &saved).is_err());
        assert!(CronStateStore::delete(&home, "repo-watcher").is_err());

        // 7. extract_cron_state_block handles normal, silent, multiline, invalid, and multi-block cases.
        let (clean, state) = extract_cron_state_block("Plain alert without state");
        assert_eq!(clean, "Plain alert without state");
        assert_eq!(state, None);

        let (clean, state) = extract_cron_state_block(
            "Alert: 2 build failures\n\n<cron_state>\n{\n  \"last_build\": 108\n}\n</cron_state>\n",
        );
        assert_eq!(clean, "Alert: 2 build failures");
        assert_eq!(state, Some(serde_json::json!({"last_build": 108})));

        let (clean, state) =
            extract_cron_state_block("HEARTBEAT_OK\n<cron_state>{\"cursor\":\"c1\"}</cron_state>");
        assert_eq!(clean, "HEARTBEAT_OK");
        assert!(is_heartbeat_ok_or_silent(&clean));
        assert_eq!(state, Some(serde_json::json!({"cursor": "c1"})));

        let (clean, state) = extract_cron_state_block("<cron_state>{\"only\":true}</cron_state>");
        assert!(clean.is_empty());
        assert!(is_heartbeat_ok_or_silent(&clean));
        assert_eq!(state, Some(serde_json::json!({"only": true})));

        let (clean, state) =
            extract_cron_state_block("Line 1\n<cron_state>{\"a\":1}</cron_state>\nLine 2");
        assert_eq!(clean, "Line 1\nLine 2");
        assert_eq!(state, Some(serde_json::json!({"a": 1})));

        // Non-object JSON or malformed JSON inside tag is ignored.
        let (clean, state) = extract_cron_state_block("Note <cron_state>[1,2,3]</cron_state>");
        assert_eq!(clean, "Note <cron_state>[1,2,3]</cron_state>");
        assert_eq!(state, None);

        let (clean, state) = extract_cron_state_block(
            "Use <cron_state>not-json</cron_state> format.\n<cron_state>{\"ok\":1}</cron_state>",
        );
        assert_eq!(clean, "Use <cron_state>not-json</cron_state> format.");
        assert_eq!(state, Some(serde_json::json!({"ok": 1})));
    }

    #[test]
    fn stuck_probe_caps_alerts_per_episode_and_resets_on_progress() {
        let mut engine = PatrolEngine::default();
        let base_ms: i64 = 1_700_000_000_000;
        let interval = engine.config.stuck_check_interval_ms;
        let cooldown = engine.config.stuck_alert_cooldown_ms;
        let snap = |now: i64, text: &str, bytes: u64| {
            let mut s = sample_session("slot-cap", "worker-cap");
            s.in_turn = true;
            s.last_activity_ms = now;
            s.pane_tail_redacted = Some(text.into());
            s.pane_captured_at_ms = Some(now);
            s.transcript_bytes = bytes;
            s
        };

        assert!(engine
            .evaluate(base_ms, &[snap(base_ms, "stuck frame", 100)], &[])
            .is_empty());

        let mut t = base_ms + interval + 1_000;
        let mut fired = 0u32;
        for _ in 0..6 {
            let acts = engine.evaluate(t, &[snap(t, "stuck frame", 100)], &[]);
            if acts
                .iter()
                .any(|a| matches!(a, PatrolAction::SessionStuck { .. }))
            {
                fired += 1;
            }
            t += cooldown + 1_000;
        }
        assert_eq!(
            fired, MAX_STUCK_ALERTS_PER_EPISODE,
            "continuous stuck episode must cap escalations at MAX_STUCK_ALERTS_PER_EPISODE"
        );

        assert!(engine
            .evaluate(t, &[snap(t, "new frame", 200)], &[])
            .is_empty());
        t += interval + 1_000;
        let acts = engine.evaluate(t, &[snap(t, "new frame", 200)], &[]);
        assert!(
            acts.iter()
                .any(|a| matches!(a, PatrolAction::SessionStuck { .. })),
            "fresh stuck episode after progress must alert again"
        );
    }

    #[test]
    fn watchdog_stale_notice_kind_serializes_snake_case() {
        let raw = serde_json::to_string(&ProactiveNoticeKind::WatchdogStale).unwrap();
        assert_eq!(raw, "\"watchdog_stale\"");
        let parsed: ProactiveNoticeKind = serde_json::from_str(&raw).unwrap();
        assert_eq!(parsed, ProactiveNoticeKind::WatchdogStale);
    }

    fn sample_hygiene_slot(
        slot_id: &str,
        name: &str,
        status: HygieneSlotStatus,
        last_active_ms: i64,
    ) -> HygieneSlotInput {
        HygieneSlotInput {
            slot_id: slot_id.into(),
            name: name.into(),
            status,
            is_moss: false,
            is_archived: false,
            busy: false,
            has_open_ask: false,
            has_attention: false,
            has_active_subagent: false,
            has_active_scheduled_task: false,
            is_attached: false,
            is_watchdog_holder: false,
            last_active_ms,
            parent_slot_id: None,
        }
    }

    #[test]
    fn is_ephemeral_run_name_classifies_dated_markers_and_persistent_names() {
        for ephemeral in [
            "engage-run-20261220-080010",
            "daily-job-20261220-080010",
            "daily-20261220",
            "report_20261201",
            "20261220",
            "sync.20261201/batch",
            "task 20261201",
            "worker-run-2026-12-19",
            "2026-12-20_export",
            "metrics-daily-job",
            "METRICS_DAILY_JOB",
            "cleanup-daily-job-east",
            "batch-ephemeral-worker",
            "batch_ephemeral_worker",
            "audit-oneshot-run",
            "audit-one-shot-run",
        ] {
            assert!(
                is_ephemeral_run_name(ephemeral),
                "expected `{ephemeral}` to be classified as ephemeral"
            );
        }

        for persistent in [
            "",
            "   ",
            "watchdog-24h",
            "180-watchdog",
            "social-publish",
            "agent-leader",
            "api-server",
            "app-server",
            "leader-a",
            "v2026",
            "v20261220",
            "job-202612201",
            "job-20261301",
            "job-20260015",
            "job-20261200",
            "job-20261232",
            "job-19991231",
            "v2026-12-20",
            "job-2026-12-200",
            "job-2026-13-01",
            "job-2026-00-10",
            "job-2026-12-00",
            "job-2026-12-32",
        ] {
            assert!(
                !is_ephemeral_run_name(persistent),
                "expected `{persistent}` to remain persistent"
            );
        }
    }

    #[test]
    fn session_hygiene_archives_superseded_moss_closed_and_interrupted_slots() {
        let mut engine = SessionHygieneEngine::default();
        let now_ms: i64 = 1_800_000_000_000;
        let hour = 3_600_000i64;

        let mut moss_live = sample_hygiene_slot(
            "moss-live",
            "moss",
            HygieneSlotStatus::Running,
            now_ms - 100 * hour,
        );
        moss_live.is_moss = true;

        // Dead Moss interrupted only 5 minutes ago: immediately archived because another Moss is running.
        let mut moss_dead = sample_hygiene_slot(
            "moss-dead",
            "moss",
            HygieneSlotStatus::Interrupted,
            now_ms - 300_000,
        );
        moss_dead.is_moss = true;

        // Closed slot idle >= 2h -> ArchiveStaleClosed.
        let closed_stale = sample_hygiene_slot(
            "closed-1",
            "app-server",
            HygieneSlotStatus::Closed,
            now_ms - 3 * hour,
        );
        // Closed slot idle 1h -> untouched.
        let closed_fresh = sample_hygiene_slot(
            "closed-2",
            "app-server",
            HygieneSlotStatus::Closed,
            now_ms - hour,
        );
        // Closed slot with open ask -> untouched.
        let mut closed_ask = sample_hygiene_slot(
            "closed-3",
            "app-server",
            HygieneSlotStatus::Closed,
            now_ms - 5 * hour,
        );
        closed_ask.has_open_ask = true;

        // Live parent for interrupted child.
        let leader = sample_hygiene_slot(
            "leader-a",
            "leader-a",
            HygieneSlotStatus::Running,
            now_ms - hour,
        );

        // Interrupted slot idle >= 72h with live parent -> ArchiveStaleInterrupted + ParentLifecycleNudge.
        let mut int_stale = sample_hygiene_slot(
            "int-1",
            "worker-run-20261219",
            HygieneSlotStatus::Interrupted,
            now_ms - 73 * hour,
        );
        int_stale.parent_slot_id = Some("leader-a".into());

        // Interrupted slot idle 48h (< 72h) -> untouched.
        let int_fresh = sample_hygiene_slot(
            "int-2",
            "api-server",
            HygieneSlotStatus::Interrupted,
            now_ms - 48 * hour,
        );

        // Already archived slot -> ignored.
        let mut already_archived = sample_hygiene_slot(
            "arch-1",
            "old-job",
            HygieneSlotStatus::Closed,
            now_ms - 200 * hour,
        );
        already_archived.is_archived = true;

        let slots = vec![
            moss_live,
            moss_dead,
            closed_stale,
            closed_fresh,
            closed_ask,
            leader,
            int_stale,
            int_fresh,
            already_archived,
        ];

        let actions = engine.evaluate(now_ms, &slots);
        assert!(actions.contains(&HygieneAction::ArchiveSupersededMoss {
            slot_id: "moss-dead".into(),
        }));
        assert!(!actions.iter().any(|a| matches!(
            a,
            HygieneAction::ArchiveSupersededMoss { slot_id } if slot_id == "moss-live"
        )));
        assert!(actions.contains(&HygieneAction::ArchiveStaleClosed {
            slot_id: "closed-1".into(),
            name: "app-server".into(),
            idle_secs: 3 * 3600,
        }));
        assert!(!actions.iter().any(|a| matches!(
            a,
            HygieneAction::ArchiveStaleClosed { slot_id, .. } if slot_id == "closed-2" || slot_id == "closed-3"
        )));
        assert!(actions.contains(&HygieneAction::ArchiveStaleInterrupted {
            slot_id: "int-1".into(),
            name: "worker-run-20261219".into(),
            idle_secs: 73 * 3600,
        }));
        assert!(actions.contains(&HygieneAction::ParentLifecycleNudge {
            parent_slot_id: "leader-a".into(),
            leaked_children: vec![LeakedChildSummary {
                slot_id: "int-1".into(),
                name: "worker-run-20261219".into(),
                idle_secs: 73 * 3600,
                kind: "archived_interrupted".into(),
            }],
        }));

        // Immediate re-evaluation does not duplicate any archive or parent nudge action.
        assert!(engine.evaluate(now_ms + 60_000, &slots).is_empty());

        // When no running Moss exists, a dead Moss waits for superseded_moss_idle_secs (24h).
        let mut engine2 = SessionHygieneEngine::default();
        let mut solo_dead_moss = sample_hygiene_slot(
            "moss-solo-dead",
            "moss",
            HygieneSlotStatus::Closed,
            now_ms - 12 * hour,
        );
        solo_dead_moss.is_moss = true;
        assert!(engine2
            .evaluate(now_ms, &[solo_dead_moss.clone()])
            .is_empty());
        assert_eq!(
            engine2.evaluate(now_ms + 13 * hour, &[solo_dead_moss]),
            vec![HygieneAction::ArchiveSupersededMoss {
                slot_id: "moss-solo-dead".into(),
            }]
        );
    }

    #[test]
    fn session_hygiene_reap_respects_all_seven_protection_guards() {
        let now_ms: i64 = 1_800_000_000_000;
        let idle_30h = now_ms - 30 * 3_600_000;

        let make_ephemeral = |id: &str| {
            sample_hygiene_slot(
                id,
                "daily-job-20261220-080010",
                HygieneSlotStatus::Running,
                idle_30h,
            )
        };

        let mut s_busy = make_ephemeral("guard-busy");
        s_busy.busy = true;
        let mut s_ask = make_ephemeral("guard-ask");
        s_ask.has_open_ask = true;
        let mut s_attn = make_ephemeral("guard-attn");
        s_attn.has_attention = true;
        let mut s_sub = make_ephemeral("guard-sub");
        s_sub.has_active_subagent = true;
        let mut s_sched = make_ephemeral("guard-sched");
        s_sched.has_active_scheduled_task = true;
        let mut s_attached = make_ephemeral("guard-attached");
        s_attached.is_attached = true;
        let mut s_watchdog = make_ephemeral("guard-watchdog");
        s_watchdog.is_watchdog_holder = true;

        let mut s_reapable = make_ephemeral("reap-ok");
        s_reapable.parent_slot_id = Some("leader-a".into());

        // Persistent running session without parent is never reaped even when idle > 24h.
        let s_persistent = sample_hygiene_slot(
            "persistent-1",
            "app-server",
            HygieneSlotStatus::Running,
            now_ms - 96 * 3_600_000,
        );

        let leader = sample_hygiene_slot(
            "leader-a",
            "leader-a",
            HygieneSlotStatus::Running,
            now_ms - 60_000,
        );

        let slots = vec![
            s_busy,
            s_ask,
            s_attn,
            s_sub,
            s_sched,
            s_attached,
            s_watchdog,
            s_reapable,
            s_persistent,
            leader,
        ];

        let mut engine = SessionHygieneEngine::default();
        let actions = engine.evaluate(now_ms, &slots);
        assert_eq!(
            actions,
            vec![
                HygieneAction::ReapExpiredEphemeral {
                    slot_id: "reap-ok".into(),
                    name: "daily-job-20261220-080010".into(),
                    idle_secs: 30 * 3600,
                    parent_slot_id: Some("leader-a".into()),
                },
                HygieneAction::ParentLifecycleNudge {
                    parent_slot_id: "leader-a".into(),
                    leaked_children: vec![LeakedChildSummary {
                        slot_id: "reap-ok".into(),
                        name: "daily-job-20261220-080010".into(),
                        idle_secs: 30 * 3600,
                        kind: "reaped_ephemeral".into(),
                    }],
                },
            ]
        );
    }

    #[test]
    fn session_hygiene_abandoned_child_and_parent_nudge_cooldown_and_liveness() {
        let now_ms: i64 = 1_800_000_000_000;
        let hour = 3_600_000i64;
        let mut engine = SessionHygieneEngine::default();

        let leader_live = sample_hygiene_slot(
            "leader-a",
            "leader-a",
            HygieneSlotStatus::Running,
            now_ms - hour,
        );
        let leader_dead = sample_hygiene_slot(
            "leader-dead",
            "leader-dead",
            HygieneSlotStatus::Interrupted,
            now_ms - 2 * hour,
        );

        // Non-ephemeral running child idle 50h (>= 48h) under live parent -> abandoned_idle nudge.
        let mut child_a = sample_hygiene_slot(
            "child-a",
            "app-server",
            HygieneSlotStatus::Running,
            now_ms - 50 * hour,
        );
        child_a.parent_slot_id = Some("leader-a".into());

        // Abandoned child whose parent is NOT running -> no nudge emitted for dead parent.
        let mut child_orphan = sample_hygiene_slot(
            "child-orphan",
            "worker-b",
            HygieneSlotStatus::Running,
            now_ms - 50 * hour,
        );
        child_orphan.parent_slot_id = Some("leader-dead".into());

        // Abandoned child owned by logical "moss" root -> allowed.
        let mut child_moss = sample_hygiene_slot(
            "child-moss",
            "worker-c",
            HygieneSlotStatus::Running,
            now_ms - 50 * hour,
        );
        child_moss.parent_slot_id = Some("moss".into());

        let slots = vec![leader_live, leader_dead, child_a, child_orphan, child_moss];
        let first = engine.evaluate(now_ms, &slots);
        assert_eq!(
            first,
            vec![
                HygieneAction::ParentLifecycleNudge {
                    parent_slot_id: "leader-a".into(),
                    leaked_children: vec![LeakedChildSummary {
                        slot_id: "child-a".into(),
                        name: "app-server".into(),
                        idle_secs: 50 * 3600,
                        kind: "abandoned_idle".into(),
                    }],
                },
                HygieneAction::ParentLifecycleNudge {
                    parent_slot_id: "moss".into(),
                    leaked_children: vec![LeakedChildSummary {
                        slot_id: "child-moss".into(),
                        name: "worker-c".into(),
                        idle_secs: 50 * 3600,
                        kind: "abandoned_idle".into(),
                    }],
                },
            ]
        );

        // Within 24h cooldown (e.g. +23h): suppressed.
        assert!(engine.evaluate(now_ms + 23 * hour, &slots).is_empty());

        // At +24h cooldown boundary: fires again cleanly.
        let second = engine.evaluate(now_ms + 24 * hour, &slots);
        assert_eq!(second.len(), 2);
        assert!(matches!(
            &second[0],
            HygieneAction::ParentLifecycleNudge { parent_slot_id, .. } if parent_slot_id == "leader-a"
        ));
        assert!(matches!(
            &second[1],
            HygieneAction::ParentLifecycleNudge { parent_slot_id, .. } if parent_slot_id == "moss"
        ));
    }

    #[test]
    fn session_hygiene_disabled_config_and_action_serde_roundtrip() {
        let mut disabled = SessionHygieneEngine::new(SessionHygieneConfig {
            enabled: false,
            ..SessionHygieneConfig::default()
        });
        let now_ms = 1_800_000_000_000i64;
        let stale = sample_hygiene_slot(
            "c1",
            "daily-job-20261220-080010",
            HygieneSlotStatus::Closed,
            now_ms - 10 * 3_600_000,
        );
        assert!(disabled.evaluate(now_ms, &[stale]).is_empty());

        let action = HygieneAction::ReapExpiredEphemeral {
            slot_id: "s1".into(),
            name: "daily-job-20261220-080010".into(),
            idle_secs: 90_000,
            parent_slot_id: Some("leader-a".into()),
        };
        let json = serde_json::to_string(&action).unwrap();
        assert!(json.contains(r#""type":"reap_expired_ephemeral""#));
        let parsed: HygieneAction = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, action);
    }
}
