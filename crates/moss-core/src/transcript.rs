//! Reading Claude Code transcripts (JSON lines), without loading them whole:
//! they grow to tens of megabytes.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

const CHUNK: u64 = 64 * 1024;
/// Longer lines are skipped: nothing cc-moss looks for is that long.
const MAX_LINE: usize = 8 << 20;
/// Stop looking after this many bytes from the end. A rename or turn record
/// further back is not found; reading more on every picker refresh costs
/// more than it is worth.
const SCAN_BUDGET: u64 = 32 << 20;

/// The session name from the last `/rename` (a `custom-title` record),
/// searching backwards from the end of the file.
///
/// Claude Code does not always put the name in hook payloads (e.g. after
/// `--resume`), but it always records renames in the transcript.
pub fn last_custom_title(path: &Path) -> Option<String> {
    custom_title_since(path, 0).0
}

/// Like [`last_custom_title`], but only reads bytes from offset `from` on
/// (a size returned by an earlier call). Returns the title, if any, and the
/// size scanned up to, so a caller can resume where it stopped.
pub fn custom_title_since(path: &Path, from: u64) -> (Option<String>, u64) {
    let Ok(mut file) = File::open(path) else {
        return (None, from);
    };
    let Ok(size) = file.metadata().map(|m| m.len()) else {
        return (None, from);
    };
    // A file that shrank was replaced: read it all again.
    let from = if from > size { 0 } else { from };
    (scan_back(&mut file, from, size, custom_title), size)
}

/// Grace period before trusting AGY's `CASCADE_RUN_STATUS_IDLE` over a recent
/// `USER_INPUT` JSONL line when `last_modified_time` has not yet moved past it.
const AGY_IDLE_GRACE: std::time::Duration = std::time::Duration::from_secs(5);

struct TurnStateHit {
    open: bool,
    is_agy: bool,
    at_ms: Option<i64>,
}

/// Whether Claude Code or Antigravity is in the middle of a turn, judged by
/// the last record that says so: `Some(false)` once the turn ended or the user
/// interrupted it, `Some(true)` while it waits on the model or a tool, `None`
/// when the transcript is missing or says nothing yet.
///
/// For Antigravity (`agy`), if the transcript ends on an open `USER_INPUT` /
/// `PLANNER_RESPONSE` (which happens when AGY hits a backend API error such as
/// 404/429/500 and aborts to the prompt without appending `ERROR_MESSAGE` to
/// `transcript_full.jsonl`), this cross-checks the sibling
/// `conversation_summaries.db` and returns `Some(false)` when AGY itself
/// already settled back to `CASCADE_RUN_STATUS_IDLE` (`not_fully_idle = 0`)
/// or `killed = 1`.
///
/// Unlike `claude agents`, background shells and agents still running after
/// the turn do not count.
pub fn turn_open(path: &Path) -> Option<bool> {
    let mut file = File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    let size = meta.len();
    let hit = scan_back(&mut file, 0, size, turn_state_hit)?;
    if hit.open && hit.is_agy {
        if let Some((db_path, cid)) = crate::agent::agy::summary_db_and_id_from_transcript(path) {
            if let Some(summary) = crate::agent::agy::read_summary_by_id(&db_path, &cid) {
                if summary.killed {
                    return Some(false);
                }
                let db_idle = summary.status.as_deref() == Some("CASCADE_RUN_STATUS_IDLE")
                    && !summary.not_fully_idle;
                if db_idle {
                    let db_updated_after_input = match (summary.last_modified_time, hit.at_ms) {
                        (Some(db_ms), Some(in_ms)) => db_ms >= in_ms,
                        _ => false,
                    };
                    let transcript_quiet = meta
                        .modified()
                        .ok()
                        .and_then(|m| std::time::SystemTime::now().duration_since(m).ok())
                        .is_some_and(|age| age >= AGY_IDLE_GRACE);
                    if db_updated_after_input || transcript_quiet || hit.at_ms.is_none() {
                        return Some(false);
                    }
                }
            }
        }
    }
    Some(hit.open)
}

/// Real-time execution phase inferred from the tail of a transcript file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TranscriptActivity {
    /// Model is generating or thinking without a currently pending tool call.
    Thinking,
    /// Model requested a tool call (sanitized tool name only, never raw args).
    Tool(String),
    /// Transcript explicitly recorded an error response.
    Error(String),
    /// Turn ended cleanly.
    Done,
}

/// Inspect the last 64 KiB of `path` to infer what the agent is currently
/// doing (thinking, invoking a specific tool, errored, or finished).
pub fn latest_activity(path: &Path) -> Option<TranscriptActivity> {
    let mut file = File::open(path).ok()?;
    let size = file.metadata().ok()?.len();
    scan_back_at(&mut file, 0, size, CHUNK, |line, _| activity_of_line(line))
        .ok()
        .flatten()
}

fn sanitize_tool_name(raw: &str) -> Option<String> {
    let clean: String = raw
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(64)
        .collect();
    (!clean.is_empty()).then_some(clean)
}

fn activity_of_line(line: &[u8]) -> Option<TranscriptActivity> {
    let v: serde_json::Value = serde_json::from_slice(line).ok()?;
    match v.get("type")?.as_str()? {
        "system" => match v.get("subtype")?.as_str()? {
            "turn_duration" | "stop_hook_summary" => Some(TranscriptActivity::Done),
            _ => None,
        },
        "assistant" => {
            if v.get("isApiErrorMessage").and_then(|b| b.as_bool()) == Some(true) {
                let hint = v
                    .get("message")
                    .and_then(|m| m.get("content"))
                    .and_then(first_text)
                    .map(|s| s.trim().chars().take(120).collect::<String>())
                    .unwrap_or_else(|| "API error".into());
                return Some(TranscriptActivity::Error(hint));
            }
            let message = v.get("message")?;
            let stop = message.get("stop_reason").and_then(|s| s.as_str());
            if stop == Some("end_turn") {
                return Some(TranscriptActivity::Done);
            }
            if let Some(parts) = message.get("content").and_then(|c| c.as_array()) {
                if let Some(name) = parts.iter().rev().find_map(|p| {
                    (p.get("type").and_then(|t| t.as_str()) == Some("tool_use"))
                        .then(|| p.get("name").and_then(|n| n.as_str()))
                        .flatten()
                        .and_then(sanitize_tool_name)
                }) {
                    return Some(TranscriptActivity::Tool(name));
                }
            }
            Some(TranscriptActivity::Thinking)
        }
        "user" if v.get("isMeta").and_then(|m| m.as_bool()) == Some(true) => None,
        "user" if v.get("isCompactSummary").and_then(|m| m.as_bool()) == Some(true) => None,
        "user" => {
            let text = first_text(v.get("message")?.get("content")?);
            match text {
                Some(t) if t.starts_with("[Request interrupted by user") => {
                    Some(TranscriptActivity::Done)
                }
                Some(t) if LOCAL_COMMAND.iter().any(|tag| t.starts_with(tag)) => None,
                _ => Some(TranscriptActivity::Thinking),
            }
        }
        "api-request" => Some(TranscriptActivity::Thinking),
        "USER_INPUT" => {
            if matches!(
                v.get("source").and_then(|s| s.as_str()),
                Some("SYSTEM" | "SYSTEM_SDK")
            ) {
                None
            } else {
                Some(TranscriptActivity::Thinking)
            }
        }
        "PLANNER_RESPONSE" => match v.get("status").and_then(|s| s.as_str()) {
            Some("RUNNING") => {
                if let Some(name) = v
                    .get("tool_calls")
                    .and_then(|t| t.as_array())
                    .and_then(|a| a.last())
                    .and_then(|tc| tc.get("name").and_then(|n| n.as_str()))
                    .and_then(sanitize_tool_name)
                {
                    Some(TranscriptActivity::Tool(name))
                } else {
                    Some(TranscriptActivity::Thinking)
                }
            }
            Some("ERROR") => {
                let hint = v
                    .get("error")
                    .and_then(agy_content_text)
                    .or_else(|| v.get("content").and_then(agy_content_text))
                    .map(|s| s.chars().take(120).collect())
                    .unwrap_or_else(|| "planner error".into());
                Some(TranscriptActivity::Error(hint))
            }
            Some("DONE") => {
                if let Some(name) = v
                    .get("tool_calls")
                    .and_then(|t| t.as_array())
                    .and_then(|a| a.last())
                    .and_then(|tc| tc.get("name").and_then(|n| n.as_str()))
                    .and_then(sanitize_tool_name)
                {
                    Some(TranscriptActivity::Tool(name))
                } else {
                    Some(TranscriptActivity::Done)
                }
            }
            _ => None,
        },
        "ERROR_MESSAGE" => {
            let hint = v
                .get("error")
                .and_then(agy_content_text)
                .or_else(|| v.get("content").and_then(agy_content_text))
                .map(|s| s.chars().take(120).collect())
                .unwrap_or_else(|| "backend error".into());
            Some(TranscriptActivity::Error(hint))
        }
        _ => None,
    }
}

fn turn_state_hit(line: &[u8]) -> Option<TurnStateHit> {
    let v: serde_json::Value = serde_json::from_slice(line).ok()?;
    let message = v.get("message");
    match v.get("type")?.as_str()? {
        "system" => match v.get("subtype")?.as_str()? {
            "turn_duration" | "stop_hook_summary" => Some(TurnStateHit {
                open: false,
                is_agy: false,
                at_ms: None,
            }),
            _ => None,
        },
        "assistant" => {
            let stop = message?.get("stop_reason")?.as_str()?;
            Some(TurnStateHit {
                open: stop != "end_turn",
                is_agy: false,
                at_ms: None,
            })
        }
        // Meta records and local slash commands (`/rename`) do not start a turn,
        // and neither does a compaction summary: Claude Code writes it as the
        // user's, also when it compacts an idle session (F66). Looking past
        // it finds whether the turn before the compaction was still open.
        "user" if v.get("isMeta").and_then(|m| m.as_bool()) == Some(true) => None,
        "user" if v.get("isCompactSummary").and_then(|m| m.as_bool()) == Some(true) => None,
        "user" => {
            let text = first_text(message?.get("content")?);
            let open = match text {
                Some(t) if t.starts_with("[Request interrupted by user") => false,
                Some(t) if LOCAL_COMMAND.iter().any(|tag| t.starts_with(tag)) => return None,
                _ => true,
            };
            Some(TurnStateHit {
                open,
                is_agy: false,
                at_ms: None,
            })
        }
        "api-request" => Some(TurnStateHit {
            open: true,
            is_agy: false,
            at_ms: None,
        }),
        // Antigravity CLI (`agy`) transcript records.
        "USER_INPUT" => {
            if matches!(
                v.get("source").and_then(|s| s.as_str()),
                Some("SYSTEM" | "SYSTEM_SDK")
            ) {
                None
            } else {
                Some(TurnStateHit {
                    open: true,
                    is_agy: true,
                    at_ms: agy_timestamp_ms(&v),
                })
            }
        }
        "PLANNER_RESPONSE" => match v.get("status").and_then(|s| s.as_str()) {
            Some("RUNNING") => Some(TurnStateHit {
                open: true,
                is_agy: true,
                at_ms: agy_timestamp_ms(&v),
            }),
            Some("ERROR") => Some(TurnStateHit {
                open: false,
                is_agy: true,
                at_ms: agy_timestamp_ms(&v),
            }),
            Some("DONE") => {
                let has_tools = v
                    .get("tool_calls")
                    .and_then(|t| t.as_array())
                    .is_some_and(|a| !a.is_empty());
                Some(TurnStateHit {
                    open: has_tools,
                    is_agy: true,
                    at_ms: agy_timestamp_ms(&v),
                })
            }
            _ => None,
        },
        "ERROR_MESSAGE" => Some(TurnStateHit {
            open: false,
            is_agy: true,
            at_ms: agy_timestamp_ms(&v),
        }),
        _ => None,
    }
}

/// Records Claude Code writes as the user's for things that never reach the
/// model as words: local slash commands, and `!` shell commands with their
/// output (which can hold anything a command printed, keys included).
const LOCAL_COMMAND: [&str; 6] = [
    "<command-name>",
    "<command-message>",
    "<local-command-",
    "<bash-input>",
    "<bash-stdout>",
    "<bash-stderr>",
];

fn first_text(content: &serde_json::Value) -> Option<&str> {
    match content {
        serde_json::Value::String(s) => Some(s.as_str()),
        serde_json::Value::Array(parts) => parts
            .iter()
            .find_map(|p| p.get("text").and_then(|t| t.as_str())),
        _ => None,
    }
}

/// Feed lines to `pick` from the last one back to offset `from`, stopping at
/// the first answer.
///
/// Bounded so a huge transcript cannot stall a hook or the picker: a line
/// longer than [`MAX_LINE`] (a pasted image, a large tool result) is skipped
/// without being collected, and the scan gives up after [`SCAN_BUDGET`]
/// bytes. Pieces of a line cut by chunk boundaries are joined once, when
/// the line's start is found, so the cost stays linear in the bytes read.
fn scan_back<T>(
    file: &mut File,
    from: u64,
    size: u64,
    mut pick: impl FnMut(&[u8]) -> Option<T>,
) -> Option<T> {
    scan_back_at(file, from, size, SCAN_BUDGET, |line, _| pick(line))
        .ok()
        .flatten()
}

fn scan_back_at<T>(
    file: &mut File,
    from: u64,
    size: u64,
    budget: u64,
    mut pick: impl FnMut(&[u8], u64) -> Option<T>,
) -> std::io::Result<Option<T>> {
    let mut pos = size;
    // The line that continues into later chunks, as pieces, latest first.
    let mut tail: Vec<Vec<u8>> = Vec::new();
    let mut tail_len = 0usize;
    // The current line is over MAX_LINE: drop it once its start is reached.
    let mut skipping = false;
    while pos > from {
        if size - pos >= budget {
            return Ok(None);
        }
        let start = pos
            .saturating_sub(CHUNK)
            .max(from)
            .max(size.saturating_sub(budget));
        let mut buf = vec![0; (pos - start) as usize];
        file.seek(SeekFrom::Start(start))?;
        file.read_exact(&mut buf)?;
        // `from` is a line boundary; any other chunk start may cut a line.
        let at_line_start = start == from;
        let last_nl = buf.iter().rposition(|b| *b == b'\n');
        if last_nl.is_none() && !at_line_start {
            // The whole chunk is the middle of one line.
            if !skipping {
                tail_len += buf.len();
                tail.push(buf);
                if tail_len > MAX_LINE {
                    tail.clear();
                    tail_len = 0;
                    skipping = true;
                }
            }
            pos = start;
            continue;
        }
        // The line that ends after this chunk starts here.
        let cut = last_nl.map_or(0, |n| n + 1);
        if !skipping {
            let mut line = buf[cut..].to_vec();
            for piece in tail.drain(..).rev() {
                line.extend_from_slice(&piece);
            }
            if line.len() <= MAX_LINE {
                if let Some(answer) = pick(&line, start + cut as u64) {
                    return Ok(Some(answer));
                }
            }
        }
        tail.clear();
        tail_len = 0;
        skipping = false;
        if let Some(last) = last_nl {
            // Whole lines inside the chunk; the piece before the first
            // newline may be cut, so it waits for the next chunk.
            let first = if at_line_start {
                0
            } else {
                let nl = buf.iter().position(|b| *b == b'\n').unwrap_or(last);
                tail_len = nl;
                tail.push(buf[..nl].to_vec());
                nl + 1
            };
            if first <= last {
                let mut end = start + last as u64;
                for line in buf[first..last].split(|b| *b == b'\n').rev() {
                    let offset = end - line.len() as u64;
                    end = offset.saturating_sub(1);
                    if let Some(answer) = pick(line, offset) {
                        return Ok(Some(answer));
                    }
                }
            }
        }
        pos = start;
    }
    Ok(None)
}

fn custom_title(line: &[u8]) -> Option<String> {
    let needle = b"custom-title";
    if !line.windows(needle.len()).any(|w| w == needle) {
        return None;
    }
    let v: serde_json::Value = serde_json::from_slice(line).ok()?;
    if v.get("type")?.as_str()? != "custom-title" {
        return None;
    }
    v.get("customTitle")?
        .as_str()
        .filter(|t| !t.is_empty())
        .map(String::from)
}

/// The last thing the user typed (not a tool result, meta record, local
/// command or interrupt), and when, in Unix milliseconds; searching back
/// from the end, bounded like the rest of this file.
pub fn last_prompt(path: &Path) -> Option<(String, i64)> {
    let mut file = File::open(path).ok()?;
    let size = file.metadata().ok()?.len();
    scan_back(&mut file, 0, size, prompt)
}

/// Whether the user ever typed anything here: what [`last_prompt`] reads,
/// and also slash commands and `!` shell commands, reading from the start
/// and stopping at the first. An error (`NotFound` for a transcript that
/// is gone) is the caller's to weigh.
pub fn has_prompt(path: &Path) -> std::io::Result<bool> {
    use std::io::BufRead;
    let mut reader = std::io::BufReader::new(File::open(path)?);
    let mut line = Vec::new();
    loop {
        line.clear();
        if reader.read_until(b'\n', &mut line)? == 0 {
            return Ok(false);
        }
        if prompt(&line).is_some() || typed_command(&line) {
            return Ok(true);
        }
    }
}

/// A slash command or `!` shell command the user typed (which
/// [`last_prompt`] leaves out), not its output.
fn typed_command(line: &[u8]) -> bool {
    let needle = b"\"user\"";
    if !line.windows(needle.len()).any(|w| w == needle) {
        return false;
    }
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(line) else {
        return false;
    };
    let typed = ["<command-name>", "<command-message>", "<bash-input>"];
    v.get("type").and_then(|t| t.as_str()) == Some("user")
        && v.get("isMeta").and_then(|m| m.as_bool()) != Some(true)
        && v.get("message")
            .and_then(|m| m.get("content"))
            .and_then(first_text)
            .is_some_and(|t| typed.iter().any(|tag| t.trim_start().starts_with(tag)))
}

fn prompt(line: &[u8]) -> Option<(String, i64)> {
    if let Some(hit) = claude_prompt(line) {
        return Some(hit);
    }
    agy_user_input(line)
}

fn claude_prompt(line: &[u8]) -> Option<(String, i64)> {
    let needle = b"\"user\"";
    if !line.windows(needle.len()).any(|w| w == needle) {
        return None;
    }
    let v: serde_json::Value = serde_json::from_slice(line).ok()?;
    // Meta records and the summary a compaction writes are Claude Code's.
    let flag = |k: &str| v.get(k).and_then(|m| m.as_bool()) == Some(true);
    if v.get("type")?.as_str()? != "user" || flag("isMeta") || flag("isCompactSummary") {
        return None;
    }
    let content = v.get("message")?.get("content")?;
    let tool_result = content.as_array().is_some_and(|parts| {
        parts
            .iter()
            .any(|p| p.get("type").and_then(|t| t.as_str()) == Some("tool_result"))
    });
    if tool_result {
        return None;
    }
    let text = first_text(content)?.trim();
    if text.is_empty()
        || text.starts_with("[Request interrupted")
        || LOCAL_COMMAND.iter().any(|tag| text.starts_with(tag))
        || crate::slot::is_notice(text)
    {
        return None;
    }
    let at = time::OffsetDateTime::parse(
        v.get("timestamp")?.as_str()?,
        &time::format_description::well_known::Rfc3339,
    )
    .ok()?;
    let ms = i64::try_from(at.unix_timestamp_nanos() / 1_000_000).ok()?;
    Some((text.to_string(), ms))
}

fn agy_user_input(line: &[u8]) -> Option<(String, i64)> {
    let needle = b"\"USER_INPUT\"";
    if !line.windows(needle.len()).any(|w| w == needle) {
        return None;
    }
    let v: serde_json::Value = serde_json::from_slice(line).ok()?;
    if v.get("type")?.as_str()? != "USER_INPUT" {
        return None;
    }
    if matches!(
        v.get("source").and_then(|s| s.as_str()),
        Some("SYSTEM" | "SYSTEM_SDK")
    ) {
        return None;
    }
    let text = agy_content_text(v.get("content")?)?;
    Some((text, agy_timestamp_ms(&v).unwrap_or(0)))
}

fn agy_planner_response(line: &[u8]) -> Option<(String, i64)> {
    let needle = b"\"PLANNER_RESPONSE\"";
    if !line.windows(needle.len()).any(|w| w == needle) {
        return None;
    }
    let v: serde_json::Value = serde_json::from_slice(line).ok()?;
    if v.get("type")?.as_str()? != "PLANNER_RESPONSE" {
        return None;
    }
    let text = agy_content_text(v.get("content")?)?;
    Some((text, agy_timestamp_ms(&v).unwrap_or(0)))
}

/// Extract an `ERROR_MESSAGE` record from one AGY transcript line, if present.
pub fn agy_error_message(line: &[u8]) -> Option<(String, i64)> {
    let needle = b"\"ERROR_MESSAGE\"";
    if !line.windows(needle.len()).any(|w| w == needle) {
        return None;
    }
    let v: serde_json::Value = serde_json::from_slice(line).ok()?;
    if v.get("type")?.as_str()? != "ERROR_MESSAGE" {
        return None;
    }
    let text = v
        .get("error")
        .and_then(agy_content_text)
        .or_else(|| v.get("content").and_then(agy_content_text))?;
    Some((text, agy_timestamp_ms(&v).unwrap_or(0)))
}

/// The most recent `ERROR_MESSAGE` recorded in an AGY transcript.
pub fn last_agy_error(path: &Path) -> Option<(String, i64)> {
    let mut file = File::open(path).ok()?;
    let size = file.metadata().ok()?.len();
    scan_back(&mut file, 0, size, agy_error_message)
}

fn agy_content_text(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::String(s) => {
            let trimmed = s.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_string())
        }
        serde_json::Value::Array(parts) => {
            let texts: Vec<&str> = parts
                .iter()
                .filter_map(|p| {
                    p.as_str()
                        .or_else(|| p.get("text").and_then(|t| t.as_str()))
                })
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .collect();
            (!texts.is_empty()).then(|| texts.join("\n"))
        }
        serde_json::Value::Object(map) => map
            .get("text")
            .or_else(|| map.get("message"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(String::from),
        _ => None,
    }
}

fn agy_timestamp_ms(v: &serde_json::Value) -> Option<i64> {
    let raw = v.get("created_at").or_else(|| v.get("timestamp"))?;
    if let Some(s) = raw.as_str() {
        let at =
            time::OffsetDateTime::parse(s, &time::format_description::well_known::Rfc3339).ok()?;
        i64::try_from(at.unix_timestamp_nanos() / 1_000_000).ok()
    } else {
        raw.as_i64()
    }
}

/// Who said something in a transcript, for the history index (F44).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Speaker {
    /// What the person typed.
    You,
    /// The text of a reply (never its tool calls or thinking).
    Reply,
}

impl Speaker {
    pub fn as_str(self) -> &'static str {
        match self {
            Speaker::You => "you",
            Speaker::Reply => "reply",
        }
    }
}

/// The words in one transcript line worth finding a session by: what the
/// person typed (as [`last_prompt`] reads it) or a reply's text parts.
/// Tool input and output, thinking, meta records and API errors are left out.
pub fn said(line: &[u8]) -> Option<(Speaker, String, i64)> {
    if let Some((text, at)) = prompt(line) {
        return Some((Speaker::You, text, at));
    }
    if let Some((text, at)) = agy_planner_response(line) {
        return Some((Speaker::Reply, text, at));
    }
    let needle = b"\"assistant\"";
    if !line.windows(needle.len()).any(|w| w == needle) {
        return None;
    }
    let v: serde_json::Value = serde_json::from_slice(line).ok()?;
    let flag = |k: &str| v.get(k).and_then(|m| m.as_bool()) == Some(true);
    if v.get("type")?.as_str()? != "assistant" || flag("isMeta") || flag("isApiErrorMessage") {
        return None;
    }
    let parts = v.get("message")?.get("content")?.as_array()?;
    let text: Vec<&str> = parts
        .iter()
        .filter(|p| p.get("type").and_then(|t| t.as_str()) == Some("text"))
        .filter_map(|p| p.get("text").and_then(|t| t.as_str()))
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .collect();
    if text.is_empty() {
        return None;
    }
    let at = time::OffsetDateTime::parse(
        v.get("timestamp")?.as_str()?,
        &time::format_description::well_known::Rfc3339,
    )
    .ok()?;
    let ms = i64::try_from(at.unix_timestamp_nanos() / 1_000_000).ok()?;
    Some((Speaker::Reply, text.join("\n"), ms))
}

/// Extract all searchable user/reply messages from a Claude or AGY transcript.
pub fn extract_messages(path: &Path) -> std::io::Result<Vec<(Speaker, String, i64)>> {
    use std::io::BufRead;
    let mut reader = std::io::BufReader::new(File::open(path)?);
    let mut line = Vec::new();
    let mut out = Vec::new();
    loop {
        line.clear();
        let n = (&mut reader)
            .take((MAX_LINE + 1) as u64)
            .read_until(b'\n', &mut line)?;
        if n == 0 {
            break;
        }
        if n > MAX_LINE {
            let mut sink = Vec::new();
            loop {
                sink.clear();
                let m = (&mut reader)
                    .take(MAX_LINE as u64)
                    .read_until(b'\n', &mut sink)?;
                if m == 0 || sink.last() == Some(&b'\n') {
                    break;
                }
            }
            continue;
        }
        if let Some(msg) = said(&line) {
            out.push(msg);
        }
    }
    Ok(out)
}

/// 最近一条可信主会话响应使用的模型，仅在恢复时读取。
pub fn last_assistant_model(path: &Path) -> Option<String> {
    let mut file = File::open(path).ok()?;
    let size = file.metadata().ok()?.len();
    scan_back(&mut file, 0, size, |line| {
        let v: serde_json::Value = serde_json::from_slice(line).ok()?;
        if !trusted_assistant(&v)
            || v.get("isApiErrorMessage").and_then(|v| v.as_bool()) == Some(true)
        {
            return None;
        }
        safe_model(v.get("message")?.get("model")?.as_str()?)
    })
}

fn trusted_assistant(v: &serde_json::Value) -> bool {
    v.get("type").and_then(|v| v.as_str()) == Some("assistant")
        && !["isSynthetic", "isSidechain"]
            .iter()
            .any(|key| v.get(key).and_then(|v| v.as_bool()) == Some(true))
}

fn safe_model(model: &str) -> Option<String> {
    crate::provider::safe_model(model).then(|| model.to_owned())
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApiFailureKind {
    ModelUnavailable,
    GenericApi,
}

/// 仅允许持久化的安全错误元数据，不包含错误正文。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ApiFailure {
    pub kind: ApiFailureKind,
    pub status: Option<i64>,
    pub model: Option<String>,
    pub at_ms: Option<i64>,
}

#[derive(Debug, Clone)]
pub struct RequestResult {
    pub position: u64,
    pub failure: Option<ApiFailure>,
    pub success: Option<ModelResponse>,
    pub evidence: Option<ModelEvidence>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ModelResponse {
    pub model: String,
    pub at_ms: Option<i64>,
}

/// 仅证明某配置文件版本之后目标模型完成过响应，不证明endpoint或认证。
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ModelEvidence {
    pub session_id: String,
    pub path: String,
    pub generation: String,
    pub epoch: String,
    pub fence_ms: i64,
    pub position: u64,
    pub model: String,
    pub at_ms: i64,
}

/// 返回最新完整结果及完整行边界。读取失败不推进游标。
pub fn request_result_since(
    path: &Path,
    from: u64,
) -> std::io::Result<(Option<RequestResult>, u64)> {
    request_result_for_session(path, from, None)
}

/// 有sessionId的行必须属于当前会话，不能继承clear前的记录。
pub fn request_result_for_session(
    path: &Path,
    from: u64,
    session_id: Option<&str>,
) -> std::io::Result<(Option<RequestResult>, u64)> {
    let mut file = File::open(path)?;
    let size = file.metadata()?.len();
    let from = if from > size { 0 } else { from };
    let mut end = size;
    let (complete, spent) = loop {
        if end <= from || size - end >= SCAN_BUDGET {
            return Ok((None, from));
        }
        let start = end.saturating_sub(CHUNK).max(from);
        let mut bytes = vec![0; (end - start) as usize];
        file.seek(SeekFrom::Start(start))?;
        file.read_exact(&mut bytes)?;
        if let Some(n) = bytes.iter().rposition(|b| *b == b'\n') {
            break (start + n as u64 + 1, size - start);
        }
        end = start;
    };
    let result = scan_back_at(
        &mut file,
        from,
        complete,
        SCAN_BUDGET.saturating_sub(spent),
        |line, position| {
            request_result(line, session_id).map(|mut result| {
                result.position = position;
                result
            })
        },
    )?;
    Ok((result, complete))
}

fn request_result(line: &[u8], session_id: Option<&str>) -> Option<RequestResult> {
    let v: serde_json::Value = serde_json::from_slice(line).ok()?;
    if !trusted_assistant(&v)
        || session_id.is_some_and(|expected| {
            v.get("sessionId")
                .and_then(|v| v.as_str())
                .is_some_and(|actual| actual != expected)
        })
    {
        return None;
    }
    let at_ms = v
        .get("timestamp")
        .and_then(|v| v.as_str())
        .and_then(|s| {
            time::OffsetDateTime::parse(s, &time::format_description::well_known::Rfc3339).ok()
        })
        .and_then(|at| i64::try_from(at.unix_timestamp_nanos() / 1_000_000).ok());
    let message = v.get("message")?;
    if v.get("isApiErrorMessage").and_then(|v| v.as_bool()) != Some(true) {
        // 本地合成响应和没有模型身份的记录，不是可信成功。
        let model = safe_model(message.get("model")?.as_str()?)?;
        let stop = message.get("stop_reason")?.as_str()?;
        if !matches!(
            stop,
            "end_turn"
                | "tool_use"
                | "max_tokens"
                | "stop_sequence"
                | "pause_turn"
                | "refusal"
                | "model_context_window_exceeded"
        ) {
            return None;
        }
        return Some(RequestResult {
            position: 0,
            failure: None,
            success: Some(ModelResponse { model, at_ms }),
            evidence: None,
        });
    }
    let text = message.get("content").and_then(first_text).unwrap_or("");
    let lower = text.to_ascii_lowercase();
    let kind = if lower.contains("unknown provider for model") {
        ApiFailureKind::ModelUnavailable
    } else {
        ApiFailureKind::GenericApi
    };
    let status = v
        .get("status")
        .and_then(|v| v.as_i64())
        .or_else(|| v.get("error")?.get("status")?.as_i64())
        .filter(|n| (100..=599).contains(n))
        .or_else(|| {
            lower
                .strip_prefix("api error:")?
                .split_whitespace()
                .next()?
                .parse::<i64>()
                .ok()
                .filter(|n| (100..=599).contains(n))
        });
    let model = message
        .get("model")
        .and_then(|v| v.as_str())
        .and_then(safe_model);
    Some(RequestResult {
        position: 0,
        failure: Some(ApiFailure {
            kind,
            status,
            model,
            at_ms,
        }),
        success: None,
        evidence: None,
    })
}

/// 包含inode及纳秒时间；相同长度替换也会触发重核。
pub fn request_file_stamp(path: &Path) -> std::io::Result<String> {
    use std::os::unix::fs::MetadataExt;
    let m = std::fs::metadata(path)?;
    Ok(format!(
        "{}:{}:{}:{}:{}:{}:{}",
        m.dev(),
        m.ino(),
        m.len(),
        m.mtime(),
        m.mtime_nsec(),
        m.ctime(),
        m.ctime_nsec()
    ))
}

#[cfg(test)]
mod agy_turn_and_activity_tests {
    use super::*;

    fn write_summaries_db(
        db_path: &Path,
        cid: &str,
        status: &str,
        not_fully_idle: i64,
        modified: &str,
    ) {
        let conn = rusqlite::Connection::open(db_path).unwrap();
        conn.execute(
            "CREATE TABLE conversation_summaries (
                conversation_id TEXT PRIMARY KEY,
                title TEXT,
                status TEXT,
                not_fully_idle INTEGER,
                killed INTEGER,
                last_modified_time TEXT,
                workspace_uris TEXT,
                preview TEXT,
                parent_conversation_id TEXT,
                nesting_depth INTEGER
            )",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO conversation_summaries VALUES (?1, 'Test', ?2, ?3, 0, ?4, '[]', '', '', 0)",
            rusqlite::params![cid, status, not_fully_idle, modified],
        )
        .unwrap();
    }

    #[test]
    fn turn_open_unblocks_agy_dangling_user_input_when_summary_db_is_idle() {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("antigravity-cli");
        let cid = "11111111-2222-3333-4444-555555555555";
        let logs = data_dir
            .join("brain")
            .join(cid)
            .join(".system_generated")
            .join("logs");
        std::fs::create_dir_all(&logs).unwrap();
        let tp = logs.join("transcript_full.jsonl");
        // Reproduce exact AGY 404 failure: transcript ends on USER_INPUT without ERROR_MESSAGE.
        std::fs::write(
            &tp,
            "{\"step_index\":1,\"source\":\"USER_EXPLICIT\",\"type\":\"USER_INPUT\",\"status\":\"DONE\",\"created_at\":\"2026-12-06T10:58:19Z\",\"content\":\"ping\"}\n",
        )
        .unwrap();

        // Without summaries DB, JSONL alone still says open.
        assert_eq!(turn_open(&tp), Some(true));

        // When AGY summary DB reports CASCADE_RUN_STATUS_RUNNING, turn MUST stay open.
        let db = data_dir.join("conversation_summaries.db");
        write_summaries_db(
            &db,
            cid,
            "CASCADE_RUN_STATUS_RUNNING",
            1,
            "2026-12-06 10:58:21.000000+00:00",
        );
        assert_eq!(turn_open(&tp), Some(true));

        // Once AGY aborts to CASCADE_RUN_STATUS_IDLE (not_fully_idle=0) after USER_INPUT,
        // `turn_open` MUST resolve to Some(false) so Moss never deadlocks forever.
        std::fs::remove_file(&db).unwrap();
        write_summaries_db(
            &db,
            cid,
            "CASCADE_RUN_STATUS_IDLE",
            0,
            "2026-12-06 10:58:23.293349+00:00",
        );
        assert_eq!(turn_open(&tp), Some(false));
    }

    #[test]
    fn latest_activity_extracts_sanitized_tool_name_thinking_and_error() {
        let dir = tempfile::tempdir().unwrap();
        let tp = dir.path().join("t.jsonl");

        std::fs::write(
            &tp,
            "{\"type\":\"PLANNER_RESPONSE\",\"status\":\"DONE\",\"tool_calls\":[{\"name\":\"run_command\"}]}\n",
        )
        .unwrap();
        assert_eq!(
            latest_activity(&tp),
            Some(TranscriptActivity::Tool("run_command".into()))
        );

        std::fs::write(
            &tp,
            "{\"type\":\"assistant\",\"message\":{\"role\":\"assistant\",\"stop_reason\":\"tool_use\",\"content\":[{\"type\":\"tool_use\",\"name\":\"Bash\",\"input\":{\"command\":\"secret\"}}]}}\n",
        )
        .unwrap();
        assert_eq!(
            latest_activity(&tp),
            Some(TranscriptActivity::Tool("Bash".into()))
        );

        std::fs::write(
            &tp,
            "{\"type\":\"ERROR_MESSAGE\",\"error\":\"NOT_FOUND (code 404)\"}\n",
        )
        .unwrap();
        assert_eq!(
            latest_activity(&tp),
            Some(TranscriptActivity::Error("NOT_FOUND (code 404)".into()))
        );
    }
}
