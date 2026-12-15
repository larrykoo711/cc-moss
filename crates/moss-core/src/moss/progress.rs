//! Live, zero-fabrication execution progress snapshot (`<home>/turn-progress.json`),
//! out-of-band turn abort signal (`<home>/turn-abort.json`), active Slack thread target
//! (`<home>/active-slack-target.json`), and agent-authored mid-turn progress updates
//! (`<home>/progress-say/`).
//!
//! Security & privacy invariants:
//! - Only stores sanitized high-level phase (`thinking`, `tool`, `waiting_confirm`,
//!   `blocked_dialog`, `backend_error`), coarse tool names, or redacted agent-authored
//!   status text (never raw command arguments, secrets, or Owner private notes).
//! - Atomic `0o600` temp-file + rename writes with `O_NOFOLLOW` symlink checks.

use std::io::{self, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);
const MAX_PROGRESS_JSON_BYTES: u64 = 64 * 1024;
const MAX_PROGRESS_SAY_JSON_BYTES: usize = 256 * 1024;

/// Schema version for `<home>/turn-progress.json` and sibling control files.
pub const PROGRESS_SCHEMA: u32 = 1;

/// Filename inside `<worker_home>/` (Plane A `<state>/moss/` or Plane B `<state>/moss/workers/<cid>/`).
pub const PROGRESS_FILE: &str = "turn-progress.json";

/// Out-of-band abort marker written by Slack's `[Stop task]` button and consumed by
/// `moss_talk` / `moss_worker` without waiting on the blocked `inbox/` FIFO.
pub const ABORT_FILE: &str = "turn-abort.json";

/// Active Slack reply target for the turn currently running in `<worker_home>/`,
/// letting `cc-moss moss progress` target the current thread with zero manual flags.
pub const ACTIVE_TARGET_FILE: &str = "active-slack-target.json";

/// Agent-authored mid-turn status sidecar (`<worker_home>/agent-status.json`),
/// kept separate from daemon-owned `turn-progress.json` to eliminate RMW races.
pub const AGENT_STATUS_FILE: &str = "agent-status.json";

/// Structured multi-step plan sidecar (`<worker_home>/turn-plan.json`) rendered as
/// Slack's collapsible Block Kit `plan` + `task_card` widget during active turns.
pub const TURN_PLAN_FILE: &str = "turn-plan.json";

/// Maximum tasks kept inside one live `turn-plan.json` (matches Slack's UI cap).
pub const MAX_PLAN_TASKS: usize = 10;

/// Real directory inside `<worker_home>/` holding agent-authored mid-turn Slack messages.
pub const PROGRESS_SAY_DIR: &str = "progress-say";

/// Hard character limit for agent-authored native Slack loading status lines.
pub const MAX_CUSTOM_STATUS_CHARS: usize = 80;

/// Hard character limit for agent-authored mid-turn `--say` updates.
pub const MAX_PROGRESS_SAY_CHARS: usize = 1_500;

/// Real observed phase of the currently executing turn in a Moss / worker home.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnPhase {
    /// Pasted into terminal; waiting for backend to record user input.
    Starting,
    /// Model is actively thinking / drafting a response.
    Thinking,
    /// Model is executing a tool call (see `tool_name`).
    Tool,
    /// Stopped at an interactive confirmation prompt in the terminal.
    WaitingConfirm,
    /// Blocked on a startup / auth / trust dialog before input can proceed.
    BlockedDialog,
    /// Terminal displayed an explicit backend error above the idle prompt.
    BackendError,
}

/// Snapshot persisted to `<home>/turn-progress.json` while a turn is active.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnProgress {
    pub schema: u32,
    pub updated_at_ms: i64,
    pub active_msg_id: String,
    pub phase: TurnPhase,
    /// Coarse tool name observed in the transcript (e.g. `Bash`, `Read`, `Grep`),
    /// never command arguments or file paths.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_name: Option<String>,
    /// When the message was pasted into the agent's terminal (Unix ms).
    pub dispatched_at_ms: i64,
    /// Most recent Unix ms when transcript bytes grew, screen output changed,
    /// or the agent published an explicit `moss progress` update.
    pub last_progress_at_ms: i64,
    /// Sanitized terminal error headline if `phase == BackendError`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_hint: Option<String>,
    /// Optional short human-authored loading text set by `cc-moss moss progress --status`,
    /// rendered directly in Slack's native `assistant.threads.setStatus` bar.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_status: Option<String>,
    /// Unix ms of the latest explicit `cc-moss moss progress --status` or `--say` call
    /// during this turn (counts as forward progress for anti-stall timers).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_progress_at_ms: Option<i64>,
    /// Unix ms of the latest explicit `cc-moss moss progress --say` update during this turn
    /// (only `--say`, never `--status`, suppresses non-status-bar channel placeholders).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_say_at_ms: Option<i64>,
}

impl TurnProgress {
    /// Overlay matching agent-authored `--status`/`--say` metadata onto this daemon snapshot.
    pub fn overlay_agent_status(&mut self, agent: &AgentStatus) {
        if agent.msg_id != self.active_msg_id {
            return;
        }
        if let Some(ref st) = agent.custom_status {
            self.custom_status = Some(st.clone());
        }
        let latest_agent = agent
            .agent_status_at_ms
            .into_iter()
            .chain(agent.agent_say_at_ms)
            .max();
        if let Some(ts) = latest_agent {
            self.agent_progress_at_ms =
                Some(self.agent_progress_at_ms.map_or(ts, |cur| cur.max(ts)));
            self.last_progress_at_ms = self.last_progress_at_ms.max(ts);
        }
        if let Some(say_ts) = agent.agent_say_at_ms {
            self.agent_say_at_ms = Some(self.agent_say_at_ms.map_or(say_ts, |cur| cur.max(say_ts)));
        }
    }
}

/// Agent-authored status sidecar persisted to `<home>/agent-status.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentStatus {
    pub schema: u32,
    pub msg_id: String,
    pub updated_at_ms: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_status: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_status_at_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_say_at_ms: Option<i64>,
}

/// Out-of-band turn abort request written to `<home>/turn-abort.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnAbort {
    pub schema: u32,
    pub msg_id: String,
    pub requested_at_ms: i64,
    pub reason: String,
}

/// Active Slack conversation target for the current turn (`<home>/active-slack-target.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveSlackTarget {
    pub schema: u32,
    pub msg_id: String,
    pub channel_id: String,
    pub thread_ts: String,
    pub updated_at_ms: i64,
}

/// One agent-authored mid-turn Slack update queued in `<home>/progress-say/`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProgressSay {
    pub schema: u32,
    pub id: String,
    pub channel_id: String,
    pub thread_ts: String,
    pub text: String,
    pub created_at_ms: i64,
    /// `true` when produced by a `KIND_DELEGATION` / `KIND_CALLBACK` / `KIND_STEP_UP_RESUME`
    /// reply completion (rendered as full Slack Markdown with chunking); `false` for mid-turn
    /// `moss progress --say`.
    #[serde(default)]
    pub is_delegation: bool,
    /// When `true`, deliver to the Owner's Slack DM even if `channel_id` is empty
    /// (resolved dynamically by the Slack bridge).
    #[serde(default, skip_serializing_if = "is_false")]
    pub route_owner_dm: bool,
}

fn is_false(b: &bool) -> bool {
    !*b
}

pub fn path(home: &Path) -> PathBuf {
    home.join(PROGRESS_FILE)
}

pub fn abort_path(home: &Path) -> PathBuf {
    home.join(ABORT_FILE)
}

pub fn active_target_path(home: &Path) -> PathBuf {
    home.join(ACTIVE_TARGET_FILE)
}

/// One task row persisted in `<home>/turn-plan.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanTaskRecord {
    pub task_id: String,
    pub title: String,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
}

/// Structured live execution plan persisted to `<home>/turn-plan.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnPlan {
    pub schema: u32,
    pub msg_id: String,
    pub updated_at_ms: i64,
    pub title: String,
    #[serde(default)]
    pub tasks: Vec<PlanTaskRecord>,
}

pub fn turn_plan_path(home: &Path) -> PathBuf {
    home.join(TURN_PLAN_FILE)
}

/// Atomically persist `<home>/turn-plan.json` (`0o600`, symlink-safe).
pub fn write_turn_plan(home: &Path, plan: &TurnPlan) -> io::Result<()> {
    write_json_atomic(home, TURN_PLAN_FILE, plan)
}

/// Read `<home>/turn-plan.json` (rejecting symlinks and non-regular files).
pub fn read_turn_plan(home: &Path) -> Option<TurnPlan> {
    read_json_regular(&turn_plan_path(home))
}

/// Remove `<home>/turn-plan.json` only if it matches `msg_id` (or unconditionally when `None`).
pub fn clear_turn_plan(home: &Path, msg_id: Option<&str>) {
    if let Some(expected) = msg_id {
        if let Some(cur) = read_turn_plan(home) {
            if cur.msg_id != expected {
                return;
            }
        }
    }
    let _ = super::remove(&turn_plan_path(home));
}

pub fn agent_status_path(home: &Path) -> PathBuf {
    home.join(AGENT_STATUS_FILE)
}

fn write_json_atomic<T: Serialize>(home: &Path, filename: &str, value: &T) -> io::Result<()> {
    let target = home.join(filename);
    if std::fs::symlink_metadata(&target).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(io::Error::other(format!(
            "refusing to write {filename} through symlink"
        )));
    }
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = home.join(format!(".{filename}.{}.{seq}.tmp", std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    let body = serde_json::to_string(value).map_err(io::Error::other)?;
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&tmp)?;
    if let Err(e) = f
        .write_all(body.as_bytes())
        .and_then(|()| f.write_all(b"\n"))
    {
        drop(f);
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    drop(f);
    if let Err(e) = std::fs::rename(&tmp, &target) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(())
}

fn read_json_regular<T: for<'de> Deserialize<'de>>(target: &Path) -> Option<T> {
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(target)
        .ok()?;
    if !file.metadata().ok()?.file_type().is_file() {
        return None;
    }
    let mut buf = Vec::new();
    file.take(MAX_PROGRESS_JSON_BYTES + 1)
        .read_to_end(&mut buf)
        .ok()?;
    if buf.len() as u64 > MAX_PROGRESS_JSON_BYTES {
        return None;
    }
    let raw = String::from_utf8(buf).ok()?;
    serde_json::from_str::<T>(&raw).ok()
}

/// Atomically persist `<home>/turn-progress.json` (`0o600`, symlink-safe).
pub fn write(home: &Path, progress: &TurnProgress) -> io::Result<()> {
    write_json_atomic(home, PROGRESS_FILE, progress)
}

/// Read `<home>/turn-progress.json` (rejecting symlinks and non-regular files).
pub fn read(home: &Path) -> Option<TurnProgress> {
    read_json_regular(&path(home))
}

/// Remove `<home>/turn-progress.json` when no turn is active.
pub fn clear(home: &Path) {
    let _ = super::remove(&path(home));
}

/// Atomically persist `<home>/agent-status.json` (`0o600`, symlink-safe).
pub fn write_agent_status(home: &Path, status: &AgentStatus) -> io::Result<()> {
    write_json_atomic(home, AGENT_STATUS_FILE, status)
}

/// Read `<home>/agent-status.json` (rejecting symlinks and non-regular files).
pub fn read_agent_status(home: &Path) -> Option<AgentStatus> {
    read_json_regular(&agent_status_path(home))
}

/// Remove `<home>/agent-status.json` only if it matches `msg_id` (or unconditionally
/// when `msg_id` is `None`).
pub fn clear_agent_status(home: &Path, msg_id: Option<&str>) {
    if let Some(expected) = msg_id {
        if let Some(cur) = read_agent_status(home) {
            if cur.msg_id != expected {
                return;
            }
        }
    }
    let _ = super::remove(&agent_status_path(home));
}

/// Atomically persist `<home>/turn-abort.json` (`0o600`, symlink-safe).
pub fn write_abort(home: &Path, abort: &TurnAbort) -> io::Result<()> {
    write_json_atomic(home, ABORT_FILE, abort)
}

/// Atomically consume `<home>/turn-abort.json` if present via rename-then-read so a
/// concurrent `write_abort` can never be silently deleted without being read.
pub fn take_abort(home: &Path) -> Option<TurnAbort> {
    let target = abort_path(home);
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let taken = home.join(format!(".{ABORT_FILE}.{}.{seq}.taken", std::process::id()));
    match std::fs::rename(&target, &taken) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => return None,
        Err(_) => return None,
    }
    let parsed: Option<TurnAbort> = read_json_regular(&taken);
    let _ = super::remove(&taken);
    parsed
}

/// Atomically persist `<home>/active-slack-target.json` (`0o600`, symlink-safe).
pub fn write_active_target(home: &Path, target: &ActiveSlackTarget) -> io::Result<()> {
    write_json_atomic(home, ACTIVE_TARGET_FILE, target)
}

/// Read `<home>/active-slack-target.json`.
pub fn read_active_target(home: &Path) -> Option<ActiveSlackTarget> {
    read_json_regular(&active_target_path(home))
}

/// Remove `<home>/active-slack-target.json` only if it matches `msg_id` (or unconditionally
/// when `msg_id` is `None`).
pub fn clear_active_target(home: &Path, msg_id: Option<&str>) {
    if let Some(expected) = msg_id {
        if let Some(cur) = read_active_target(home) {
            if cur.msg_id != expected {
                return;
            }
        }
    }
    let _ = super::remove(&active_target_path(home));
}

/// Enqueue one agent-authored mid-turn message in `<home>/progress-say/`.
pub fn enqueue_progress_say(home: &Path, item: &ProgressSay) -> io::Result<()> {
    super::home::ensure_real_dir(home, PROGRESS_SAY_DIR)?;
    let dir = super::dir::Dir::open(home, PROGRESS_SAY_DIR)?;
    let body = serde_json::to_string(item).map_err(io::Error::other)?;
    let safe_id: String = item
        .id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(64)
        .collect();
    let name = if safe_id.is_empty() {
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        format!(
            "{:013}-{}-{seq}.json",
            item.created_at_ms.max(0),
            std::process::id()
        )
    } else {
        format!("{safe_id}.json")
    };
    dir.write(&name, &format!("{body}\n"))
}

/// List valid queued agent-authored messages in `<home>/progress-say/` without deleting
/// them before delivery. Only regular `*.json` files are read (`*.tmp` and symlinks are
/// never touched); malformed or oversized `*.json` files are removed and skipped.
pub fn list_progress_says(home: &Path) -> Vec<(String, ProgressSay)> {
    let dir_path = home.join(PROGRESS_SAY_DIR);
    if !std::fs::symlink_metadata(&dir_path).is_ok_and(|m| m.file_type().is_dir()) {
        return Vec::new();
    }
    let Ok(dir) = super::dir::Dir::open(home, PROGRESS_SAY_DIR) else {
        return Vec::new();
    };
    let entries = dir.files("json");
    let mut out = Vec::new();
    for name in entries {
        match dir
            .read_bounded(&name, MAX_PROGRESS_SAY_JSON_BYTES)
            .ok()
            .and_then(|raw| serde_json::from_str::<ProgressSay>(&raw).ok())
        {
            Some(item)
                if (!item.channel_id.is_empty() || item.route_owner_dm)
                    && !item.text.trim().is_empty() =>
            {
                out.push((name, item));
            }
            _ => {
                let _ = dir.remove(&name);
            }
        }
    }
    out
}

/// Remove a single `progress-say/` entry by plain filename after delivery or permanent rejection.
pub fn remove_progress_say(home: &Path, filename: &str) {
    let dir_path = home.join(PROGRESS_SAY_DIR);
    if !std::fs::symlink_metadata(&dir_path).is_ok_and(|m| m.file_type().is_dir()) {
        return;
    }
    if let Ok(dir) = super::dir::Dir::open(home, PROGRESS_SAY_DIR) {
        let _ = dir.remove(filename);
    }
}

/// Drain all queued agent-authored mid-turn messages from `<home>/progress-say/`
/// (reads only finalized regular `*.json` files via [`list_progress_says`]).
pub fn take_progress_says(home: &Path) -> Vec<ProgressSay> {
    let items = list_progress_says(home);
    let mut out = Vec::with_capacity(items.len());
    for (filename, item) in items {
        remove_progress_say(home, &filename);
        out.push(item);
    }
    out
}

/// Sanitize and bound an agent-authored native Slack loading status line.
pub fn sanitize_custom_status(raw: &str) -> Option<String> {
    let redacted = crate::slack::redact_text(raw);
    let clean: String = redacted
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let truncated: String = clean.chars().take(MAX_CUSTOM_STATUS_CHARS).collect();
    let trimmed = truncated.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

/// Translate a raw backend tool name into a natural, understated colleague phrase
/// (rendered only in Slack's native loading bar — never as canned chat spam).
pub fn human_tool_phrase(tool_name: &str, zh: bool) -> &'static str {
    let lower = tool_name.trim().to_ascii_lowercase();
    if lower.contains("bash") || lower.contains("command") || lower.contains("shell") {
        if zh {
            "查一下现状"
        } else {
            "checking on that"
        }
    } else if lower.contains("read") || lower.contains("view") || lower.contains("cat") {
        if zh {
            "翻看相关内容"
        } else {
            "looking through files"
        }
    } else if lower.contains("grep")
        || lower.contains("find")
        || lower.contains("glob")
        || lower.contains("search_code")
    {
        if zh {
            "找一下上下文"
        } else {
            "searching context"
        }
    } else if lower.contains("web") || lower.contains("fetch") || lower.contains("browser") {
        if zh {
            "查一下资料"
        } else {
            "looking up references"
        }
    } else if lower.contains("edit") || lower.contains("write") || lower.contains("patch") {
        if zh {
            "整理修改中"
        } else {
            "working on the update"
        }
    } else if lower.contains("agent") || lower.contains("subagent") || lower.contains("task") {
        if zh {
            "跟进核对中"
        } else {
            "following up on a detail"
        }
    } else if zh {
        "核对细节中"
    } else {
        "checking details"
    }
}

/// Build Slack's native rotating `loading_messages` array (1..=10 items) for
/// `assistant.threads.setStatus`, favoring agent-authored `custom_status` first.
pub fn initial_loading_messages(zh: bool) -> Vec<String> {
    if zh {
        vec![
            "先看一下…".into(),
            "梳理上下文中…".into(),
            "整理回复中…".into(),
        ]
    } else {
        vec![
            "Taking a look…".into(),
            "Pulling context together…".into(),
            "Drafting a reply…".into(),
        ]
    }
}

/// Build phase-aware rotating `loading_messages` for Slack's native Agent shimmer bar.
pub fn loading_messages_for_phase(
    phase: TurnPhase,
    tool_name: Option<&str>,
    custom_status: Option<&str>,
    elapsed_ms: i64,
    zh: bool,
) -> Vec<String> {
    let mut msgs: Vec<String> = Vec::new();
    if let Some(custom) = custom_status.and_then(sanitize_custom_status) {
        msgs.push(custom);
    }
    let mins = elapsed_ms / 60_000;
    match phase {
        TurnPhase::Tool => {
            let phrase = tool_name
                .map(|t| human_tool_phrase(t, zh))
                .unwrap_or(if zh {
                    "核对细节中"
                } else {
                    "checking details"
                });
            if zh {
                msgs.push(format!("{phrase}…"));
                if mins >= 1 {
                    msgs.push(format!("还在核对中（已 {mins} 分钟）…"));
                }
                msgs.push("确认完马上回你…".into());
            } else {
                let mut chars = phrase.chars();
                let cap = match chars.next() {
                    Some(c) => format!("{}{}…", c.to_uppercase(), chars.as_str()),
                    None => "Checking details…".into(),
                };
                msgs.push(cap);
                if mins >= 1 {
                    msgs.push(format!("Still on it ({mins} min)…"));
                }
                msgs.push("Wrapping up shortly…".into());
            }
        }
        TurnPhase::Thinking | TurnPhase::Starting => {
            if zh {
                if mins >= 1 {
                    msgs.push(format!("还在梳理中（已 {mins} 分钟）…"));
                } else {
                    msgs.push("梳理思路中…".into());
                }
                msgs.push("整理结论中…".into());
            } else {
                if mins >= 1 {
                    msgs.push(format!("Still working through this ({mins} min)…"));
                } else {
                    msgs.push("Working through the details…".into());
                }
                msgs.push("Putting the answer together…".into());
            }
        }
        TurnPhase::WaitingConfirm | TurnPhase::BlockedDialog => {
            msgs.push(if zh {
                "等一下确认…".into()
            } else {
                "Waiting on confirmation…".into()
            });
        }
        TurnPhase::BackendError => {
            msgs.push(if zh {
                "遇到点小异常，正在收尾…".into()
            } else {
                "Hit a snag, wrapping up…".into()
            });
        }
    }
    // Deduplicate while preserving order, bounded to Slack's 10-item ceiling.
    let mut deduped = Vec::new();
    for m in msgs {
        if !deduped.contains(&m) {
            deduped.push(m);
        }
        if deduped.len() >= 10 {
            break;
        }
    }
    deduped
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_round_trip_and_clear() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(read(dir.path()), None);
        let snap = TurnProgress {
            schema: PROGRESS_SCHEMA,
            updated_at_ms: 1_796_695_000_000,
            active_msg_id: "1796695000000-abcdef".into(),
            phase: TurnPhase::Tool,
            tool_name: Some("Bash".into()),
            dispatched_at_ms: 1_796_694_990_000,
            last_progress_at_ms: 1_796_695_000_000,
            error_hint: None,
            custom_status: Some("核对配置中…".into()),
            agent_progress_at_ms: Some(1_796_695_000_000),
            agent_say_at_ms: None,
        };
        write(dir.path(), &snap).unwrap();
        assert_eq!(read(dir.path()), Some(snap));
        clear(dir.path());
        assert_eq!(read(dir.path()), None);
    }

    #[test]
    fn agent_status_roundtrip_and_overlay() {
        let dir = tempfile::tempdir().unwrap();
        let mut snap = TurnProgress {
            schema: PROGRESS_SCHEMA,
            updated_at_ms: 1_796_695_000_000,
            active_msg_id: "m1".into(),
            phase: TurnPhase::Tool,
            tool_name: Some("Bash".into()),
            dispatched_at_ms: 1_796_694_990_000,
            last_progress_at_ms: 1_796_695_000_000,
            error_hint: None,
            custom_status: None,
            agent_progress_at_ms: None,
            agent_say_at_ms: None,
        };
        let agent = AgentStatus {
            schema: PROGRESS_SCHEMA,
            msg_id: "m1".into(),
            updated_at_ms: 1_796_695_005_000,
            custom_status: Some("核对服务配置中…".into()),
            agent_status_at_ms: Some(1_796_695_005_000),
            agent_say_at_ms: None,
        };
        write_agent_status(dir.path(), &agent).unwrap();
        assert_eq!(read_agent_status(dir.path()), Some(agent.clone()));
        snap.overlay_agent_status(&agent);
        assert_eq!(snap.custom_status.as_deref(), Some("核对服务配置中…"));
        assert_eq!(snap.agent_progress_at_ms, Some(1_796_695_005_000));
        assert_eq!(snap.agent_say_at_ms, None);
        assert_eq!(snap.last_progress_at_ms, 1_796_695_005_000);
        clear_agent_status(dir.path(), Some("other"));
        assert!(read_agent_status(dir.path()).is_some());
        clear_agent_status(dir.path(), Some("m1"));
        assert_eq!(read_agent_status(dir.path()), None);
    }

    #[test]
    fn progress_say_ignores_tmp_and_symlinks_and_fallback_name_ends_with_json() {
        let dir = tempfile::tempdir().unwrap();
        let say_dir = dir.path().join(PROGRESS_SAY_DIR);
        std::fs::create_dir_all(&say_dir).unwrap();
        // In-flight `.tmp` file MUST never be read or deleted by `list_progress_says`.
        std::fs::write(say_dir.join("inflight.json.tmp"), "{partial").unwrap();
        // Symlink inside `progress-say/` MUST never be followed.
        let outside = dir.path().join("outside.json");
        std::fs::write(&outside, r#"{"schema":1,"id":"x","channel_id":"D0123456789","thread_ts":"","text":"secret","created_at_ms":1}"#).unwrap();
        std::os::unix::fs::symlink(&outside, say_dir.join("evil.json")).unwrap();

        // Empty `id` fallback must still produce a `.json` file visible to `list_progress_says`.
        let empty_id_say = ProgressSay {
            schema: PROGRESS_SCHEMA,
            id: "///".into(),
            channel_id: "D0123456789".into(),
            thread_ts: "1796695000.000100".into(),
            text: "Checking status now.".into(),
            created_at_ms: 1_796_695_000_002,
            is_delegation: false,
            route_owner_dm: false,
        };
        enqueue_progress_say(dir.path(), &empty_id_say).unwrap();

        let listed = list_progress_says(dir.path());
        assert_eq!(listed.len(), 1);
        assert!(listed[0].0.ends_with(".json"));
        assert_eq!(listed[0].1, empty_id_say);
        assert!(say_dir.join("inflight.json.tmp").exists());

        remove_progress_say(dir.path(), &listed[0].0);
        assert!(list_progress_says(dir.path()).is_empty());
        assert!(say_dir.join("inflight.json.tmp").exists());
    }

    #[test]
    fn abort_target_and_progress_say_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let abort = TurnAbort {
            schema: PROGRESS_SCHEMA,
            msg_id: "m1".into(),
            requested_at_ms: 1_796_695_000_000,
            reason: "user_stop".into(),
        };
        write_abort(dir.path(), &abort).unwrap();
        assert_eq!(take_abort(dir.path()), Some(abort));
        assert_eq!(take_abort(dir.path()), None);

        let target = ActiveSlackTarget {
            schema: PROGRESS_SCHEMA,
            msg_id: "m1".into(),
            channel_id: "D0123456789".into(),
            thread_ts: "1796695000.000100".into(),
            updated_at_ms: 1_796_695_000_000,
        };
        write_active_target(dir.path(), &target).unwrap();
        assert_eq!(read_active_target(dir.path()), Some(target));
        clear_active_target(dir.path(), Some("other"));
        assert!(read_active_target(dir.path()).is_some());
        clear_active_target(dir.path(), Some("m1"));
        assert_eq!(read_active_target(dir.path()), None);

        let say = ProgressSay {
            schema: PROGRESS_SCHEMA,
            id: "1796695000001-p1".into(),
            channel_id: "D0123456789".into(),
            thread_ts: "1796695000.000100".into(),
            text: "先查到一半，再核对下配置马上回你。".into(),
            created_at_ms: 1_796_695_000_001,
            is_delegation: false,
            route_owner_dm: false,
        };
        enqueue_progress_say(dir.path(), &say).unwrap();
        assert_eq!(take_progress_says(dir.path()), vec![say]);
        assert!(take_progress_says(dir.path()).is_empty());

        // `route_owner_dm: true` allows empty `channel_id` and roundtrips cleanly.
        let dm_cb = ProgressSay {
            schema: PROGRESS_SCHEMA,
            id: "1796695000002-cb".into(),
            channel_id: String::new(),
            thread_ts: String::new(),
            text: "子会话已完成并同步。".into(),
            created_at_ms: 1_796_695_000_002,
            is_delegation: true,
            route_owner_dm: true,
        };
        enqueue_progress_say(dir.path(), &dm_cb).unwrap();
        assert_eq!(take_progress_says(dir.path()), vec![dm_cb]);

        // Legacy ProgressSay JSON without `route_owner_dm` deserializes with `false`.
        let legacy: ProgressSay = serde_json::from_str(
            r#"{"schema":1,"id":"x","channel_id":"D0123456789","thread_ts":"","text":"hi","created_at_ms":1}"#,
        )
        .unwrap();
        assert!(!legacy.route_owner_dm);
        assert!(!serde_json::to_string(&legacy)
            .unwrap()
            .contains("route_owner_dm"));
    }

    #[test]
    fn human_tool_phrase_maps_cleanly_without_robotic_jargon() {
        assert_eq!(human_tool_phrase("Bash", true), "查一下现状");
        assert_eq!(human_tool_phrase("run_command", false), "checking on that");
        assert_eq!(human_tool_phrase("read_file", true), "翻看相关内容");
        assert_eq!(human_tool_phrase("grep_search", false), "searching context");
        assert_eq!(human_tool_phrase("search_web", true), "查一下资料");
        assert_eq!(human_tool_phrase("invoke_subagent", true), "跟进核对中");
        assert_eq!(human_tool_phrase("custom_xyz", false), "checking details");
    }

    #[test]
    fn loading_messages_prioritize_custom_status_and_stay_within_slack_limits() {
        let msgs = loading_messages_for_phase(
            TurnPhase::Tool,
            Some("Bash"),
            Some("核对发布配置中…"),
            130_000,
            true,
        );
        assert_eq!(msgs[0], "核对发布配置中…");
        assert!(msgs.len() >= 2 && msgs.len() <= 10);
    }

    #[test]
    fn turn_plan_roundtrips_and_clears_only_matching_msg_id() {
        let dir = tempfile::tempdir().unwrap();
        let plan = TurnPlan {
            schema: PROGRESS_SCHEMA,
            msg_id: "m1".into(),
            updated_at_ms: 1_796_695_000_000,
            title: "排查延迟".into(),
            tasks: vec![PlanTaskRecord {
                task_id: "s1".into(),
                title: "核查状态".into(),
                status: "in_progress".into(),
                details: Some("正在读日志".into()),
                output: None,
            }],
        };
        write_turn_plan(dir.path(), &plan).unwrap();
        assert_eq!(read_turn_plan(dir.path()), Some(plan));
        clear_turn_plan(dir.path(), Some("other"));
        assert!(read_turn_plan(dir.path()).is_some());
        clear_turn_plan(dir.path(), Some("m1"));
        assert_eq!(read_turn_plan(dir.path()), None);
    }
}
