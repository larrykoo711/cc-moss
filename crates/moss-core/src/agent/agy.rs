//! Antigravity CLI (`agy`) adapter. Field names and runtime invariants verified
//! against `agy 1.5.20` in isolated probes (see `.sdd/archive/20261207-005-agy-support/notes/agy-probe.md`).

use std::fs::File;
use std::io::ErrorKind;
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{bail, Context, Result};
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags};
use serde::Deserialize;

use super::{Agent, HookKind};
use crate::event::{AttentionReason, Event, StartSource};

pub struct AgyAgent;

/// The interactive question tool `agy` invokes before prompting the user.
pub const ASK_TOOL: &str = "ask_question";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Payload {
    conversation_id: String,
    #[serde(default)]
    cwd: Option<String>,
    #[serde(default)]
    workspace_paths: Vec<String>,
    #[serde(default)]
    transcript_path: Option<String>,
    #[serde(default)]
    last_user_input: Option<String>,
    #[serde(default)]
    invocation_num: Option<u64>,
    #[serde(default)]
    #[allow(dead_code)]
    step_idx: Option<u64>,
    #[serde(default)]
    tool_call: Option<ToolCall>,
    #[serde(default)]
    #[allow(dead_code)]
    error: Option<String>,
    #[serde(default)]
    #[allow(dead_code)]
    termination_reason: Option<String>,
    #[serde(default)]
    #[allow(dead_code)]
    fully_idle: Option<bool>,
}

#[derive(Deserialize)]
struct ToolCall {
    #[serde(default)]
    name: String,
    #[serde(default)]
    #[allow(dead_code)]
    id: Option<String>,
    #[serde(default)]
    args: serde_json::Value,
}

impl Agent for AgyAgent {
    fn name(&self) -> &'static str {
        "agy"
    }

    fn parse_hook(&self, kind: HookKind, payload: &str) -> Result<Option<Event>> {
        let p: Payload = serde_json::from_str(payload).context("hook payload is not valid JSON")?;
        if !safe_conversation_id(&p.conversation_id) {
            bail!("hook payload has an invalid conversationId");
        }
        Ok(match kind {
            HookKind::SessionStart => {
                let cwd = non_empty_cwd(p.cwd.as_deref(), &p.workspace_paths).unwrap_or_default();
                Some(Event::Start {
                    source: StartSource::Startup,
                    session_id: p.conversation_id,
                    cwd,
                    title: None,
                    transcript_path: p.transcript_path.filter(|s| !s.is_empty()),
                })
            }
            HookKind::PreInvocation => {
                // `PreInvocation` fires before every model step in a multi-step
                // tool loop; only `invocationNum == 0` starts a new user turn.
                if p.invocation_num == Some(0) {
                    Some(Event::Prompt {
                        session_id: p.conversation_id,
                        title: None,
                        prompt: p.last_user_input.filter(|s| !s.is_empty()),
                    })
                } else {
                    None
                }
            }
            HookKind::PostInvocation => None,
            HookKind::PreToolUse => match p.tool_call.as_ref() {
                Some(tc) if tc.name == ASK_TOOL => Some(Event::Attention {
                    session_id: p.conversation_id,
                    reason: AttentionReason::Question,
                    message: first_question_summary(&tc.args),
                }),
                _ => None,
            },
            HookKind::PostToolUse => Some(Event::ToolDone {
                session_id: p.conversation_id,
            }),
            HookKind::Stop => Some(Event::Stop {
                session_id: p.conversation_id,
            }),
            HookKind::UserPromptSubmit
            | HookKind::SessionEnd
            | HookKind::Notification
            | HookKind::PermissionRequest => None,
        })
    }
}

impl AgyAgent {
    /// Exact stdout `agy` expects on exit 0 for an observation/passthrough hook.
    ///
    /// Security invariant (P1/P5 probe): `PreToolUse` MUST return 0 bytes (`""`).
    /// Returning `"{}"` causes `agy` to deny every tool call by default, and
    /// returning `{"decision":"allow"}` bypasses `permissions.deny`.
    pub fn hook_stdout(kind: HookKind) -> &'static str {
        match kind {
            HookKind::PreToolUse => "",
            _ => "{}\n",
        }
    }

    /// Extract `(conversation_id, cwd, transcript_path)` from a hook payload so
    /// `PreInvocation` can register a resumed `agy --conversation <id>` session
    /// that never emitted `SessionStart`.
    pub fn extract_resume_meta(payload: &str) -> Option<(String, String, Option<String>)> {
        let p: Payload = serde_json::from_str(payload).ok()?;
        if !safe_conversation_id(&p.conversation_id) {
            return None;
        }
        let cwd = non_empty_cwd(p.cwd.as_deref(), &p.workspace_paths)?;
        let transcript = p.transcript_path.filter(|s| !s.is_empty());
        Some((p.conversation_id, cwd, transcript))
    }
}

fn non_empty_cwd(cwd: Option<&str>, workspace_paths: &[String]) -> Option<String> {
    cwd.filter(|s| !s.is_empty())
        .map(String::from)
        .or_else(|| workspace_paths.iter().find(|s| !s.is_empty()).cloned())
}

fn first_question_summary(args: &serde_json::Value) -> Option<String> {
    args.get("questions")?
        .as_array()?
        .first()?
        .get("question")?
        .as_str()
        .map(str::trim)
        .filter(|q| !q.is_empty())
        .map(String::from)
}

/// Antigravity's config dir: `GEMINI_CONFIG_DIR`, else `~/.gemini`.
pub fn config_dir() -> Option<PathBuf> {
    std::env::var_os("GEMINI_CONFIG_DIR")
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".gemini")))
}

/// Antigravity CLI data dir: `<config_dir>/antigravity-cli`.
pub fn data_dir() -> Option<PathBuf> {
    config_dir().map(|d| d.join("antigravity-cli"))
}

/// Path to the OS-flocked presence file for `conversation_id`.
/// Invalid IDs (containing path separators or traversal) resolve to a sentinel
/// path that never exists so callers cannot probe outside `presence/`.
pub fn presence_lock_path(data_dir: &Path, conversation_id: &str) -> PathBuf {
    if !safe_conversation_id(conversation_id) {
        return data_dir.join("presence").join(".invalid");
    }
    data_dir
        .join("presence")
        .join(format!("{conversation_id}.lock"))
}

/// Probe whether another process currently holds an exclusive advisory `flock`
/// on `path`.
///
/// Opens the file read-only without creating it, attempts a non-blocking shared
/// `flock(LOCK_SH | LOCK_NB)`, and immediately unlocks/closes the descriptor.
/// Using `LOCK_SH` conflicts with AGY's exclusive `LOCK_EX` while allowing
/// concurrent `cc-moss` probers (`daemon`, `ls`, hooks) without false positives.
///
/// Returns `Some(true)` if another process holds an exclusive lock, `Some(false)`
/// if the file exists and is not exclusively locked, and `None` if the file is
/// missing or cannot be probed.
pub fn is_presence_locked(path: &Path) -> Option<bool> {
    let file = File::open(path).ok()?;
    let fd = file.as_raw_fd();
    // SAFETY: `fd` is a valid open file descriptor owned by `file`.
    let rc = unsafe { libc::flock(fd, libc::LOCK_SH | libc::LOCK_NB) };
    if rc == 0 {
        // SAFETY: release immediately before closing `file`.
        unsafe {
            libc::flock(fd, libc::LOCK_UN);
        }
        drop(file);
        Some(false)
    } else {
        let err = std::io::Error::last_os_error();
        drop(file);
        if err.kind() == ErrorKind::WouldBlock
            || err.raw_os_error() == Some(libc::EWOULDBLOCK)
            || err.raw_os_error() == Some(libc::EAGAIN)
        {
            Some(true)
        } else {
            None
        }
    }
}

/// One row from `<data_dir>/conversation_summaries.db`, enriched with
/// `<data_dir>/annotations/<conversation_id>.pbtxt` and explicit `/rename`
/// commands from `<data_dir>/history.jsonl`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgyConversationSummary {
    pub conversation_id: String,
    /// Best available title: `<data_dir>/annotations/<id>.pbtxt` (which AGY
    /// updates immediately on `/rename`) when present, else `conversation_summaries.db.title`.
    pub title: Option<String>,
    /// Latest explicit `/rename <name>` command recorded in `history.jsonl` for
    /// this conversation, if the user (or `cc-moss`) actually ran `/rename`.
    pub explicit_rename: Option<String>,
    pub status: Option<String>,
    pub not_fully_idle: bool,
    pub killed: bool,
    pub last_modified_time: Option<i64>,
    pub workspace: Option<String>,
    pub preview: Option<String>,
    /// Direct parent conversation ID (`parent_conversation_id`), when present.
    pub parent_id: Option<String>,
    pub is_subagent: bool,
}

impl AgyConversationSummary {
    /// True while Antigravity reports this conversation actively executing a turn.
    pub fn is_running(&self) -> bool {
        self.status.as_deref() == Some("CASCADE_RUN_STATUS_RUNNING")
    }

    /// Authoritative title to sync into a cc-moss slot:
    /// - If the conversation has an explicit `/rename` (`explicit_rename`), it is
    ///   authoritative and may update even an already-named slot.
    /// - Otherwise, an auto-generated title (`title`) is only used to fill in an
    ///   unnamed slot (`has_existing_name == false`); it must NEVER overwrite a
    ///   user-chosen name (e.g. from `cc-moss new -a agy <name>`).
    pub fn effective_title(&self, has_existing_name: bool) -> Option<&str> {
        if let Some(renamed) = self.explicit_rename.as_deref() {
            return Some(renamed);
        }
        if !has_existing_name {
            return self.title.as_deref();
        }
        None
    }
}

/// Parse `title:"..."` from `<data_dir>/annotations/<conversation_id>.pbtxt`.
/// AGY writes `/rename` updates to this file immediately even when
/// `conversation_summaries.db` retains a stale auto-generated title.
pub fn read_annotation_title(data_dir: &Path, conversation_id: &str) -> Option<String> {
    if !safe_conversation_id(conversation_id) {
        return None;
    }
    let path = data_dir
        .join("annotations")
        .join(format!("{conversation_id}.pbtxt"));
    let text = std::fs::read_to_string(path).ok()?;
    parse_pbtxt_title(&text)
}

fn parse_pbtxt_title(text: &str) -> Option<String> {
    for line in text.lines() {
        let trimmed = line.trim();
        let Some(rest) = trimmed.strip_prefix("title:") else {
            continue;
        };
        let rest = rest.trim();
        let Some(quoted) = rest.strip_prefix('"') else {
            continue;
        };
        let mut bytes = Vec::with_capacity(quoted.len());
        let raw = quoted.as_bytes();
        let mut i = 0;
        let mut closed = false;
        while i < raw.len() {
            match raw[i] {
                b'"' => {
                    closed = true;
                    break;
                }
                b'\\' if i + 1 < raw.len() => {
                    i += 1;
                    match raw[i] {
                        b'"' => bytes.push(b'"'),
                        b'\\' => bytes.push(b'\\'),
                        b'n' => bytes.push(b'\n'),
                        b'r' => bytes.push(b'\r'),
                        b't' => bytes.push(b'\t'),
                        b'0'..=b'7' => {
                            let mut val: u8 = raw[i] - b'0';
                            for _ in 0..2 {
                                if i + 1 < raw.len() && matches!(raw[i + 1], b'0'..=b'7') {
                                    i += 1;
                                    val = val.wrapping_mul(8).wrapping_add(raw[i] - b'0');
                                } else {
                                    break;
                                }
                            }
                            bytes.push(val);
                        }
                        other => bytes.push(other),
                    }
                }
                b => bytes.push(b),
            }
            i += 1;
        }
        if closed {
            let decoded = String::from_utf8(bytes).ok()?;
            let trimmed = decoded.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

/// Scan `<data_dir>/history.jsonl` for explicit `/rename <name>` slash commands
/// and return the latest renamed title per `conversationId`.
pub fn read_explicit_renames(data_dir: &Path) -> std::collections::HashMap<String, String> {
    let mut out = std::collections::HashMap::new();
    let path = data_dir.join("history.jsonl");
    let Ok(text) = std::fs::read_to_string(path) else {
        return out;
    };
    for line in text.lines() {
        let trimmed = line.trim();
        if !trimmed.contains("/rename") {
            continue;
        }
        let Ok(v) = serde_json::from_str::<serde_json::Value>(trimmed) else {
            continue;
        };
        if v.get("type").and_then(|t| t.as_str()) != Some("slash_command") {
            continue;
        }
        let Some(cid) = v.get("conversationId").and_then(|c| c.as_str()) else {
            continue;
        };
        let Some(display) = v.get("display").and_then(|d| d.as_str()) else {
            continue;
        };
        let Some(arg) = display.trim().strip_prefix("/rename") else {
            continue;
        };
        // Must be `/rename <name>` (not `/renamefoo`).
        if !arg.starts_with(char::is_whitespace) {
            continue;
        }
        let name = arg.trim();
        if !name.is_empty() {
            out.insert(cid.to_string(), name.to_string());
        }
    }
    out
}

/// Fast single-conversation lookup for explicit `/rename` in `history.jsonl`.
pub fn read_explicit_rename_for(data_dir: &Path, conversation_id: &str) -> Option<String> {
    if !safe_conversation_id(conversation_id) {
        return None;
    }
    let path = data_dir.join("history.jsonl");
    let text = std::fs::read_to_string(path).ok()?;
    let mut latest = None;
    for line in text.lines() {
        if !line.contains(conversation_id) || !line.contains("/rename") {
            continue;
        }
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line.trim()) else {
            continue;
        };
        if v.get("type").and_then(|t| t.as_str()) != Some("slash_command")
            || v.get("conversationId").and_then(|c| c.as_str()) != Some(conversation_id)
        {
            continue;
        }
        if let Some(display) = v.get("display").and_then(|d| d.as_str()) {
            if let Some(arg) = display.trim().strip_prefix("/rename") {
                if arg.starts_with(char::is_whitespace) {
                    let name = arg.trim();
                    if !name.is_empty() {
                        latest = Some(name.to_string());
                    }
                }
            }
        }
    }
    latest
}

/// Whether the latest entry in `<data_dir>/history.jsonl` for `conversation_id`
/// is an explicit user exit command (`/exit` or `/quit`).
pub fn ended_with_explicit_exit(data_dir: &Path, conversation_id: &str) -> bool {
    ended_with_explicit_exit_since(data_dir, conversation_id, None)
}

/// Like [`ended_with_explicit_exit`], but when `since_ms` is given, an older
/// `/exit` recorded before `since_ms` (e.g. from an earlier run prior to a
/// `--conversation` resume) does not count as an explicit exit of the current run.
pub fn ended_with_explicit_exit_since(
    data_dir: &Path,
    conversation_id: &str,
    since_ms: Option<i64>,
) -> bool {
    if !safe_conversation_id(conversation_id) {
        return false;
    }
    let path = data_dir.join("history.jsonl");
    let Ok(text) = std::fs::read_to_string(path) else {
        return false;
    };
    let mut last_was_exit = false;
    let mut last_ts: Option<i64> = None;
    for line in text.lines() {
        if !line.contains(conversation_id) {
            continue;
        }
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line.trim()) else {
            continue;
        };
        if v.get("conversationId").and_then(|c| c.as_str()) != Some(conversation_id) {
            continue;
        }
        let is_slash = v.get("type").and_then(|t| t.as_str()) == Some("slash_command");
        let display = v
            .get("display")
            .and_then(|d| d.as_str())
            .map(str::trim)
            .unwrap_or("");
        last_was_exit = is_slash && matches!(display, "/exit" | "/quit");
        last_ts = v.get("timestamp").and_then(|t| t.as_i64());
    }
    if !last_was_exit {
        return false;
    }
    match (since_ms, last_ts) {
        (Some(floor), Some(ts)) => ts >= floor,
        _ => true,
    }
}

/// Conversation summaries loaded from `conversation_summaries.db` together with
/// schema metadata indicating whether `parent_conversation_id` is available.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AgySummarySnapshot {
    pub summaries: Vec<AgyConversationSummary>,
    /// True when the `conversation_summaries` table includes the
    /// `parent_conversation_id` column (false for legacy AGY DB schemas).
    pub has_parent_column: bool,
}

/// Read conversation summaries from `conversation_summaries.db` in strict
/// read-only mode. Returns an empty list if the DB file or table does not exist.
pub fn read_conversation_summaries(db_path: &Path) -> Result<Vec<AgyConversationSummary>> {
    read_summaries_filtered_snapshot(db_path, None).map(|snap| snap.summaries)
}

/// Read conversation summaries along with schema capability flags from
/// `conversation_summaries.db` in strict read-only mode.
pub fn read_conversation_summaries_snapshot(db_path: &Path) -> Result<AgySummarySnapshot> {
    read_summaries_filtered_snapshot(db_path, None)
}

/// Fast single-row lookup in `conversation_summaries.db` (strict read-only).
pub fn read_summary_by_id(db_path: &Path, conversation_id: &str) -> Option<AgyConversationSummary> {
    if !safe_conversation_id(conversation_id) {
        return None;
    }
    read_summaries_filtered_snapshot(db_path, Some(conversation_id))
        .ok()?
        .summaries
        .into_iter()
        .next()
}

fn read_summaries_filtered_snapshot(
    db_path: &Path,
    only_id: Option<&str>,
) -> Result<AgySummarySnapshot> {
    if !db_path.exists() {
        return Ok(AgySummarySnapshot::default());
    }
    let conn = Connection::open_with_flags(
        db_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .with_context(|| format!("open conversation summaries {}", db_path.display()))?;
    conn.busy_timeout(Duration::from_secs(2))?;
    conn.pragma_update(None, "query_only", true)?;

    let cols: std::collections::HashSet<String> = {
        let mut p = conn.prepare("PRAGMA table_info(conversation_summaries)")?;
        let names = p.query_map([], |r| r.get::<_, String>(1))?;
        names.filter_map(Result::ok).collect()
    };
    if cols.is_empty() {
        return Ok(AgySummarySnapshot::default());
    }

    let has_parent_column = cols.contains("parent_conversation_id");
    let ws_expr = if cols.contains("workspace_uris") {
        "COALESCE(workspace_uris, '')"
    } else {
        "''"
    };
    let preview_expr = if cols.contains("preview") {
        "COALESCE(preview, '')"
    } else {
        "''"
    };
    let parent_expr = if has_parent_column {
        "COALESCE(parent_conversation_id, '')"
    } else {
        "''"
    };
    let depth_expr = if cols.contains("nesting_depth") {
        "COALESCE(nesting_depth, 0)"
    } else {
        "0"
    };
    let where_clause = if only_id.is_some() {
        " WHERE conversation_id = ?1"
    } else {
        ""
    };
    let sql = format!(
        "SELECT conversation_id, title, status, COALESCE(not_fully_idle, 0),
                COALESCE(killed, 0), last_modified_time,
                {ws_expr}, {preview_expr}, {parent_expr}, {depth_expr}
           FROM conversation_summaries{where_clause}"
    );
    let data_dir = db_path.parent();
    let explicit_renames = match (data_dir, only_id) {
        (Some(dir), None) => read_explicit_renames(dir),
        (Some(dir), Some(id)) => {
            let mut m = std::collections::HashMap::new();
            if let Some(r) = read_explicit_rename_for(dir, id) {
                m.insert(id.to_string(), r);
            }
            m
        }
        (None, _) => std::collections::HashMap::new(),
    };
    let mut stmt = conn.prepare(&sql)?;
    let map_row = |r: &rusqlite::Row<'_>| -> rusqlite::Result<AgyConversationSummary> {
        let conversation_id: String = r.get(0)?;
        let db_title: Option<String> = r
            .get::<_, Option<String>>(1)?
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let annotation_title =
            data_dir.and_then(|dir| read_annotation_title(dir, &conversation_id));
        let explicit_rename = explicit_renames.get(&conversation_id).cloned();
        let title = annotation_title.or(db_title);
        let status: Option<String> = r.get::<_, Option<String>>(2)?.filter(|s| !s.is_empty());
        let not_fully_idle: i64 = r.get(3)?;
        let killed: i64 = r.get(4)?;
        let last_modified_time = parse_sqlite_timestamp(r.get_ref(5)?);
        let ws_raw: String = r.get(6)?;
        let preview_raw: String = r.get(7)?;
        let parent_raw: String = r.get(8)?;
        let nesting_depth: i64 = r.get(9)?;
        let parent_id = {
            let t = parent_raw.trim();
            (!t.is_empty()).then(|| t.to_string())
        };
        let is_subagent = parent_id.is_some() || nesting_depth > 0;
        Ok(AgyConversationSummary {
            conversation_id,
            title,
            explicit_rename,
            status,
            not_fully_idle: not_fully_idle != 0,
            killed: killed != 0,
            last_modified_time,
            workspace: first_workspace_path(&ws_raw),
            preview: {
                let t = preview_raw.trim();
                (!t.is_empty()).then(|| t.to_string())
            },
            parent_id,
            is_subagent,
        })
    };
    let rows = match only_id {
        Some(id) => stmt
            .query_map([id], map_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?,
        None => stmt
            .query_map([], map_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?,
    };
    Ok(AgySummarySnapshot {
        summaries: rows,
        has_parent_column,
    })
}

/// Extract the first local filesystem path from AGY's `workspace_uris` JSON
/// array (e.g. `["file:///Users/me/proj"]`).
pub fn first_workspace_path(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let uris: Vec<String> = serde_json::from_str(trimmed).ok()?;
    for uri in uris {
        if let Some(rest) = uri.strip_prefix("file://") {
            let decoded = percent_decode_path(rest);
            if decoded.starts_with('/') && !decoded.chars().any(char::is_control) {
                return Some(decoded);
            }
        }
    }
    None
}

fn percent_decode_path(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex, 16) {
                    out.push(val);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Discover live interactive AGY sessions by finding OS-held `flock` files
/// under `<data_dir>/presence/*.lock` and resolving each holder PID via a
/// single `lsof -F pn` invocation. Returns `(pid, conversation_id)` pairs.
pub fn live_presence_holders(data_dir: &Path) -> Vec<(u32, String)> {
    let presence_dir = data_dir.join("presence");
    let Ok(entries) = std::fs::read_dir(&presence_dir) else {
        return Vec::new();
    };
    let mut locked_paths: Vec<PathBuf> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("lock") {
            continue;
        }
        if is_presence_locked(&path) == Some(true) {
            locked_paths.push(path);
        }
    }
    if locked_paths.is_empty() {
        return Vec::new();
    }
    let mut cmd = std::process::Command::new("lsof");
    cmd.args(["-F", "pn", "--"]);
    for p in &locked_paths {
        cmd.arg(p);
    }
    let Ok(out) = crate::command::run_with_timeout(&mut cmd, Duration::from_secs(2)) else {
        return Vec::new();
    };
    parse_lsof_presence_output(&String::from_utf8_lossy(&out.stdout))
}

/// Parse `lsof -F pn` output into `(pid, conversation_id)` pairs.
pub fn parse_lsof_presence_output(stdout: &str) -> Vec<(u32, String)> {
    let mut result = Vec::new();
    let mut current_pid: Option<u32> = None;
    for line in stdout.lines() {
        if let Some(pid_str) = line.strip_prefix('p') {
            current_pid = pid_str.trim().parse::<u32>().ok();
        } else if let Some(path_str) = line.strip_prefix('n') {
            let Some(pid) = current_pid else {
                continue;
            };
            let path = Path::new(path_str.trim());
            if path.extension().and_then(|e| e.to_str()) != Some("lock") {
                continue;
            }
            if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                if safe_conversation_id(stem) {
                    let pair = (pid, stem.to_string());
                    if !result.contains(&pair) {
                        result.push(pair);
                    }
                }
            }
        }
    }
    result
}

fn parse_sqlite_timestamp(val: ValueRef<'_>) -> Option<i64> {
    match val {
        ValueRef::Integer(n) => Some(if n > 0 && n < 10_000_000_000 {
            n * 1000
        } else {
            n
        }),
        ValueRef::Real(f) => {
            let n = f as i64;
            Some(if n > 0 && n < 10_000_000_000 {
                n * 1000
            } else {
                n
            })
        }
        ValueRef::Text(bytes) => {
            let s = std::str::from_utf8(bytes).ok()?.trim();
            if let Ok(n) = s.parse::<i64>() {
                return Some(if n > 0 && n < 10_000_000_000 {
                    n * 1000
                } else {
                    n
                });
            }
            let normalized = if s.len() > 10 && s.as_bytes()[10] == b' ' {
                let mut owned = s.to_string();
                owned.replace_range(10..11, "T");
                owned
            } else {
                s.to_string()
            };
            let at = time::OffsetDateTime::parse(
                &normalized,
                &time::format_description::well_known::Rfc3339,
            )
            .ok()?;
            i64::try_from(at.unix_timestamp_nanos() / 1_000_000).ok()
        }
        ValueRef::Null | ValueRef::Blob(_) => None,
    }
}

/// Derive `(conversation_summaries.db path, conversation_id)` from an AGY
/// transcript path `<data_dir>/brain/<conversation_id>/.system_generated/logs/transcript*.jsonl`.
///
/// Purely path-based so both production (`~/.gemini/antigravity-cli/...`) and
/// isolated test tempdirs resolve their own sibling `conversation_summaries.db`
/// without ever reading global user home state.
pub fn summary_db_and_id_from_transcript(path: &Path) -> Option<(PathBuf, String)> {
    let logs = path.parent()?;
    if logs.file_name().and_then(|n| n.to_str()) != Some("logs") {
        return None;
    }
    let sys_gen = logs.parent()?;
    if sys_gen.file_name().and_then(|n| n.to_str()) != Some(".system_generated") {
        return None;
    }
    let conv_dir = sys_gen.parent()?;
    let cid = conv_dir.file_name()?.to_str()?;
    if !safe_conversation_id(cid) {
        return None;
    }
    let brain_dir = conv_dir.parent()?;
    if brain_dir.file_name().and_then(|n| n.to_str()) != Some("brain") {
        return None;
    }
    let data_dir = brain_dir.parent()?;
    Some((data_dir.join("conversation_summaries.db"), cid.to_string()))
}

/// Locate a conversation's transcript under `data_dir`: prefers
/// `transcript_full.jsonl`, falls back to `transcript.jsonl`.
pub fn transcript_path_in(data_dir: &Path, conversation_id: &str) -> Option<PathBuf> {
    if !safe_conversation_id(conversation_id) {
        return None;
    }
    let logs = data_dir
        .join("brain")
        .join(conversation_id)
        .join(".system_generated")
        .join("logs");
    let full = logs.join("transcript_full.jsonl");
    if full.is_file() {
        return Some(full);
    }
    let compact = logs.join("transcript.jsonl");
    if compact.is_file() {
        return Some(compact);
    }
    None
}

/// Locate a conversation's transcript under the default [`data_dir`].
pub fn transcript_path(conversation_id: &str) -> Option<String> {
    transcript_path_in(&data_dir()?, conversation_id).map(|p| p.to_string_lossy().into_owned())
}

/// Read the last active model+effort slug (e.g. `"gemini-4-neon-high"`,
/// `"gemini-4-neon-xhigh"`, `"claude-opus-5-5-medium"`) recorded in an AGY
/// conversation's transcript.
///
/// Why this is needed on `agy --conversation <id>` restore: `agy` persists
/// interactive `/model` and `/effort` selections only to the single global
/// `~/.gemini/antigravity-cli/settings.json`, not per conversation. Resuming
/// without `--model` therefore forces every restored session onto whichever
/// model/effort happened to be chosen most recently in any session on the
/// machine. Passing the conversation's own latest recorded `--model <slug>`
/// restores both its exact model family and reasoning effort without modifying
/// global `settings.json`.
pub fn read_last_conversation_model(
    conversation_id: &str,
    transcript_hint: Option<&str>,
) -> Option<String> {
    let dir = data_dir();
    read_last_conversation_model_in(dir.as_deref(), conversation_id, transcript_hint)
}

/// Pure, testable variant of [`read_last_conversation_model`] taking an
/// explicit `data_dir`.
pub fn read_last_conversation_model_in(
    data_dir: Option<&Path>,
    conversation_id: &str,
    transcript_hint: Option<&str>,
) -> Option<String> {
    if !safe_conversation_id(conversation_id) {
        return None;
    }
    let mut candidates: Vec<PathBuf> = Vec::new();
    // Prefer compact `transcript.jsonl` over `transcript_full.jsonl` — it keeps
    // every `PLANNER_RESPONSE` `"model"` field intact while staying orders of
    // magnitude smaller to tail-scan.
    if let Some(dir) = data_dir {
        let logs = dir
            .join("brain")
            .join(conversation_id)
            .join(".system_generated")
            .join("logs");
        push_unique(&mut candidates, logs.join("transcript.jsonl"));
    }
    if let Some(hint) = transcript_hint.map(str::trim).filter(|s| !s.is_empty()) {
        let hint_path = PathBuf::from(hint);
        if hint_path.file_name().and_then(|n| n.to_str()) == Some("transcript_full.jsonl") {
            if let Some(parent) = hint_path.parent() {
                push_unique(&mut candidates, parent.join("transcript.jsonl"));
            }
        }
        push_unique(&mut candidates, hint_path);
    }
    if let Some(dir) = data_dir {
        let logs = dir
            .join("brain")
            .join(conversation_id)
            .join(".system_generated")
            .join("logs");
        push_unique(&mut candidates, logs.join("transcript_full.jsonl"));
    }

    for path in candidates {
        if !path.is_file() {
            continue;
        }
        if let Some(model) = scan_transcript_tail_for_model(&path) {
            return Some(model);
        }
    }
    None
}

fn push_unique(list: &mut Vec<PathBuf>, path: PathBuf) {
    if !list.iter().any(|existing| existing == &path) {
        list.push(path);
    }
}

fn scan_transcript_tail_for_model(path: &Path) -> Option<String> {
    use std::io::{Read, Seek, SeekFrom};

    let mut file = File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    if len == 0 {
        return None;
    }
    // Progressive tail windows: 256 KiB handles normal turns in <1ms; larger
    // windows cover sessions whose tail has huge tool outputs before the last
    // `PLANNER_RESPONSE`.
    for &window in &[256 * 1024u64, 2 * 1024 * 1024u64, 8 * 1024 * 1024u64] {
        let offset = len.saturating_sub(window);
        file.seek(SeekFrom::Start(offset)).ok()?;
        let to_read = usize::try_from(len - offset).ok()?;
        let mut buf = vec![0u8; to_read];
        file.read_exact(&mut buf).ok()?;
        let text = String::from_utf8_lossy(&buf);
        let slice = if offset > 0 {
            // Skip the potentially truncated leading line.
            match text.find('\n') {
                Some(idx) => &text[idx + 1..],
                None => continue,
            }
        } else {
            &text
        };
        for line in slice.lines().rev() {
            if !line.contains("\"model\"") {
                continue;
            }
            let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
                continue;
            };
            let is_model_turn = v.get("type").and_then(|t| t.as_str()) == Some("PLANNER_RESPONSE")
                || v.get("source").and_then(|s| s.as_str()) == Some("MODEL");
            if !is_model_turn {
                continue;
            }
            if let Some(raw) = v.get("model").and_then(|m| m.as_str()) {
                if let Some(clean) = normalize_agy_model_slug(raw) {
                    return Some(clean);
                }
            }
        }
        if offset == 0 {
            break;
        }
    }
    None
}

/// Validate and normalize an AGY transcript model slug into a CLI `--model`
/// argument value (e.g. `gemini-4-hydrogen-tiered-high` →
/// `gemini-4-hydrogen-high`).
pub fn normalize_agy_model_slug(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > 128
        || trimmed.starts_with('-')
        || !trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':' | b'/'))
    {
        return None;
    }
    Some(trimmed.replace("-tiered-", "-"))
}

fn safe_conversation_id(id: &str) -> bool {
    !id.is_empty()
        && id != "."
        && id != ".."
        && !id.chars().any(|c| c == '/' || c == '\\' || c.is_control())
}

/// Non-interactive `agy` subcommands that must never be registered as sessions.
const NON_INTERACTIVE_SUBCOMMANDS: &[&str] = &[
    "acp",
    "remote-control",
    "conversations",
    "models",
    "agent",
    "agents",
    "mcp",
    "plugin",
    "plugins",
    "auth",
    "help",
    "version",
    "update",
    "install",
    "changelog",
    "mic-serve",
    "usage",
];

/// Flags that take a following argument, so their value is not mistaken for a
/// subcommand.
const VALUE_FLAGS: &[&str] = &[
    "--model",
    "--effort",
    "--mode",
    "--agent",
    "--project",
    "--conversation",
    "-r",
    "--resume",
    "--settings",
    "--add-dir",
    "--print-timeout",
    "--log-file",
    "--output-format",
    "--input-format",
    "--json-schema",
    "--cwd",
    "-C",
    "--sandbox-profile",
];

/// Whether `argv` (program name first) invokes `agy` in headless / print mode
/// or a non-interactive subcommand (P3 probe: `agy -p` fires all hooks without
/// setting a dedicated env var, so argv is the sole reliable filter).
pub fn is_headless_argv(argv: &[String]) -> bool {
    let mut i = 1;
    let mut seen_positional = false;
    while i < argv.len() {
        let arg = argv[i].as_str();
        i += 1;
        if arg == "--" {
            break;
        }
        if matches!(arg, "-p" | "--print" | "--prompt")
            || arg.starts_with("--print=")
            || arg.starts_with("--prompt=")
        {
            return true;
        }
        if arg.starts_with('-') {
            if !arg.contains('=') && VALUE_FLAGS.contains(&arg) && i < argv.len() {
                i += 1;
            }
            continue;
        }
        if !seen_positional {
            seen_positional = true;
            if NON_INTERACTIVE_SUBCOMMANDS.contains(&arg) {
                return true;
            }
        }
    }
    false
}

/// Whitespace-split variant of [`is_headless_argv`] for `ps -ww -o args=` lines.
pub fn is_headless_cmdline(cmdline: &str) -> bool {
    let words: Vec<String> = cmdline.split_whitespace().map(String::from).collect();
    is_headless_argv(&words)
}
