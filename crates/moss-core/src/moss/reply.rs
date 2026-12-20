//! Taking Moss's reply to a message from its transcript (reference study
//! §2.2, design K2).
//!
//! Moss's Stop hook (`cc-moss hook moss-stop`) drops a marker in
//! `<home>/stop/` when a turn ends. Then the reply is looked up in the
//! transcript: the user entry stamped after the message went in and holding
//! its end, then the assistant text after it with the **latest timestamp**
//! (lines are not always written in time order), outside side chains, that
//! ended the turn (`end_turn` / `stop_sequence`). The marker can beat the
//! transcript to disk, so it is looked for again for a few seconds. `/clear`
//! moves Moss to a new transcript in the same folder; a newer one there is
//! followed. When none of that finds the reply (the format changed, the file
//! went), a "received" stands in for it so the queue moves on.
//!
//! A turn longer than [`Timing::turn`]: a Moss still working is left alone
//! and its reply is taken late (up to [`Timing::late`]); a Moss stopped at a
//! confirm prompt is reported as waiting, and never sent Esc.

use std::ffi::OsStr;
#[cfg(test)]
use std::fs::File;
use std::fs::OpenOptions;
use std::io::{Read, Seek, SeekFrom};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::Value;

use super::inbox::{self, Pane};

/// Maximum bytes read from a transcript in a single lookup (16 MiB).
const MAX_TRANSCRIPT_READ: u64 = 16 * 1024 * 1024;

/// `<home>/stop/`: one file per ended turn, from Moss's Stop hook.
pub fn stop_dir(home: &Path) -> PathBuf {
    home.join("stop")
}

/// `<home>/waiting`: there while Moss waits on a confirm prompt.
pub fn waiting_path(home: &Path) -> PathBuf {
    home.join("waiting")
}

/// Drop a marker (the Stop hook).
pub fn mark_stop(home: &Path, now_ms: i64) -> std::io::Result<()> {
    mark_stop_with_transcript(home, now_ms, None)
}

/// Drop a stop marker, optionally recording the transcript path reported by
/// the agent's Stop hook (Antigravity passes `transcriptPath` on stdin).
pub fn mark_stop_with_transcript(
    home: &Path,
    now_ms: i64,
    transcript: Option<&str>,
) -> std::io::Result<()> {
    let name = format!("{now_ms:013}-{}", std::process::id());
    // Made if missing (the home too); then used only through its descriptor.
    super::home::ensure_real_dir(home, "stop")?;
    let body = transcript.map(str::trim).unwrap_or("");
    super::dir::Dir::open(home, "stop")?.write(&name, body)
}

/// Take every marker there is. True when there was one.
pub fn take_stops(home: &Path) -> bool {
    take_stops_with_transcript(home).0
}

/// Canonical directories permitted to hold agent transcripts reported by
/// `moss-stop` (`~/.gemini/antigravity-cli/brain` and `~/.claude/projects`,
/// honoring `GEMINI_CONFIG_DIR` / `CLAUDE_CONFIG_DIR` / config overrides).
pub fn default_transcript_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    let mut push = |p: PathBuf| {
        let canon = std::fs::canonicalize(&p).unwrap_or(p);
        if !roots.contains(&canon) {
            roots.push(canon);
        }
    };
    if let Some(agy_data) = crate::agent::agy::data_dir() {
        push(agy_data.join("brain"));
    }
    if let Ok(cfg) = crate::config::Config::load() {
        if let Some(dir) = cfg.agy.config_dir.as_deref() {
            let p = expand_tilde_root(dir);
            if p.is_absolute() {
                push(p.join("antigravity-cli").join("brain"));
            }
        }
        if let Some(dir) = cfg.claude.config_dir.as_deref() {
            let p = expand_tilde_root(dir);
            if p.is_absolute() {
                push(p.join("projects"));
            }
        }
    }
    if let Some(cc) = std::env::var_os("CLAUDE_CONFIG_DIR")
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
    {
        push(cc.join("projects"));
    }
    if let Some(home) = std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
    {
        push(home.join(".claude").join("projects"));
        push(home.join(".gemini").join("antigravity-cli").join("brain"));
    }
    roots
}

fn expand_tilde_root(raw: &str) -> PathBuf {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix('~') {
        if rest.is_empty() || rest.starts_with('/') {
            if let Some(home) = std::env::var_os("HOME").filter(|h| !h.is_empty()) {
                return PathBuf::from(home).join(rest.trim_start_matches('/'));
            }
        }
    }
    PathBuf::from(trimmed)
}

/// Validate a transcript path reported by `moss-stop` before writing or
/// adopting it in the unsandboxed daemon.
///
/// Rejects empty, relative, control-character, non-`.jsonl`, symlinked,
/// non-regular-file (FIFO/device/dir), or out-of-root paths.
pub fn validate_transcript_path(raw: &str, allowed_roots: &[PathBuf]) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        return None;
    }
    let path = Path::new(trimmed);
    if !path.is_absolute() || path.extension() != Some(OsStr::new("jsonl")) {
        return None;
    }
    let meta = std::fs::symlink_metadata(path).ok()?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return None;
    }
    let canon = std::fs::canonicalize(path).ok()?;
    let allowed = allowed_roots.iter().any(|root| {
        let canon_root = std::fs::canonicalize(root).unwrap_or_else(|_| root.clone());
        canon.starts_with(&canon_root)
    });
    allowed.then_some(canon)
}

/// Take every stop marker there is, returning whether any existed and the
/// latest validated transcript path recorded in them (if any).
pub fn take_stops_with_transcript(home: &Path) -> (bool, Option<PathBuf>) {
    take_stops_with_transcript_in(home, &default_transcript_roots())
}

/// Like [`take_stops_with_transcript`] with explicit `allowed_roots` (for tests).
pub fn take_stops_with_transcript_in(
    home: &Path,
    allowed_roots: &[PathBuf],
) -> (bool, Option<PathBuf>) {
    // Never through a link: a linked folder is replaced, not emptied, and
    // the folder is held open while it is emptied (see [`super::dir`]).
    let linked = std::fs::symlink_metadata(stop_dir(home)).is_ok_and(|m| !m.file_type().is_dir());
    let Ok(stop) = super::dir::Dir::open(home, "stop") else {
        return (false, None);
    };
    if linked {
        return (false, None);
    }
    let mut any = false;
    let mut transcript: Option<PathBuf> = None;
    for name in stop.entries().unwrap_or_default() {
        if let Ok(body) = stop.read(&name) {
            if let Some(valid) = validate_transcript_path(&body, allowed_roots) {
                transcript = Some(valid);
            }
        }
        // A link is removed (the link, not what it points at) and counts.
        if stop.remove(&name).is_ok() {
            any = true;
        }
    }
    (any, transcript)
}

/// How long things may take. Tests shorten them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timing {
    /// After a Stop marker, how long the transcript may lag behind it.
    pub settle: Duration,
    /// How often the transcript is read without a marker (a hook that did
    /// not run) and, past `turn`, the screen.
    pub look_every: Duration,
    /// A message whose user entry never shows up is given up after this.
    pub no_start: Duration,
    /// A turn longer than this is checked on screen.
    pub turn: Duration,
    /// A long turn's reply is taken up to this long after the message.
    pub late: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Timing {
            settle: Duration::from_secs(3),
            look_every: Duration::from_secs(2),
            no_start: Duration::from_secs(60),
            turn: Duration::from_secs(300),
            late: Duration::from_secs(30 * 60),
        }
    }
}

/// Clocks of different writers and second-rounded stamps: a user entry
/// stamped up to this much before the paste still counts.
const SKEW_MS: i64 = 2_000;

/// What the transcript holds for one message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    /// No user entry with the message's end after it went in.
    NoUser,
    /// The message is there, its reply not (yet).
    NoReply,
    Reply {
        text: String,
        at_ms: i64,
    },
}

/// One transcript line, as far as claiming goes.
struct Record {
    kind: String,
    at_ms: i64,
    sidechain: bool,
    meta: bool,
    stop: Option<String>,
    text: String,
    /// A user entry that only carries a tool's result.
    tool_result: bool,
}

impl Record {
    /// Something a person (or cc-moss) said, not a tool result or meta.
    fn spoken(&self) -> bool {
        self.kind == "user" && !self.meta && !self.sidechain && !self.tool_result
    }

    /// Claude Code's own mark that a turn ended.
    fn turn_end(&self) -> bool {
        self.kind == "turn_end"
    }
}

fn record(line: &str) -> Option<Record> {
    let v: Value = serde_json::from_str(line).ok()?;
    let kind = v.get("type")?.as_str()?;
    // Antigravity CLI (`agy`) `transcript_full.jsonl` / `transcript.jsonl` records.
    match kind {
        "USER_INPUT" => {
            let at_ms = agy_record_ms(&v)?;
            let meta = matches!(
                v.get("source").and_then(Value::as_str),
                Some("SYSTEM" | "SYSTEM_SDK")
            );
            let text = v.get("content").map(agy_value_text).unwrap_or_default();
            return Some(Record {
                kind: "user".into(),
                at_ms,
                sidechain: false,
                meta,
                stop: None,
                text,
                tool_result: false,
            });
        }
        "PLANNER_RESPONSE" => {
            let at_ms = agy_record_ms(&v)?;
            let status = v.get("status").and_then(Value::as_str);
            let has_tools = v
                .get("tool_calls")
                .and_then(Value::as_array)
                .is_some_and(|a| !a.is_empty());
            let text = v
                .get("content")
                .or_else(|| v.get("error"))
                .map(agy_value_text)
                .unwrap_or_default();
            let stop = (matches!(status, Some("DONE" | "ERROR")) && !has_tools)
                .then(|| "end_turn".to_string());
            return Some(Record {
                kind: "assistant".into(),
                at_ms,
                sidechain: false,
                meta: false,
                stop,
                text,
                tool_result: false,
            });
        }
        "ERROR_MESSAGE" => {
            let at_ms = agy_record_ms(&v)?;
            let text = v
                .get("content")
                .map(agy_value_text)
                .filter(|s| !s.trim().is_empty())
                .or_else(|| v.get("error").map(agy_value_text))
                .unwrap_or_default();
            return Some(Record {
                kind: "assistant".into(),
                at_ms,
                sidechain: false,
                meta: false,
                stop: Some("end_turn".into()),
                text,
                tool_result: false,
            });
        }
        _ => {}
    }
    let kind = kind.to_string();
    let at_ms = parse_ms(v.get("timestamp")?.as_str()?)?;
    let sidechain = v.get("isSidechain").and_then(Value::as_bool) == Some(true);
    if kind == "system" {
        let subtype = v.get("subtype")?.as_str()?;
        if subtype != "turn_duration" && subtype != "stop_hook_summary" {
            return None;
        }
        return Some(Record {
            kind: "turn_end".into(),
            at_ms,
            sidechain,
            meta: false,
            stop: None,
            text: String::new(),
            tool_result: false,
        });
    }
    if kind != "user" && kind != "assistant" {
        return None;
    }
    let message = v.get("message")?;
    let content = message.get("content")?;
    Some(Record {
        kind,
        at_ms,
        sidechain,
        meta: v.get("isMeta").and_then(Value::as_bool) == Some(true),
        stop: message
            .get("stop_reason")
            .and_then(Value::as_str)
            .map(String::from),
        text: text_of(content),
        tool_result: content.as_array().is_some_and(|parts| {
            parts
                .iter()
                .any(|p| p.get("type").and_then(Value::as_str) == Some("tool_result"))
        }),
    })
}

fn text_of(content: &Value) -> String {
    match content {
        Value::String(s) => s.clone(),
        Value::Array(parts) => parts
            .iter()
            .filter(|p| {
                p.get("type")
                    .and_then(Value::as_str)
                    .is_none_or(|t| t == "text")
            })
            .filter_map(|p| p.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

/// RFC 3339 to Unix milliseconds.
pub fn parse_ms(stamp: &str) -> Option<i64> {
    let t =
        time::OffsetDateTime::parse(stamp, &time::format_description::well_known::Rfc3339).ok()?;
    i64::try_from(t.unix_timestamp_nanos() / 1_000_000).ok()
}

fn agy_record_ms(v: &Value) -> Option<i64> {
    for key in ["created_at", "timestamp"] {
        let Some(raw) = v.get(key) else {
            continue;
        };
        if let Some(s) = raw.as_str() {
            if let Some(ms) = parse_ms(s) {
                return Some(ms);
            }
        } else if let Some(n) = raw.as_i64() {
            return Some(if n < 10_000_000_000 { n * 1000 } else { n });
        }
    }
    None
}

fn agy_value_text(value: &Value) -> String {
    if let Some(s) = value.as_str() {
        return s.to_string();
    }
    if let Some(arr) = value.as_array() {
        let mut parts = Vec::new();
        for item in arr {
            let piece = agy_value_text(item);
            if !piece.trim().is_empty() {
                parts.push(piece);
            }
        }
        return parts.join("\n");
    }
    if let Some(obj) = value.as_object() {
        for key in ["text", "content", "message", "value"] {
            if let Some(val) = obj.get(key) {
                let piece = agy_value_text(val);
                if !piece.trim().is_empty() {
                    return piece;
                }
            }
        }
    }
    String::new()
}

/// The lines of `path` from byte `from` on (from 0 when the file is
/// shorter: it was replaced). Opens without following symlinks, rejects
/// non-regular files, and bounds the read to [`MAX_TRANSCRIPT_READ`].
fn lines_from(path: &Path, from: u64) -> Option<Vec<String>> {
    let mut file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
        .ok()?;
    let meta = file.metadata().ok()?;
    if !meta.file_type().is_file() {
        return None;
    }
    let size = meta.len();
    let from = if from > size { 0 } else { from };
    file.seek(SeekFrom::Start(from)).ok()?;
    let mut bytes = Vec::new();
    file.take(MAX_TRANSCRIPT_READ)
        .read_to_end(&mut bytes)
        .ok()?;
    Some(
        String::from_utf8_lossy(&bytes)
            .lines()
            .map(String::from)
            .collect(),
    )
}

/// Look up the reply to the message ending in `tail`, sent at `sent_ms`,
/// in `path` from byte `from` on.
pub fn find(path: &Path, from: u64, tail: &str, sent_ms: i64) -> Found {
    let Some(lines) = lines_from(path, from) else {
        return Found::NoUser;
    };
    let records: Vec<Record> = lines.iter().filter_map(|l| record(l)).collect();
    let asked = records
        .iter()
        .filter(|r| r.spoken() && r.at_ms >= sent_ms - SKEW_MS)
        .filter(|r| inbox::squeeze(&r.text).contains(tail))
        .map(|r| r.at_ms)
        .min();
    let Some(asked) = asked else {
        return Found::NoUser;
    };
    // Up to the next thing said: what follows answers that, not this.
    let until = records
        .iter()
        .filter(|r| r.spoken() && r.at_ms > asked && !r.text.trim().is_empty())
        .map(|r| r.at_ms)
        .min()
        .unwrap_or(i64::MAX);
    let within = |r: &&Record| r.at_ms >= asked && r.at_ms < until && !r.sidechain;
    // Text only: a thinking block can end a turn, too.
    let said: Vec<&Record> = records
        .iter()
        .filter(within)
        .filter(|r| r.kind == "assistant" && !r.text.trim().is_empty())
        .collect();
    let ends_turn = |r: &&&Record| matches!(r.stop.as_deref(), Some("end_turn" | "stop_sequence"));
    let ended = records.iter().filter(within).any(Record::turn_end);
    let mut best: Option<&Record> = None;
    // The text that ended the turn; failing that, once Claude Code marked
    // the turn's end, its last text.
    let pick: Vec<&&Record> = if said.iter().any(|r| ends_turn(&r)) {
        said.iter().filter(ends_turn).collect()
    } else if ended {
        said.iter().collect()
    } else {
        Vec::new()
    };
    for r in pick {
        // By time, not by place in the file; a tie goes to the later line.
        if best.is_none_or(|b| r.at_ms >= b.at_ms) {
            best = Some(r);
        }
    }
    match best {
        Some(r) => Found::Reply {
            text: r.text.trim().to_string(),
            at_ms: r.at_ms,
        },
        None => Found::NoReply,
    }
}

/// After `/clear`: the newest other transcript in the same folder written
/// since `since_ms`.
pub fn newer_transcript(current: &Path, since_ms: i64) -> Option<PathBuf> {
    let dir = current.parent()?;
    let is_agy_full = current.file_name() == Some(OsStr::new("transcript_full.jsonl"));
    let mut best: Option<(i64, PathBuf)> = None;
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        let p = e.path();
        if p == current || p.extension().is_none_or(|x| x != "jsonl") {
            continue;
        }
        // Never follow symlinks or non-regular files when scanning sibling transcripts.
        if !e.file_type().is_ok_and(|t| t.is_file()) {
            continue;
        }
        // AGY writes a compact truncated `transcript.jsonl` alongside
        // `transcript_full.jsonl` in the same logs/ directory; never downgrade.
        if is_agy_full && p.file_name() == Some(OsStr::new("transcript.jsonl")) {
            continue;
        }
        let Some(m) = e.metadata().ok().and_then(|m| m.modified().ok()) else {
            continue;
        };
        let ms = millis(m);
        if ms + SKEW_MS < since_ms {
            continue;
        }
        if best.as_ref().is_none_or(|(b, _)| ms > *b) {
            best = Some((ms, p));
        }
    }
    best.map(|(_, p)| p)
}

fn millis(t: SystemTime) -> i64 {
    t.duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Claude Code waiting on a choice: its permission or question prompt at
/// the bottom of the screen, where the input box would be. The same words
/// higher up, with the input box below them, are only conversation.
pub fn confirm_prompt(screen: &str) -> bool {
    let lines: Vec<String> = inbox::plain(screen).lines().map(String::from).collect();
    let asks = |l: &String| l.contains("Do you want to") || l.contains("Would you like to");
    match (0..lines.len())
        .rev()
        .find(|i| inbox::prompt_line(&lines[*i]))
    {
        // The last prompt is a dialog's first choice.
        Some(i) => {
            let after = inbox::strip_prompt_after(&lines[i]).unwrap_or("");
            after.trim_start().starts_with("1.") || lines[i + 1..].iter().any(asks)
        }
        None => lines.iter().any(asks),
    }
}

/// Which option of a yes-or-no question is selected (`❯` or `>`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Yes,
    No,
}

/// Claude Code asking whether to trust the folder it starts in (a fresh
/// machine, or a home it has not seen), and which answer is selected:
/// Claude Code 2.1.319 selects "No, exit" first, older ones "1. Yes".
/// Only the dialog at the bottom of the screen counts: the same words
/// higher up, with the input box below, are conversation. `None` when the
/// selected option is neither a yes nor a no.
pub fn trust_dialog(screen: &str) -> Option<Choice> {
    let bottom = trust_bottom(screen)?;
    let selected = bottom
        .iter()
        .find_map(|l| inbox::strip_prompt_after(l).map(str::trim_start))?;
    // `1. Yes, proceed` reads as `Yes, proceed`.
    let option = selected
        .split_once(". ")
        .filter(|(n, _)| n.chars().all(|c| c.is_ascii_digit()))
        .map_or(selected, |(_, rest)| rest);
    if option.starts_with("Yes") {
        Some(Choice::Yes)
    } else if option.starts_with("No") {
        Some(Choice::No)
    } else {
        None
    }
}

/// The folder-trust question at the bottom of the screen, whatever its
/// options say (a newer wording [`trust_dialog`] can't read an answer from
/// is still this question).
pub fn trust_question(screen: &str) -> bool {
    trust_bottom(screen).is_some()
}

/// The bottom lines of `screen` when they hold the folder-trust question
/// and no input box.
fn trust_bottom(screen: &str) -> Option<Vec<String>> {
    let plain = inbox::plain(screen);
    let lines: Vec<&str> = plain.lines().filter(|l| !l.trim().is_empty()).collect();
    let bottom = &lines[lines.len().saturating_sub(DIALOG_LINES)..];
    let input_box = bottom
        .windows(2)
        .any(|w| w[0].trim_start().starts_with("───") && inbox::prompt_line(w[1]));
    let text = bottom.join("\n");
    let asks = text.contains("trust the files in this folder")
        || text.contains("Do you trust")
        || text.contains("one you trust");
    (!input_box && asks).then(|| bottom.iter().map(|l| l.to_string()).collect())
}

/// The folder-trust question with its yes option selected: Enter takes
/// that yes.
pub fn trust_prompt(screen: &str) -> bool {
    trust_dialog(screen) == Some(Choice::Yes)
}

/// A choice Claude Code waits on before Moss can be talked to (F59). The
/// daemon only reports it: it never answers one for the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dialog {
    /// The bypass-mode warning (the answer is in Moss's local settings).
    BypassWarning,
    /// Claude Code asking how to sign in.
    Login,
    /// The folder-trust question, still there after the daemon's window
    /// to answer it ([`trust_dialog`]).
    TrustFolder,
    /// First-run welcome / theme / setup wizard (AGY or Claude Code) shown
    /// before the prompt input box is available.
    Onboarding,
    /// Any other choice in its place.
    Unknown,
}

impl Dialog {
    /// The `blocked.kind` of `moss status --json`.
    pub fn as_str(self) -> &'static str {
        match self {
            Dialog::BypassWarning => "bypass_warning",
            Dialog::Login => "login",
            Dialog::TrustFolder => "trust_folder",
            Dialog::Onboarding => "onboarding",
            Dialog::Unknown => "unknown_dialog",
        }
    }
}

/// How many lines at the bottom a blocking dialog fills, at most.
const DIALOG_LINES: usize = 16;

/// The choice Claude Code shows at the bottom of `screen` instead of its
/// input box, when it is one Moss can't get past by itself. The
/// folder-trust question (the daemon answers it), a permission question
/// in a turn (that is `waiting`), a turn running, or the input box: `None`.
pub fn blocking_dialog(screen: &str) -> Option<Dialog> {
    let plain = inbox::plain(screen);
    let lines: Vec<&str> = plain.lines().filter(|l| !l.trim().is_empty()).collect();
    let bottom = &lines[lines.len().saturating_sub(DIALOG_LINES)..];
    let text = bottom.join("\n");
    // The input box (a prompt right under a rule): Claude Code is ready.
    let input_box = bottom.windows(2).any(|w| {
        w[0].trim_start().starts_with("───")
            && inbox::prompt_line(w[1])
            && !w[1].to_lowercase().contains("authorization code...")
            && !w[1].to_lowercase().contains("authorization code…")
    });
    // A turn running, or a permission question in one (`waiting`). Not
    // [`working`]: its "esc to cancel" is also a dialog's footer.
    let in_turn = text.to_lowercase().contains("esc to interrupt")
        || text.contains("Do you want to")
        || text.contains("Would you like to");
    if input_box || in_turn {
        return None;
    }
    if text.contains("trust the files in this folder") || text.contains("one you trust") {
        return None;
    }
    if text.contains("Bypass Permissions mode") && text.contains("Yes, I accept") {
        return Some(Dialog::BypassWarning);
    }
    let lower = text.to_lowercase();
    if text.contains("Select login method")
        || text.contains("Paste code here")
        || lower.contains("sign in with google")
        || lower.contains("sign in to ")
        || lower.contains("enter authorization code")
        || lower.contains("paste the authorization code below")
        || ((lower.contains("authorization code...") || lower.contains("authorization code…"))
            && (lower.contains("accounts.google.com/o/oauth2/auth")
                || lower.contains("your browser should open automatically")))
        || lower.contains("opening browser")
        || lower.contains("login required")
        || lower.contains("please log in")
        || lower.contains("authenticate with")
    {
        return Some(Dialog::Login);
    }
    if lower.contains("welcome to antigravity")
        || lower.contains("welcome to gemini")
        || lower.contains("welcome to claude")
        || lower.contains("choose the text style")
        || lower.contains("choose your theme")
        || lower.contains("select a theme")
        || lower.contains("select theme")
        || lower.contains("first-time setup")
        || lower.contains("initial setup")
        || lower.contains("let's get you set up")
        || lower.contains("terms of service")
        || lower.contains("privacy notice")
        || lower.contains("press enter to continue")
        || (lower.contains("get started") && (lower.contains("enter") || lower.contains("select")))
    {
        return Some(Dialog::Onboarding);
    }
    let choice = bottom.iter().any(|l| inbox::prompt_line(l));
    (choice
        && (text.contains("Enter to confirm")
            || lower.contains("press enter")
            || lower.contains("to select")))
    .then_some(Dialog::Unknown)
}

/// Claude Code or Antigravity working on a turn.
pub fn working(screen: &str) -> bool {
    let text = inbox::plain(screen).to_lowercase();
    text.contains("esc to interrupt") || text.contains("esc to cancel")
}

/// Prefix used in [`Verdict::Received`] when a fast terminal error was observed
/// directly above an idle input prompt.
pub const BACKEND_ERROR_PREFIX: &str = "backend error: ";

/// Inspect the lines immediately above an idle input prompt for an explicit
/// backend/API error banner (e.g. AGY `⚠ NOT_FOUND (code 404): ...` or Claude
/// Code `API Error: ...`).
///
/// Only triggers when the terminal is sitting idle at an empty input box (not
/// working, not waiting on a confirm prompt), and stops scanning upwards at
/// the previous prompt or divider so historical errors earlier in scrollback
/// can never false-trigger.
pub fn extract_terminal_error(screen: &str) -> Option<String> {
    if !inbox::input_empty(screen) || working(screen) || confirm_prompt(screen) {
        return None;
    }
    let plain = inbox::plain(screen);
    let lines: Vec<String> = plain.lines().map(String::from).collect();
    let top = inbox::input_box_top(&lines)?;
    let mut candidate: Option<String> = None;
    let mut non_empty_seen = 0usize;
    for line in lines[..top].iter().rev() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        // Stop at the previous turn's prompt or horizontal divider so older
        // turns' scrollback cannot bleed into the current turn.
        if inbox::prompt_line(trimmed)
            || (trimmed.chars().count() >= 3
                && trimmed
                    .chars()
                    .all(|c| ('\u{2500}'..='\u{257f}').contains(&c)))
        {
            break;
        }
        non_empty_seen += 1;
        if non_empty_seen > 8 {
            break;
        }
        if is_terminal_error_line(trimmed) {
            let redacted = crate::slack::redact_text(trimmed);
            let clean: String = redacted
                .chars()
                .filter(|c| !c.is_control())
                .take(140)
                .collect();
            let clean = clean.trim().to_string();
            if !clean.is_empty() {
                // Keep scanning upward for the primary headline above `Error ID: ...`.
                let is_secondary = clean.to_ascii_lowercase().starts_with("error id:");
                if candidate.is_none() || !is_secondary {
                    candidate = Some(clean);
                }
                if !is_secondary {
                    break;
                }
            }
        }
    }
    candidate
}

fn is_terminal_error_line(trimmed: &str) -> bool {
    if trimmed.starts_with('⚠') || trimmed.starts_with("✖") || trimmed.starts_with("✗") {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    lower.starts_with("api error")
        || lower.starts_with("error:")
        || lower.starts_with("error id:")
        || lower.contains("not_found (code 404)")
        || lower.contains("resource_exhausted")
        || lower.contains("unauthenticated")
        || lower.contains("permission_denied")
        || lower.contains("quota exceeded")
        || lower.contains("rate limit")
        || lower.contains("rate_limit")
        || lower.contains("overloaded_error")
        || lower.contains("credit balance is too low")
}

/// What to do about the message in flight.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// Not yet.
    Wait,
    Reply {
        text: String,
        at_ms: i64,
    },
    /// No reply to be had: say it was received.
    Received(String),
}

/// Looking for the reply to one message.
#[derive(Debug, Clone)]
pub struct Claim {
    transcript: PathBuf,
    from: u64,
    tail: String,
    sent_ms: i64,
    marker_at: Option<i64>,
    next_look: i64,
    waiting: bool,
    timing: Timing,
    last_transcript_size: u64,
    last_screen_hash: Option<u64>,
    last_progress_ms: i64,
    idle_error_strikes: u8,
    idle_closed_strikes: u8,
    last_error_hint: Option<String>,
}

fn hash_plain_screen(screen: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    inbox::plain(screen).hash(&mut h);
    h.finish()
}

impl Claim {
    /// `transcript` as it was when the message went in, and its size then.
    pub fn new(transcript: PathBuf, from: u64, tail: &str, sent_ms: i64, timing: Timing) -> Claim {
        Claim {
            transcript,
            from,
            tail: tail.to_string(),
            sent_ms,
            marker_at: None,
            next_look: sent_ms + ms(timing.look_every),
            waiting: false,
            timing,
            last_transcript_size: from,
            last_screen_hash: None,
            last_progress_ms: sent_ms,
            idle_error_strikes: 0,
            idle_closed_strikes: 0,
            last_error_hint: None,
        }
    }

    /// Moss is stopped at a confirm prompt.
    pub fn waiting(&self) -> bool {
        self.waiting
    }

    pub fn transcript(&self) -> &Path {
        &self.transcript
    }

    /// When this turn was pasted into Moss's terminal (Unix ms).
    pub fn sent_ms(&self) -> i64 {
        self.sent_ms
    }

    /// Most recent Unix ms when transcript growth or terminal output change was observed.
    pub fn last_progress_ms(&self) -> i64 {
        self.last_progress_ms
    }

    /// Sanitized terminal error observed on screen, if any.
    pub fn error_hint(&self) -> Option<&str> {
        self.last_error_hint.as_deref()
    }

    /// Attach or switch to a newly discovered transcript (Antigravity creates
    /// its conversation transcript on the first message or after `/clear`, and
    /// reports its path via `SessionStart` / `Stop`).
    pub fn set_transcript(&mut self, path: PathBuf) {
        if !path.as_os_str().is_empty() && self.transcript != path {
            self.transcript = path;
            self.from = 0;
            self.last_transcript_size = 0;
        }
    }

    /// The transcript, following `/clear` to a newer one.
    fn look(&mut self) -> Found {
        let found = find(&self.transcript, self.from, &self.tail, self.sent_ms);
        if found != Found::NoUser {
            return found;
        }
        if let Some(newer) = newer_transcript(&self.transcript, self.sent_ms) {
            let there = find(&newer, 0, &self.tail, self.sent_ms);
            if there != Found::NoUser {
                self.transcript = newer;
                self.from = 0;
                return there;
            }
        }
        Found::NoUser
    }

    /// One go. `stopped`: a Stop marker came in since the last go.
    pub fn tick(&mut self, now_ms: i64, stopped: bool, pane: &mut dyn Pane) -> Verdict {
        if stopped && self.marker_at.is_none() {
            self.marker_at = Some(now_ms);
        }
        if let Some(at) = self.marker_at {
            let found = self.look();
            if let Found::Reply { text, at_ms } = found {
                return Verdict::Reply { text, at_ms };
            }
            if now_ms - at < ms(self.timing.settle) {
                return Verdict::Wait;
            }
            self.marker_at = None;
            if found == Found::NoReply
                && crate::transcript::turn_open(&self.transcript) == Some(true)
            {
                // A marker left from an earlier turn; this one goes on.
                return Verdict::Wait;
            }
            return Verdict::Received(match found {
                Found::NoUser => "the message was not found in Moss's transcript".into(),
                _ => "Moss's reply was not found in its transcript".into(),
            });
        }
        if now_ms < self.next_look {
            return Verdict::Wait;
        }
        self.next_look = now_ms + ms(self.timing.look_every);
        let elapsed = now_ms - self.sent_ms;
        let found = self.look();
        let cur_size = std::fs::metadata(&self.transcript).map_or(0, |m| m.len());
        let transcript_grew = cur_size > self.last_transcript_size;
        if transcript_grew {
            self.last_transcript_size = cur_size;
            self.last_progress_ms = now_ms;
            self.idle_error_strikes = 0;
            self.idle_closed_strikes = 0;
        }

        let open_state = crate::transcript::turn_open(&self.transcript);
        // A turn that ended without its hook.
        if let Found::Reply { text, at_ms } = &found {
            if open_state == Some(false) {
                return Verdict::Reply {
                    text: text.clone(),
                    at_ms: *at_ms,
                };
            }
        }
        if found == Found::NoUser && elapsed >= ms(self.timing.no_start) {
            return Verdict::Received("the message never showed up in Moss's transcript".into());
        }

        let screen = pane.screen().unwrap_or_default();
        let screen_hash = hash_plain_screen(&screen);
        let screen_changed = self
            .last_screen_hash
            .is_some_and(|prev| prev != screen_hash);
        self.last_screen_hash = Some(screen_hash);
        if screen_changed {
            self.last_progress_ms = now_ms;
        }

        let in_turn = open_state == Some(true);
        let is_working = working(&screen);
        let is_confirm = confirm_prompt(&screen);
        let late = elapsed >= ms(self.timing.late);

        if is_working {
            self.idle_error_strikes = 0;
            self.idle_closed_strikes = 0;
        }

        // Surface confirm prompts promptly so users/Slack get immediate notice
        // instead of waiting for `timing.turn` (5 minutes).
        self.waiting = in_turn && !late && is_confirm;
        if self.waiting {
            // Its choice to make, or yours in its terminal: no Esc.
            return Verdict::Wait;
        }

        // Fast-fail on confirmed terminal error banners (e.g. AGY `⚠ NOT_FOUND (code 404)`)
        // or a backend turn that already transitioned to closed/idle without emitting text.
        if found == Found::NoReply && !transcript_grew && !is_working && !is_confirm {
            let error_probe_after = ms(self.timing.look_every)
                .max(2_000)
                .min(ms(self.timing.turn));
            if elapsed >= error_probe_after {
                if let Some(err) = extract_terminal_error(&screen) {
                    self.last_error_hint = Some(err.clone());
                    self.idle_error_strikes = self.idle_error_strikes.saturating_add(1);
                    if self.idle_error_strikes >= 2 {
                        return Verdict::Received(format!("{BACKEND_ERROR_PREFIX}{err}"));
                    }
                    return Verdict::Wait;
                }
                self.idle_error_strikes = 0;
                if open_state == Some(false) && inbox::input_empty(&screen) {
                    self.idle_closed_strikes = self.idle_closed_strikes.saturating_add(1);
                    if self.idle_closed_strikes >= 3 {
                        return Verdict::Received(
                            "Moss finished the turn without a text reply".into(),
                        );
                    }
                    return Verdict::Wait;
                }
                self.idle_closed_strikes = 0;
            }
        } else {
            self.idle_error_strikes = 0;
            self.idle_closed_strikes = 0;
        }

        if elapsed < ms(self.timing.turn) {
            return Verdict::Wait;
        }
        if is_working && !late {
            return Verdict::Wait;
        }
        match found {
            Found::Reply { text, at_ms } => Verdict::Reply { text, at_ms },
            _ => Verdict::Received("no reply from Moss in time".into()),
        }
    }
}

fn ms(d: Duration) -> i64 {
    i64::try_from(d.as_millis()).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::moss::inbox::fake::FakePane;

    /// 2026-10-19T08:00:00Z: the fixtures' messages go in at this moment.
    const SENT: i64 = 1_792_396_800_000;

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/moss")
            .join(name)
    }

    fn tail() -> String {
        inbox::tail("which sessions need me right now?")
    }

    fn reply(text: &str, at: &str) -> Found {
        Found::Reply {
            text: text.into(),
            at_ms: parse_ms(at).unwrap(),
        }
    }

    #[test]
    fn claim_picks_latest_by_timestamp() {
        // The final answer is written before an earlier partial one.
        assert_eq!(
            find(&fixture("out-of-order.jsonl"), 0, &tail(), SENT),
            reply("Two need you: api and docs.", "2026-10-19T08:00:09.500Z")
        );
    }

    #[test]
    fn claim_skips_sidechain() {
        assert_eq!(
            find(&fixture("sidechain.jsonl"), 0, &tail(), SENT),
            reply("None right now.", "2026-10-19T08:00:05.000Z")
        );
    }

    #[test]
    fn claim_ignores_what_came_before_the_message() {
        // The same question asked an hour earlier, and its answer.
        assert_eq!(
            find(&fixture("asked-before.jsonl"), 0, &tail(), SENT),
            Found::NoUser
        );
        assert_eq!(
            find(&fixture("asked-before.jsonl"), 0, &tail(), SENT - 3_600_000),
            reply("Earlier answer.", "2026-10-19T07:00:05.000Z")
        );
    }

    #[test]
    fn claim_falls_back_to_received() {
        let dir = tempfile::tempdir().unwrap();
        // A transcript in a format cc-moss does not know.
        let path = dir.path().join("t.jsonl");
        std::fs::write(
            &path,
            "{\"kind\":\"turn\",\"said\":\"which sessions need me right now?\"}\n",
        )
        .unwrap();
        let timing = Timing::default();
        let mut c = Claim::new(path, 0, &tail(), SENT, timing);
        let mut pane = FakePane::default();
        assert_eq!(c.tick(SENT + 5_000, true, &mut pane), Verdict::Wait);
        assert_eq!(c.tick(SENT + 6_000, false, &mut pane), Verdict::Wait);
        assert!(matches!(
            c.tick(SENT + 8_000, false, &mut pane),
            Verdict::Received(_)
        ));
        // No marker at all (the hook never ran): given up in time, too.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.jsonl");
        std::fs::write(&path, "").unwrap();
        let mut c = Claim::new(path, 0, &tail(), SENT, timing);
        let mut verdict = Verdict::Wait;
        let mut now = SENT;
        while verdict == Verdict::Wait && now < SENT + 3_600_000 {
            now += 1_000;
            verdict = c.tick(now, false, &mut pane);
        }
        assert!(matches!(verdict, Verdict::Received(_)), "{verdict:?}");
        assert!(now <= SENT + ms(timing.no_start) + 2_000, "{now}");
    }

    #[test]
    fn claim_waits_for_a_transcript_behind_its_marker() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.jsonl");
        let text = std::fs::read_to_string(fixture("sidechain.jsonl")).unwrap();
        let (first, rest) = text.split_at(text.find('\n').unwrap() + 1);
        std::fs::write(&path, first).unwrap();
        let mut c = Claim::new(path.clone(), 0, &tail(), SENT, Timing::default());
        let mut pane = FakePane::default();
        assert_eq!(c.tick(SENT + 5_000, true, &mut pane), Verdict::Wait);
        assert_eq!(c.tick(SENT + 7_000, false, &mut pane), Verdict::Wait);
        std::fs::write(&path, format!("{first}{rest}")).unwrap();
        assert_eq!(
            c.tick(SENT + 7_500, false, &mut pane),
            Verdict::Reply {
                text: "None right now.".into(),
                at_ms: parse_ms("2026-10-19T08:00:05.000Z").unwrap()
            }
        );
    }

    #[test]
    fn claim_follows_clear() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("old.jsonl");
        let new = dir.path().join("new.jsonl");
        std::fs::copy(fixture("asked-before.jsonl"), &old).unwrap();
        std::fs::copy(fixture("sidechain.jsonl"), &new).unwrap();
        // Written after the message went in: /clear started a new transcript.
        let at = |ms: i64| UNIX_EPOCH + Duration::from_millis(ms as u64);
        for (p, t) in [(&old, SENT - 3_600_000), (&new, SENT + 4_000)] {
            File::options()
                .write(true)
                .open(p)
                .unwrap()
                .set_modified(at(t))
                .unwrap();
        }
        let size = std::fs::metadata(&old).unwrap().len();
        let mut c = Claim::new(old, size, &tail(), SENT, Timing::default());
        let verdict = c.tick(SENT + 5_000, true, &mut FakePane::default());
        assert_eq!(
            verdict,
            Verdict::Reply {
                text: "None right now.".into(),
                at_ms: parse_ms("2026-10-19T08:00:05.000Z").unwrap()
            }
        );
        assert_eq!(c.transcript(), new);
        // An older file in the folder is not followed.
        assert_eq!(newer_transcript(&new, SENT), None);
    }

    #[test]
    fn claim_late_and_confirm_prompt() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.jsonl");
        // Only the user entry: Moss is still on it.
        let text = std::fs::read_to_string(fixture("sidechain.jsonl")).unwrap();
        std::fs::write(&path, text.lines().next().unwrap()).unwrap();
        let t = Timing::default();
        let mut c = Claim::new(path, 0, &tail(), SENT, t);
        let mut pane = FakePane {
            screen_override: Some("✻ Thinking… (esc to interrupt)\n❯ \n".into()),
            ..FakePane::default()
        };
        let past_turn = SENT + ms(t.turn) + 1_000;
        assert_eq!(c.tick(past_turn, false, &mut pane), Verdict::Wait);
        assert!(!c.waiting());
        // A confirm prompt: waiting, and never an Esc.
        pane.screen_override = Some("Do you want to proceed?\n❯ 1. Yes\n  2. No\n".into());
        assert_eq!(c.tick(past_turn + 3_000, false, &mut pane), Verdict::Wait);
        assert!(c.waiting());
        assert_eq!(
            c.tick(SENT + ms(t.late) - 1_000, false, &mut pane),
            Verdict::Wait
        );
        assert!(pane.calls.is_empty(), "never an Esc: {:?}", pane.calls);
        // Waiting has the same limit as a late reply.
        assert!(matches!(
            c.tick(SENT + ms(t.late) + 60_000, false, &mut pane),
            Verdict::Received(_)
        ));
        assert!(!c.waiting());
        // Working on past the late limit: received too.
        let mut c = Claim::new(c.transcript().to_path_buf(), 0, &tail(), SENT, t);
        pane.screen_override = Some("(esc to interrupt)\n".into());
        assert_eq!(c.tick(past_turn, false, &mut pane), Verdict::Wait);
        assert!(matches!(
            c.tick(SENT + ms(t.late) + 70_000, false, &mut pane),
            Verdict::Received(_)
        ));
    }

    /// Claude Code 2.1.319's bypass warning as `capture-pane -p` shows it
    /// (`reports/moss-bypass-probe.md`, `notes/round-0310-drivers.md`).
    const BYPASS_SCREEN: &str = "\
────────────────────────────────────────────────────────────────────────────────
  WARNING: Claude Code running in Bypass Permissions mode

  In Bypass Permissions mode, Claude Code will not ask for your approval before running potentially dangerous commands.

  This mode should only be used in a sandboxed container/VM that has restricted internet access and can easily be restored if damaged.

  By proceeding, you accept all responsibility for actions taken while running in Bypass Permissions mode.

  https://code.claude.com/docs/en/security

  ❯ No, exit
    Yes, I accept

  Enter to confirm · Esc to cancel
";

    /// Claude Code asking how to sign in (a Mac with no account yet).
    const LOGIN_SCREEN: &str = "\
 Claude Code can be used with your Claude subscription or billed based on API usage through your Console account.

 Select login method:

 ❯ 1. Claude account with subscription · Pro, Max, Team, or Enterprise

   2. Anthropic Console account · API usage billing

   3. 3rd-party platform · Amazon Bedrock, Microsoft Foundry, or Vertex AI
";

    #[test]
    fn blocked_dialog_detection() {
        assert_eq!(blocking_dialog(BYPASS_SCREEN), Some(Dialog::BypassWarning));
        // Coloured, as tmux may hand it over.
        let styled = BYPASS_SCREEN.replace("WARNING", "\u{1b}[1;31mWARNING\u{1b}[0m");
        assert_eq!(blocking_dialog(&styled), Some(Dialog::BypassWarning));
        assert_eq!(blocking_dialog(LOGIN_SCREEN), Some(Dialog::Login));
        // Another choice Claude Code waits on before it starts.
        assert_eq!(
            blocking_dialog(
                " Something new to agree to\n\n ❯ 1. Yes\n   2. No\n\n Enter to confirm · Esc to cancel\n"
            ),
            Some(Dialog::Unknown)
        );
        assert_eq!(Dialog::BypassWarning.as_str(), "bypass_warning");
        assert_eq!(Dialog::Login.as_str(), "login");
        assert_eq!(Dialog::Unknown.as_str(), "unknown_dialog");
        // The input box: ready, not stuck (with the bar under it saying
        // bypass is on, and text typed in).
        let ready = " ▐▛███▜▌   Claude Code v2.1.319\n\n────────\n❯ \n────────\n  ⏵⏵ bypass permissions on (shift+tab to cycle)\n";
        assert_eq!(blocking_dialog(ready), None);
        assert_eq!(blocking_dialog("────────\n❯ hello there\n────────\n"), None);
        // The warning's words in the conversation, the input box below.
        let mut talked = String::from(BYPASS_SCREEN);
        talked.push_str(
            "⏺ It said Bypass Permissions mode and Yes, I accept.\n────────\n❯ \n────────\n",
        );
        assert_eq!(blocking_dialog(&talked), None);
        // Replying.
        assert_eq!(
            blocking_dialog("⏺ Looking\n✻ Thinking… (esc to interrupt)\n"),
            None
        );
        // A confirm prompt in a turn is `waiting`, not this.
        assert_eq!(
            blocking_dialog("Do you want to proceed?\n❯ 1. Yes\n  2. No\n\n Esc to cancel\n"),
            None
        );
        // The folder-trust question is answered by the daemon.
        assert_eq!(
            blocking_dialog(
                "Do you trust the files in this folder?\n\n/p/x\n\n❯ 1. Yes, proceed\n  2. No, exit\n\n Enter to confirm · Esc to exit\n"
            ),
            None
        );
        assert_eq!(blocking_dialog(""), None);
    }

    /// Claude Code 2.1.319's folder-trust question, as `capture-pane -p`
    /// shows it in a folder never trusted (`reports/moss-bypass-probe.md`).
    const TRUST_NO_SCREEN: &str = "\
────────────────────────────────────────────────────────────────────────────────
 Accessing workspace:

 /private/var/folders/xx/T/.tmpAbC/work

 Quick safety check: Is this a project you created or one you trust? (Like your own code, a well-known open source project, or work from your team). If not,
 take a moment to review what's in this folder first.

 Claude Code'll be able to read, edit, and execute files here.

 Security guide

 ❯ No, exit
   Yes, I trust this folder

 Enter to confirm · Esc to cancel
";

    #[test]
    fn trust_question_without_a_known_choice() {
        // New wording: still the trust question, no answer read from it.
        let odd = "Is this a project you created or one you trust?\n❯ Maybe later\n  Trust it\n";
        assert_eq!(trust_dialog(odd), None);
        assert!(trust_question(odd));
        assert!(trust_question(TRUST_NO_SCREEN));
        assert!(!trust_question(BYPASS_SCREEN));
        assert!(
            !trust_question("────────\n❯ one you trust\n────────\n"),
            "the input box"
        );
    }

    #[test]
    fn trust_prompt_selection() {
        assert_eq!(trust_dialog(TRUST_NO_SCREEN), Some(Choice::No));
        let yes = TRUST_NO_SCREEN
            .replace(" ❯ No, exit", "   No, exit")
            .replace("   Yes, I trust this folder", " ❯ Yes, I trust this folder");
        assert_eq!(trust_dialog(&yes), Some(Choice::Yes));
        // The older, numbered one.
        assert_eq!(
            trust_dialog("Do you trust the files in this folder?\n\n/p/x\n\n❯ 1. Yes, proceed\n  2. No, exit\n"),
            Some(Choice::Yes)
        );
        assert_eq!(
            trust_dialog(
                "Do you trust the files in this folder?\n  1. Yes, proceed\n❯ 2. No, exit\n"
            ),
            Some(Choice::No)
        );
        // Coloured, as tmux may hand it over.
        let styled = TRUST_NO_SCREEN.replace("❯ No, exit", "\u{1b}[36m❯ No, exit\u{1b}[0m");
        assert_eq!(trust_dialog(&styled), Some(Choice::No));
        // Answered by the daemon only with Yes selected.
        assert!(!trust_prompt(TRUST_NO_SCREEN));
        assert!(trust_prompt(&yes));
        // Not the trust question: the bypass warning, the input box, the
        // words higher up in the conversation.
        assert_eq!(trust_dialog(BYPASS_SCREEN), None);
        assert_eq!(trust_dialog("────────\n❯ \n────────\n"), None);
        assert_eq!(
            trust_dialog("────────\n❯ do you trust me?\n────────\n"),
            None
        );
        let mut talked = String::from(TRUST_NO_SCREEN);
        for i in 0..20 {
            talked.push_str(&format!("⏺ line {i}\n"));
        }
        talked.push_str("────────\n❯ \n────────\n");
        assert_eq!(trust_dialog(&talked), None);
        // An option that is neither: not ours to judge.
        assert_eq!(
            trust_dialog("Is this a project you created or one you trust?\n❯ Maybe later\n  Yes, I trust this folder\n"),
            None
        );
    }

    #[test]
    fn trust_prompt_is_the_folder_question_with_yes_selected() {
        assert!(trust_prompt(
            "Do you trust the files in this folder?\n\n/Users/me/x\n\n❯ 1. Yes, proceed\n  2. No, exit\n"
        ));
        assert!(trust_prompt(
            "Is this a project you created or one you trust?\n❯ 1. Yes, I trust this folder\n  2. No, exit\n"
        ));
        assert!(!trust_prompt(
            "Do you trust the files in this folder?\n  1. Yes, proceed\n❯ 2. No, exit\n"
        ));
        assert!(!trust_prompt("────\n❯ do you trust me?\n────\n"));
        assert!(!trust_prompt(
            "Do you want to proceed?\n❯ 1. Yes\n  2. No\n"
        ));
        // Higher up in the conversation, with more on screen below: no.
        let mut screen =
            String::from("Do you trust the files in this folder?\n❯ 1. Yes, proceed\n");
        for i in 0..20 {
            screen.push_str(&format!("⏺ line {i}\n"));
        }
        screen.push_str("────\n❯ \n────\n");
        assert!(!trust_prompt(&screen));
    }

    #[test]
    fn confirm_prompt_counts_only_at_the_bottom_while_in_a_turn() {
        assert!(confirm_prompt(
            "Do you want to proceed?\n❯ 1. Yes\n  2. No\n"
        ));
        assert!(confirm_prompt(
            "│ Do you want to make this edit?        │\n│ ❯ 1. Yes                │\n"
        ));
        // The same words earlier in the conversation, the input box below.
        assert!(!confirm_prompt(
            "Do you want to proceed?\n❯ 1. Yes\n  2. No\n────\n❯ \n────\n"
        ));
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.jsonl");
        // The turn is over (and left no text): a dialog on screen is not Moss's.
        let user = std::fs::read_to_string(fixture("sidechain.jsonl")).unwrap();
        std::fs::write(
            &path,
            format!(
                "{}\n{}\n",
                user.lines().next().unwrap(),
                r#"{"type":"system","subtype":"turn_duration","timestamp":"2026-10-19T08:00:09.000Z"}"#
            ),
        )
        .unwrap();
        let t = Timing::default();
        let mut c = Claim::new(path, 0, &tail(), SENT, t);
        let mut pane = FakePane {
            screen_override: Some("Do you want to proceed?\n❯ 1. Yes\n".into()),
            ..FakePane::default()
        };
        assert!(matches!(
            c.tick(SENT + ms(t.turn) + 1_000, false, &mut pane),
            Verdict::Received(_)
        ));
        assert!(!c.waiting());
    }

    #[test]
    fn claim_takes_text_never_thinking() {
        assert_eq!(
            find(&fixture("thinking-last.jsonl"), 0, &tail(), SENT),
            reply("Only api needs you.", "2026-10-19T08:00:05.000Z")
        );
    }

    #[test]
    fn claim_after_a_turn_end_without_stop_reason() {
        assert_eq!(
            find(&fixture("no-stop-reason.jsonl"), 0, &tail(), SENT),
            reply(
                "api is waiting on a permission.",
                "2026-10-19T08:00:06.000Z"
            )
        );
        // Without the turn's end the reply is not taken yet.
        let text = std::fs::read_to_string(fixture("no-stop-reason.jsonl")).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.jsonl");
        let open: Vec<&str> = text
            .lines()
            .filter(|l| !l.contains("turn_duration"))
            .collect();
        std::fs::write(&path, open.join("\n")).unwrap();
        assert_eq!(find(&path, 0, &tail(), SENT), Found::NoReply);
    }

    #[test]
    fn claim_stops_at_the_next_question() {
        assert_eq!(
            find(&fixture("next-question.jsonl"), 0, &tail(), SENT),
            reply("None right now.", "2026-10-19T08:00:05.000Z")
        );
    }

    #[test]
    fn stop_markers_are_taken_once() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!take_stops(dir.path()));
        mark_stop(dir.path(), 1).unwrap();
        mark_stop(dir.path(), 2).unwrap();
        assert!(take_stops(dir.path()));
        assert!(!take_stops(dir.path()));
    }

    #[test]
    fn stop_markers_preserve_agy_transcript_path_and_find_parses_agy_jsonl() {
        let dir = tempfile::tempdir().unwrap();
        let tp = dir.path().join("transcript_full.jsonl");
        let agy_lines = [
            r#"{"step_index":0,"source":"USER_EXPLICIT","type":"USER_INPUT","status":"DONE","created_at":"2026-10-19T08:00:00Z","content":"<USER_REQUEST>\nwhich sessions need me right now?\n</USER_REQUEST>"}"#,
            r#"{"step_index":1,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","created_at":"2026-10-19T08:00:01Z","thinking":"checking","tool_calls":[{"name":"run_command"}]}"#,
            r#"{"step_index":2,"source":"MODEL","type":"GENERIC","status":"DONE","created_at":"2026-10-19T08:00:02Z","content":"tool output"}"#,
            r#"{"step_index":3,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","created_at":"2026-10-19T08:00:04Z","content":"All clear — 2 sessions running."}"#,
        ]
        .join("\n");
        std::fs::write(&tp, agy_lines).unwrap();
        let canon_tp = std::fs::canonicalize(&tp).unwrap();
        let t_str = tp.to_string_lossy().to_string();
        mark_stop_with_transcript(dir.path(), 10, Some(&t_str)).unwrap();
        let (stopped, got) = take_stops_with_transcript_in(dir.path(), &[dir.path().to_path_buf()]);
        assert!(stopped);
        assert_eq!(got.as_deref(), Some(canon_tp.as_path()));

        // Untrusted paths (/dev/zero, outside root, symlink, non-jsonl) are rejected.
        let outside = tempfile::tempdir().unwrap();
        let evil = outside.path().join("other.jsonl");
        std::fs::write(&evil, "{}\n").unwrap();
        let link = dir.path().join("link.jsonl");
        std::os::unix::fs::symlink(&tp, &link).unwrap();
        for bad in [
            "/dev/zero",
            evil.to_str().unwrap(),
            link.to_str().unwrap(),
            "relative/path.jsonl",
        ] {
            assert!(
                validate_transcript_path(bad, &[dir.path().to_path_buf()]).is_none(),
                "must reject {bad}"
            );
        }

        // `newer_transcript` never downgrades `transcript_full.jsonl` to `transcript.jsonl`.
        let compact = dir.path().join("transcript.jsonl");
        std::fs::write(&compact, "{}\n").unwrap();
        assert_eq!(newer_transcript(&tp, 0), None);

        // AGY ERROR_MESSAGE with `error` field and PLANNER_RESPONSE status=ERROR both resolve.
        let err_tp = dir.path().join("err.jsonl");
        let err_lines = [
            r#"{"type":"USER_INPUT","created_at":"2026-10-19T08:00:00Z","content":[{"text":"which sessions need me right now?"}]}"#,
            r#"{"type":"ERROR_MESSAGE","timestamp":"2026-10-19T08:00:02Z","error":"quota exceeded"}"#,
        ]
        .join("\n");
        std::fs::write(&err_tp, err_lines).unwrap();
        assert_eq!(
            find(&err_tp, 0, &tail(), SENT),
            reply("quota exceeded", "2026-10-19T08:00:02.000Z")
        );

        // AGY `> 1. Allow` confirm prompt is recognized.
        assert!(confirm_prompt(
            "Do you want to proceed?\n> 1. Allow once\n  2. Deny"
        ));

        assert_eq!(
            find(&tp, 0, &tail(), SENT),
            reply(
                "All clear — 2 sessions running.",
                "2026-10-19T08:00:04.000Z"
            )
        );

        let mut claim = Claim::new(PathBuf::new(), 0, &tail(), SENT, Timing::default());
        claim.set_transcript(tp.clone());
        let mut pane = FakePane::default();
        assert_eq!(
            claim.tick(SENT + 5_000, true, &mut pane),
            Verdict::Reply {
                text: "All clear — 2 sessions running.".into(),
                at_ms: parse_ms("2026-10-19T08:00:04.000Z").unwrap(),
            }
        );
    }

    #[test]
    fn extract_terminal_error_catches_agy_404_above_idle_prompt_and_ignores_scrollback() {
        let rule = "─".repeat(60);
        let agy_404_screen = format!(
            "{rule}\n> [Update] app finished\n\n⚠ NOT_FOUND (code 404): Requested entity was not found.\nError ID: 00000000-0000-0000-0000-000000000001-76\n\n{rule}\n>\n{rule}\n"
        );
        assert_eq!(
            extract_terminal_error(&agy_404_screen).as_deref(),
            Some("⚠ NOT_FOUND (code 404): Requested entity was not found.")
        );

        // Historical error separated by a later turn prompt MUST NOT false-trigger.
        let historical_error = format!(
            "⚠ NOT_FOUND (code 404): old error\n{rule}\n> new prompt\nAll good!\n{rule}\n>\n{rule}\n"
        );
        assert_eq!(extract_terminal_error(&historical_error), None);

        // Active working screen MUST NOT trigger terminal error extraction.
        let busy_screen = format!(
            "⚠ NOT_FOUND (code 404): retrying\n✻ Thinking… (esc to interrupt)\n{rule}\n>\n{rule}\n"
        );
        assert_eq!(extract_terminal_error(&busy_screen), None);
    }

    #[test]
    fn claim_fast_fails_on_confirmed_backend_error_instead_of_waiting_five_minutes() {
        let dir = tempfile::tempdir().unwrap();
        let tp = dir.path().join("t.jsonl");
        std::fs::write(
            &tp,
            "{\"step_index\":0,\"source\":\"USER_EXPLICIT\",\"type\":\"USER_INPUT\",\"status\":\"DONE\",\"created_at\":\"2026-10-19T08:00:00Z\",\"content\":\"which sessions need me right now?\"}\n",
        )
        .unwrap();
        let rule = "─".repeat(60);
        let mut pane = FakePane {
            screen_override: Some(format!(
                "{rule}\n> which sessions need me right now?\n\n⚠ NOT_FOUND (code 404): Requested entity was not found.\n{rule}\n>\n{rule}\n"
            )),
            ..FakePane::default()
        };
        let mut claim = Claim::new(tp, 0, &tail(), SENT, Timing::default());
        // First tick observes transcript growth (from 0 -> len), resets strikes.
        assert_eq!(claim.tick(SENT + 2_000, false, &mut pane), Verdict::Wait);
        // Second tick (4s): first terminal-error strike.
        assert_eq!(claim.tick(SENT + 4_000, false, &mut pane), Verdict::Wait);
        // Third tick (6s): second consecutive terminal-error strike -> fast-fails in 6s (not 300s!).
        let verdict = claim.tick(SENT + 6_000, false, &mut pane);
        assert!(
            matches!(verdict, Verdict::Received(ref why) if why.starts_with(BACKEND_ERROR_PREFIX) && why.contains("NOT_FOUND")),
            "expected fast backend error verdict within 6s, got: {verdict:?}"
        );
    }

    #[test]
    fn blocking_dialog_detects_agy_first_run_onboarding_and_google_login() {
        let agy_welcome = "Welcome to Antigravity CLI\nLet's get you set up.\nChoose your theme:\n❯ Dark\n  Light\nPress Enter to continue\n";
        assert_eq!(blocking_dialog(agy_welcome), Some(Dialog::Onboarding));
        assert_eq!(Dialog::Onboarding.as_str(), "onboarding");

        let agy_login = "Antigravity\nSign in with Google to continue\nOpening browser...\n";
        assert_eq!(blocking_dialog(agy_login), Some(Dialog::Login));

        let ready = "──────────────────────────────\n> \n──────────────────────────────\n";
        assert_eq!(blocking_dialog(ready), None);
    }

    #[test]
    fn blocking_dialog_detects_agy_oauth_authorization_code_screen() {
        let oauth_box = "\
Antigravity CLI

Your browser should open automatically. If it doesn't, open this URL:
https://accounts.google.com/o/oauth2/auth?client_id=example-client&redirect_uri=http%3A%2F%2Flocalhost%3A8080&response_type=code&scope=openid+email

Then paste the authorization code below:
┌──────────────────────────────────────────┐
│ Paste authorization code...              │
└──────────────────────────────────────────┘
Press Enter to submit · Esc to cancel
";
        assert_eq!(blocking_dialog(oauth_box), Some(Dialog::Login));

        let oauth_url_and_prompt = "\
Your browser should open automatically.
https://accounts.google.com/o/oauth2/auth?client_id=example-client&response_type=code
──────────────────────────────
> Paste authorization code...
──────────────────────────────
";
        assert_eq!(blocking_dialog(oauth_url_and_prompt), Some(Dialog::Login));

        // OAuth instructions scrolled above a normal ready input box must NOT trigger.
        let mut talked = String::from(oauth_box);
        talked.push_str("──────────────────────────────\n> \n──────────────────────────────\n");
        assert_eq!(blocking_dialog(&talked), None);
    }
}
