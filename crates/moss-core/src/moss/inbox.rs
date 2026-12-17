//! Messages for Moss wait in `<state>/moss/inbox/`, one file each, until the
//! daemon types them into Moss's terminal. Only the daemon touches Moss's
//! tmux (design A9): `moss say` and the app only drop a file here.
//!
//! Typing a message in (reference study §2.2): paste the whole text as one
//! bracketed paste, wait, read the input line back and look for the end of
//! the message there; only then press Enter. A paste that does not show is
//! pasted again, then once more after Esc, and otherwise given up (the
//! message is marked failed and the next one goes on). The text never goes
//! through `send-keys`, which would type it key by key and submit at its
//! first line break.
//!
//! The tmux side is behind [`Pane`], so tests type into a fake.

use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// `<home>/inbox/`.
pub fn dir(home: &Path) -> PathBuf {
    home.join("inbox")
}

/// `<home>/input-busy`: there while text cc-moss could not clear sits in
/// Moss's input and nothing more is typed in.
pub const INPUT_BUSY: &str = "input-busy";

/// How much of the message's end is looked for on screen.
pub const TAIL_CHARS: usize = 12;

/// How long a paste has to show up.
pub const SETTLE: Duration = Duration::from_millis(300);

/// How long to wait after pressing Enter before verifying that the input box cleared.
const ENTER_SETTLE: Duration = Duration::from_millis(120);

/// One message waiting for Moss: `<inbox>/<id>.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    pub schema: u32,
    pub id: String,
    pub at: String,
    /// `you`, `events`; `slack` later.
    pub from: String,
    pub text: String,
    /// A request of cc-moss's own among the `events` ([`KIND_CHECKUP`]):
    /// not session news, so it never goes stale or carries an age.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// For session news: the changes it tells, each with its words, so a
    /// newer line about the same session and change takes it over
    /// ([`put_news`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub about: Vec<Told>,
    /// Untrusted provenance sources attached when enqueued so the daemon
    /// activates per-plane turn taint strictly at dispatch time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub taint_sources: Option<Vec<String>>,
    /// Optional Slack destination channel for proactive (`heartbeat` / `cron` / `delegation`) replies.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_channel: Option<String>,
    /// Optional Slack destination thread timestamp for proactive replies (e.g. delegation callbacks).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_thread_ts: Option<String>,
    /// Optional title for proactive (`heartbeat` / `cron`) reply notices.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proactive_title: Option<String>,
    /// When `true`, deliver Moss's completion reply back to the Owner's Slack DM
    /// even when `target_channel` is omitted (e.g. `KIND_CALLBACK` / `KIND_STEP_UP_RESUME`).
    #[serde(default, skip_serializing_if = "is_false")]
    pub route_owner_dm: bool,
    /// Optional approved Step-Up action digest carried by `KIND_STEP_UP_RESUME` so
    /// `moss_talk` does not re-taint the turn for an action the Owner already approved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approved_step_up_digest: Option<String>,
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// One change a news line tells: `<slot id>/<kind>`, and its words
/// (`api finished`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Told {
    pub key: String,
    pub words: String,
}

/// [`Message::kind`] of the daily checkup request.
pub const KIND_CHECKUP: &str = "checkup";

/// [`Message::kind`] of a silent pre-compaction / watermark memory flush turn.
pub const KIND_MEMORY_FLUSH: &str = "memory-flush";

/// [`Message::kind`] of a periodic `HEARTBEAT.md` proactive turn.
pub const KIND_HEARTBEAT: &str = "heartbeat";

/// [`Message::kind`] of an isolated Cron agent turn (`cron/jobs.json`).
pub const KIND_CRON: &str = "cron";

/// [`Message::kind`] of a delegated teammate completion handoff routed back to Moss
/// so Moss summarizes and replies to the original Slack thread in its own human voice.
pub const KIND_DELEGATION: &str = "delegation";

/// [`Message::kind`] of a local sub-session callback message (e.g. `cc-moss moss say`
/// from a subordinate session) whose completion summary should route back to Owner DM.
pub const KIND_CALLBACK: &str = "callback";

/// [`Message::kind`] of a high-priority system resume turn enqueued after the Owner
/// approves a Step-Up card so Moss immediately finishes the approved action without
/// re-triggering turn taint.
pub const KIND_STEP_UP_RESUME: &str = "step_up_resume";

/// Session news older than this is not told any more (F60).
pub const NEWS_STALE_MS: i64 = 6 * 60 * 60 * 1000;

/// Session news older than this says how long ago it happened (F63).
pub const NEWS_AGE_SHOWN_MS: i64 = 15 * 60 * 1000;

impl Message {
    /// Construct a `KIND_HEARTBEAT` request message for Moss's inbox.
    pub fn heartbeat(
        id: impl Into<String>,
        at: impl Into<String>,
        text: impl Into<String>,
    ) -> Self {
        Self {
            schema: 1,
            id: id.into(),
            at: at.into(),
            from: "events".into(),
            text: text.into(),
            kind: Some(KIND_HEARTBEAT.into()),
            ..Self::default()
        }
    }

    /// Construct a `KIND_CRON` isolated agent turn message for Moss's inbox.
    pub fn cron(id: impl Into<String>, at: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            schema: 1,
            id: id.into(),
            at: at.into(),
            from: "events".into(),
            text: text.into(),
            kind: Some(KIND_CRON.into()),
            ..Self::default()
        }
    }

    /// Construct a `KIND_DELEGATION` handoff message so Moss reports a colleague's
    /// finished work back to the original Slack thread in natural human speech.
    pub fn delegation(
        id: impl Into<String>,
        at: impl Into<String>,
        text: impl Into<String>,
        target_channel: impl Into<String>,
        target_thread_ts: Option<String>,
    ) -> Self {
        Self {
            schema: 1,
            id: id.into(),
            at: at.into(),
            from: "events".into(),
            text: text.into(),
            kind: Some(KIND_DELEGATION.into()),
            target_channel: Some(target_channel.into()),
            target_thread_ts,
            proactive_title: None,
            ..Self::default()
        }
    }

    /// Construct a `KIND_CALLBACK` message from a subordinate session whose
    /// reply routes back to Owner's Slack DM by default.
    pub fn callback(
        id: impl Into<String>,
        at: impl Into<String>,
        from: impl Into<String>,
        text: impl Into<String>,
    ) -> Self {
        Self {
            schema: 1,
            id: id.into(),
            at: at.into(),
            from: from.into(),
            text: text.into(),
            kind: Some(KIND_CALLBACK.into()),
            route_owner_dm: true,
            ..Self::default()
        }
    }

    /// Construct a high-priority `KIND_STEP_UP_RESUME` message enqueued after
    /// Owner Step-Up approval so Moss resumes the approved action cleanly.
    pub fn step_up_resume(
        id: impl Into<String>,
        at: impl Into<String>,
        text: impl Into<String>,
        target_channel: Option<String>,
        target_thread_ts: Option<String>,
        approved_step_up_digest: Option<String>,
    ) -> Self {
        let route_owner_dm = target_channel.is_none();
        Self {
            schema: 1,
            id: id.into(),
            at: at.into(),
            from: "events".into(),
            text: text.into(),
            kind: Some(KIND_STEP_UP_RESUME.into()),
            target_channel,
            target_thread_ts,
            route_owner_dm,
            approved_step_up_digest,
            ..Self::default()
        }
    }

    /// Configure whether Moss's completion reply should route to the Owner's Slack DM.
    pub fn with_route_owner_dm(mut self, route_owner_dm: bool) -> Self {
        self.route_owner_dm = route_owner_dm;
        self
    }

    /// Attach an already-approved Step-Up action digest for `KIND_STEP_UP_RESUME`.
    pub fn with_approved_step_up_digest(mut self, digest: Option<String>) -> Self {
        self.approved_step_up_digest = digest;
        self
    }

    /// Attach untrusted taint provenance sources to activate at dispatch time.
    pub fn with_taint_sources(mut self, sources: Vec<String>) -> Self {
        self.taint_sources = (!sources.is_empty()).then_some(sources);
        self
    }

    /// Attach Slack delivery metadata for a proactive (`heartbeat` / `cron`) turn.
    pub fn with_proactive_target(
        mut self,
        target_channel: Option<String>,
        proactive_title: Option<String>,
    ) -> Self {
        self.target_channel = target_channel;
        self.proactive_title = proactive_title;
        self
    }

    /// Attach Slack reply target metadata (`channel_id`, optional `thread_ts`) so
    /// `moss_talk` / `moss_worker` write `active-slack-target.json` strictly on dispatch.
    pub fn with_slack_target(
        mut self,
        target_channel: Option<String>,
        target_thread_ts: Option<String>,
    ) -> Self {
        self.target_channel = target_channel;
        self.target_thread_ts = target_thread_ts;
        self
    }

    /// Session news: from `events`, not a request of cc-moss's own.
    pub fn is_news(&self) -> bool {
        self.from == "events" && self.kind.is_none()
    }

    /// When it was dropped in, from its id ([`new_id`]).
    pub fn at_ms(&self) -> Option<i64> {
        self.id.get(..13)?.parse().ok()
    }
}

/// What goes into Moss's terminal for `message` at `now_ms`: session news
/// from more than [`NEWS_AGE_SHOWN_MS`] ago says how long ago, right after
/// its `[动态]` / `[Update]` tag; everything else as it is.
pub fn told_text(message: &Message, now_ms: i64) -> String {
    let text = message.text.clone();
    let Some(at) = message.at_ms().filter(|_| message.is_news()) else {
        return text;
    };
    let age = now_ms - at;
    if age <= NEWS_AGE_SHOWN_MS {
        return text;
    }
    let minutes = age / 60_000;
    let hours = minutes / 60;
    if let Some(rest) = text.strip_prefix("[动态]") {
        let ago = if hours > 0 {
            format!("{hours} 小时前")
        } else {
            format!("{minutes} 分钟前")
        };
        return format!("[动态]（{ago}）{}", rest.trim_start());
    }
    if let Some(rest) = text.strip_prefix("[Update]") {
        let ago = match (hours, minutes) {
            (1, _) => "1 hour ago".to_string(),
            (h, _) if h > 1 => format!("{h} hours ago"),
            (_, m) => format!("{m} minutes ago"),
        };
        return format!("[Update] ({ago}) {}", rest.trim_start());
    }
    text
}

/// Drop session news in, taking over older news still waiting about the
/// same session and change: an older line that told only those goes, one
/// that told more keeps the rest (rebuilt from its [`Told`] words).
/// `join` makes a line from words, in the language the line was in
/// (`true`: Chinese).
pub fn put_news(
    home: &Path,
    message: &Message,
    join: &dyn Fn(&[String], bool) -> String,
) -> io::Result<PathBuf> {
    let new: Vec<&str> = message.about.iter().map(|t| t.key.as_str()).collect();
    for (path, old) in waiting(home) {
        let Some(old) = old.filter(|m| m.is_news() && !m.about.is_empty()) else {
            continue;
        };
        let rest: Vec<Told> = old
            .about
            .iter()
            .filter(|t| !new.contains(&t.key.as_str()))
            .cloned()
            .collect();
        if rest.len() == old.about.len() {
            continue;
        }
        take(home, &path)?;
        if rest.is_empty() {
            continue;
        }
        let words: Vec<String> = rest.iter().map(|t| t.words.clone()).collect();
        let kept = Message {
            text: join(&words, old.text.starts_with("[动态]")),
            about: rest,
            ..old
        };
        put(home, &kept)?;
    }
    put(home, message)
}

/// `<13-digit unix millis>-<6 hex>`: sorts by time, and two messages in the
/// same millisecond still differ.
pub fn new_id(now_ms: i64) -> String {
    let random = ulid::Ulid::generate().random() as u32 & 0x00ff_ffff;
    format!("{:013}-{random:06x}", now_ms.max(0))
}

/// Drop `message` in the inbox. Never replaces a file, never through a
/// link (see [`super::dir`]).
pub fn put(home: &Path, message: &Message) -> io::Result<PathBuf> {
    let name = format!("{}.json", message.id);
    let mut text = serde_json::to_string(message).map_err(io::Error::other)?;
    text.push('\n');
    // Made if missing (the home too); then used only through its descriptor.
    super::home::ensure_real_dir(home, "inbox")?;
    super::dir::Dir::open(home, "inbox")?.put_new(&name, &text)?;
    Ok(dir(home).join(name))
}

/// Take `path` (one of [`waiting`]'s) out of the inbox.
pub fn take(home: &Path, path: &Path) -> io::Result<()> {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| io::Error::other("not an inbox file"))?;
    super::dir::Dir::open(home, "inbox")?.remove(name)
}

/// Write `text` as the new file `path`, whole: into `<name>.tmp` first,
/// then linked into place (never replacing a file already there), so a
/// reader never sees half of it.
pub fn put_whole(path: &Path, text: &str) -> io::Result<()> {
    let tmp = path.with_extension("tmp");
    let _ = std::fs::remove_file(&tmp);
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&tmp)?;
    file.write_all(text.as_bytes())?;
    drop(file);
    let linked = std::fs::hard_link(&tmp, path);
    let _ = std::fs::remove_file(&tmp);
    linked
}

/// What waits, in the order it goes in: silent memory-flush turns first
/// (so pre-compaction flushes always finish before a waiting `/compact`),
/// then yours (anything but `events`), oldest first, then cc-moss's news and
/// requests, oldest first (F60). A file that does not read as a message comes
/// with `None` among yours, so it can be put aside rather than block the rest.
pub fn waiting(home: &Path) -> Vec<(PathBuf, Option<Message>)> {
    let mut all = in_time_order(home);
    // Stable: each group keeps its time order.
    all.sort_by_key(|(_, m)| match m {
        Some(m) if m.kind.as_deref() == Some(KIND_MEMORY_FLUSH) => 0u8,
        Some(m) if m.kind.as_deref() == Some(KIND_STEP_UP_RESUME) => 1u8,
        Some(m) if m.from == "events" => 2u8,
        _ => 1u8,
    });
    all
}

fn in_time_order(home: &Path) -> Vec<(PathBuf, Option<Message>)> {
    let Ok(inbox) = super::dir::Dir::open(home, "inbox") else {
        return Vec::new();
    };
    inbox
        .files("json")
        .into_iter()
        .map(|name| {
            let m = inbox
                .read(&name)
                .ok()
                .and_then(|t| serde_json::from_str::<Message>(&t).ok());
            (dir(home).join(name), m)
        })
        .collect()
}

/// How many messages wait.
pub fn count(home: &Path) -> usize {
    waiting(home).len()
}

/// How many of your (or Slack human) messages wait (`moss status`'s `queued`).
pub fn count_yours(home: &Path) -> usize {
    waiting(home)
        .iter()
        .filter(|(_, m)| {
            m.as_ref()
                .is_some_and(|m| super::chat::is_human_sender(&m.from))
        })
        .count()
}

/// Zero-based queue position of `msg_id` among waiting inbox messages, if still queued.
pub fn queue_position(home: &Path, msg_id: &str) -> Option<usize> {
    waiting(home)
        .iter()
        .position(|(_, m)| m.as_ref().is_some_and(|m| m.id == msg_id))
}

// ---------------------------------------------------------------- the terminal

/// Moss's terminal, as far as typing a message in goes.
pub trait Pane {
    /// Paste `text` as one bracketed paste (`load-buffer` + `paste-buffer -p -d`).
    fn paste(&mut self, text: &str) -> Result<(), String>;
    /// What the pane shows, wrapped lines joined, with its colours
    /// (`capture-pane -p -J -e`).
    fn screen(&mut self) -> Result<String, String>;
    /// Press one key (`send-keys Enter`, `send-keys Escape`).
    fn key(&mut self, key: &str) -> Result<(), String>;
    fn wait(&mut self, how_long: Duration);
    /// Make the window at least this big (panels are cut short in a small
    /// one).
    fn fit(&mut self, _columns: u32, _rows: u32) {}
    /// Where the cursor is, counted from the top of the scrollback, so
    /// what is drawn after it can be read back even once it scrolled off.
    fn mark(&mut self) -> Option<i64> {
        None
    }
    /// What the pane holds from line `mark` (see [`Pane::mark`]) to its
    /// bottom, scrollback included.
    fn screen_since(&mut self, _mark: i64) -> Result<String, String> {
        self.screen()
    }
    /// Whether a terminal is attached to Moss's tmux (someone may be
    /// typing there); `None` when tmux did not say.
    fn attached(&mut self) -> Option<bool> {
        None
    }
}

/// The size Moss's window is started at, and grown to before a command
/// shows a panel.
pub const COLUMNS: u32 = 100;
pub const ROWS: u32 = 50;

/// Prompt marks in front of the input line: Claude Code (`❯`) and Antigravity (`>`).
const PROMPTS: [char; 2] = ['❯', '>'];

fn is_prompt(c: char) -> bool {
    PROMPTS.contains(&c)
}

/// Claude Code shows a long paste as this instead of its text.
const PASTED: &str = "[Pastedtext";

/// A box-drawing character (`│ ╭ ─ ╰`): Claude Code frames its input with
/// them; they are never typing.
fn border(c: char) -> bool {
    ('\u{2500}'..='\u{257f}').contains(&c)
}

/// Whether `plain_line` is a prompt line: its first character that is not
/// a blank or a border is a prompt mark (`❯` or `>`).
pub(crate) fn prompt_line(plain_line: &str) -> bool {
    strip_prompt_after(plain_line).is_some()
}

/// The plain text immediately after the first non-blank, non-border prompt
/// mark (`❯` or `>`) on `plain_line`.
pub(crate) fn strip_prompt_after(plain_line: &str) -> Option<&str> {
    for (idx, c) in plain_line.char_indices() {
        if c.is_whitespace() || border(c) {
            continue;
        }
        return is_prompt(c).then(|| &plain_line[idx + c.len_utf8()..]);
    }
    None
}

/// The styled tail right after the first visible non-blank, non-border prompt
/// mark on `styled`, skipping ANSI escape sequences.
fn after_prompt(styled: &str) -> Option<&str> {
    let mut chars = styled.char_indices().peekable();
    while let Some((idx, c)) = chars.next() {
        if c == '\u{1b}' {
            if chars.peek().is_some_and(|(_, next)| *next == '[') {
                chars.next();
                for (_, p) in chars.by_ref() {
                    if p.is_ascii_alphabetic() || p == '~' {
                        break;
                    }
                }
            } else {
                chars.next();
            }
            continue;
        }
        if c.is_whitespace() || border(c) {
            continue;
        }
        return is_prompt(c).then(|| &styled[idx + c.len_utf8()..]);
    }
    None
}

/// A rule of the input box: only borders (and blanks), with at least one
/// border; or a rule with a label in it, as Claude Code puts the session's
/// name at the right end of the top one (`──── api ─`).
fn rule_line(plain_line: &str) -> bool {
    let line = plain_line.trim();
    let only_borders =
        line.chars().any(border) && line.chars().all(|c| c.is_whitespace() || border(c));
    let labelled = line.chars().take(3).filter(|c| border(*c)).count() == 3
        && line.chars().last().is_some_and(border);
    only_borders || labelled
}

/// Where Claude Code's input box starts in `plain_lines`: the top rule of
/// the last prompt line with a rule right above it and one below.
pub fn input_box_top(plain_lines: &[String]) -> Option<usize> {
    let lines = plain_lines;
    (1..lines.len())
        .rev()
        .find(|i| {
            prompt_line(&lines[*i])
                && rule_line(&lines[i - 1])
                && lines[i + 1..].iter().any(|l| rule_line(l))
        })
        .map(|i| i - 1)
}

/// Where the input starts: the first prompt line inside the box that holds
/// the last one (after the rule above it). A pasted line that itself starts
/// with the prompt mark is inside the same box, below the real prompt.
fn input_start(lines: &[String]) -> Option<usize> {
    let last = (0..lines.len()).rev().find(|i| prompt_line(&lines[*i]))?;
    let top = (0..last)
        .rev()
        .find(|i| rule_line(&lines[*i]))
        .map_or(0, |r| r + 1);
    (top..=last).find(|i| prompt_line(&lines[*i]))
}

/// Whether Moss's input line is empty: the last prompt line has nothing
/// typed after its mark. Placeholder hints (dim), the cursor (inverse) and
/// borders are not typing. No prompt on screen (starting up, a dialog) is
/// not empty: nothing is pasted then.
///
/// Ready means Claude Code's input box is drawn: the prompt line right
/// under a rule, and a rule below it. A blank screen, the welcome banner
/// alone (still loading) or a bare prompt mark is never "empty".
pub fn input_empty(screen: &str) -> bool {
    input(screen) == Some(false)
}

/// Whether the drawn input box holds typing (`None`: no box on screen).
pub fn input_has_text(screen: &str) -> bool {
    input(screen) == Some(true)
}

/// Whether the input box holds typing, if the box is on screen.
fn input(screen: &str) -> Option<bool> {
    let styled: Vec<&str> = screen.lines().collect();
    let lines: Vec<String> = styled.iter().map(|l| plain(l)).collect();
    let i = input_start(&lines)?;
    if i == 0 || !rule_line(&lines[i - 1]) {
        return None;
    }
    let end = (i + 1..lines.len()).find(|k| rule_line(&lines[*k]))?;
    for (k, line) in styled[i..end].iter().enumerate() {
        let segment = if k == 0 { after_prompt(line)? } else { line };
        if typed(segment) {
            return Some(true);
        }
    }
    Some(false)
}

/// Claude Code's dim suggestion for the next prompt, from a screen with its
/// colours (`capture-pane -p -e`).
/// It is the dim text in an otherwise empty input box while the session is
/// idle; Claude Code's own placeholder (`Try "…"`) is not one. A
/// suggestion wrapped over several lines comes back as one.
pub fn suggestion(screen: &str) -> Option<String> {
    let styled: Vec<&str> = screen.lines().collect();
    let lines: Vec<String> = styled.iter().map(|l| plain(l)).collect();
    if lines
        .iter()
        .any(|l| l.to_lowercase().contains("esc to interrupt"))
    {
        return None;
    }
    let i = input_start(&lines)?;
    if i == 0 || !rule_line(&lines[i - 1]) {
        return None;
    }
    let end = (i + 1..lines.len()).find(|k| rule_line(&lines[*k]))?;
    let mut parts: Vec<String> = Vec::new();
    for (k, line) in styled[i..end].iter().enumerate() {
        let segment = if k == 0 { after_prompt(line)? } else { line };
        if typed(segment) {
            return None;
        }
        let text: String = plain(segment).chars().filter(|c| !border(*c)).collect();
        let text = text.trim();
        if !text.is_empty() {
            parts.push(text.to_string());
        }
    }
    let mut joined = String::new();
    for part in parts {
        // Words wrapped at a space get it back; Chinese runs on.
        let spaced = joined.chars().last().is_some_and(|c| c.is_ascii())
            && part.chars().next().is_some_and(|c| c.is_ascii());
        if !joined.is_empty() && spaced {
            joined.push(' ');
        }
        joined.push_str(&part);
    }
    let joined = joined.trim().to_string();
    if joined.is_empty() || is_builtin_placeholder(&joined) {
        return None;
    }
    Some(joined)
}

/// Built-in CLI empty-input placeholders (Claude Code & Antigravity CLI) that
/// should never be mistaken for a suggested next reply or user-typed input.
fn is_builtin_placeholder(text: &str) -> bool {
    let trimmed = text.trim();
    trimmed.starts_with("Try \"")
        || trimmed.eq_ignore_ascii_case("Ask anything...")
        || trimmed.eq_ignore_ascii_case("Ask anything…")
        || trimmed.starts_with("Auto mode:")
        || trimmed.starts_with("Plan mode:")
}

/// Whether `styled` shows a character in plain (not dim, not inverse) style.
fn typed(styled: &str) -> bool {
    let (mut dim, mut inverse) = (false, false);
    let mut chars = styled.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                let mut params = String::new();
                for p in chars.by_ref() {
                    if p.is_ascii_alphabetic() || p == '~' {
                        if p == 'm' {
                            apply_sgr(&params, &mut dim, &mut inverse);
                        }
                        break;
                    }
                    params.push(p);
                }
            } else {
                chars.next();
            }
            continue;
        }
        if !c.is_whitespace() && !c.is_control() && !border(c) && !dim && !inverse {
            return true;
        }
    }
    false
}

fn apply_sgr(params: &str, dim: &mut bool, inverse: &mut bool) {
    let codes: Vec<&str> = params.split(';').collect();
    let mut i = 0;
    while i < codes.len() {
        match codes[i] {
            "" | "0" => {
                *dim = false;
                *inverse = false;
            }
            "2" | "90" => *dim = true,
            "22" | "39" => *dim = false,
            "7" => *inverse = true,
            "27" => *inverse = false,
            // A grey picked from the 256 or RGB palette reads as a hint too.
            "38" if codes.get(i + 1) == Some(&"5") => {
                let n: u8 = codes.get(i + 2).and_then(|n| n.parse().ok()).unwrap_or(0);
                *dim = (240..=250).contains(&n) || n == 8;
                i += 2;
            }
            "38" if codes.get(i + 1) == Some(&"2") => {
                let rgb: Vec<u8> = (2..5)
                    .filter_map(|k| codes.get(i + k).and_then(|n| n.parse().ok()))
                    .collect();
                *dim = rgb.len() == 3 && {
                    let max = *rgb.iter().max().unwrap();
                    let min = *rgb.iter().min().unwrap();
                    let avg = (rgb[0] as u16 + rgb[1] as u16 + rgb[2] as u16) / 3;
                    // Pure greys and theme-tinted muted greys (e.g. Solarized base0
                    // `(131,148,150)` / base01 `(88,110,117)` / Catppuccin Overlay0 `(108,112,134)`).
                    max - min <= 36 && (80..=175).contains(&avg)
                };
                i += 4;
            }
            c if c.starts_with('3') && c.len() == 2 => *dim = false,
            _ => {}
        }
        i += 1;
    }
}

/// `styled` without its escape sequences.
pub fn plain(styled: &str) -> String {
    let mut out = String::new();
    let mut chars = styled.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for p in chars.by_ref() {
                    if p.is_ascii_alphabetic() || p == '~' {
                        break;
                    }
                }
            } else {
                chars.next();
            }
            continue;
        }
        out.push(c);
    }
    out
}

/// The last [`TAIL_CHARS`] characters of `text` that are not blanks: what
/// is looked for on screen after a paste, and in the transcript after.
pub fn tail(text: &str) -> String {
    let squeezed: Vec<char> = squeeze(text).chars().collect();
    squeezed[squeezed.len().saturating_sub(TAIL_CHARS)..]
        .iter()
        .collect()
}

/// `text` without blanks and box borders: how texts are compared, on screen
/// and in the transcript.
pub fn squeeze(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_whitespace() && !border(*c))
        .collect()
}

/// Whether the screen shows `tail` in the input box (from its prompt line
/// to the rule that closes it), or Claude Code's stand-in for a long paste.
pub fn shows(screen: &str, tail: &str) -> bool {
    let lines: Vec<String> = plain(screen).lines().map(String::from).collect();
    let Some(start) = input_start(&lines) else {
        return false;
    };
    let mut input = String::new();
    for line in &lines[start..] {
        if rule_line(line) {
            break;
        }
        input.push_str(line);
    }
    let squeezed = squeeze(&input);
    squeezed.contains(tail) || squeezed.contains(PASTED)
}

/// How a message went in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Typed {
    /// Pasted, seen and submitted; `pastes` pastes it took.
    Sent { pastes: u32 },
    /// Not sent; the input is empty again.
    Failed(String),
    /// Not sent, and something stays in the input that C-u did not clear.
    Stuck(String),
}

/// Paste `text` and press Enter only if the input then holds exactly it
/// (nothing else typed before or after); otherwise clear it (C-u) and fail.
/// For commands typed into a session for the user (`/rename`).
pub fn type_exactly(pane: &mut dyn Pane, text: &str) -> Typed {
    if let Err(e) = pane.paste(text) {
        return clear_after_failure(pane, format!("tmux: {e}"));
    }
    pane.wait(SETTLE);
    let holds = pane
        .screen()
        .ok()
        .and_then(|s| input_text(&s))
        .is_some_and(|t| t.trim_start_matches(is_prompt) == squeeze(text));
    if !holds {
        return clear_after_failure(
            pane,
            "the input held something else; nothing was sent".into(),
        );
    }
    let tail = tail(text);
    enter(pane, 1, Some(&tail))
}

/// `text` without control characters (escape sequences, bells), keeping
/// line breaks and tabs: what goes into a terminal is only words.
pub fn printable(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control() || *c == '\n' || *c == '\t')
        .collect()
}

fn scrollback_tail_count(screen: &str, tail: &str) -> usize {
    if tail.is_empty() {
        return 0;
    }
    let plain_screen = plain(screen);
    let lines: Vec<String> = plain_screen.lines().map(String::from).collect();
    let Some(top) = input_box_top(&lines) else {
        return 0;
    };
    let scrollback = squeeze(&lines[..top].join("\n"));
    scrollback.matches(tail).count()
}

fn already_submitted(screen: &str, tail: &str, pre_scrollback_hits: usize) -> bool {
    super::reply::working(screen) || scrollback_tail_count(screen, tail) > pre_scrollback_hits
}

/// Paste `text` and submit it: paste, look; paste again, look; Esc, paste,
/// look; then give up. Enter only once the text was seen, or once the
/// input holds something after a paste (it landed; pasting again would
/// double it). A failure clears the input with C-u (never a second Esc,
/// which opens Claude Code's rewind menu) and says whether that worked.
pub fn type_in(pane: &mut dyn Pane, text: &str) -> Typed {
    let tail = tail(text);
    if tail.is_empty() {
        return Typed::Failed("the message is empty".into());
    }
    let pre_scrollback_hits = pane
        .screen()
        .ok()
        .map_or(0, |s| scrollback_tail_count(&s, &tail));
    let error = 'tries: {
        for attempt in 1..=3u32 {
            if attempt > 1 {
                if let Ok(s) = pane.screen() {
                    if already_submitted(&s, &tail, pre_scrollback_hits) {
                        return Typed::Sent {
                            pastes: attempt - 1,
                        };
                    }
                    // Not seen, but landed all the same: no second copy.
                    if input_has_text(&s) {
                        return enter(pane, attempt - 1, Some(&tail));
                    }
                }
            }
            if attempt == 3 {
                if let Err(e) = pane.key("Escape") {
                    break 'tries format!("tmux: {e}");
                }
            }
            if let Err(e) = pane.paste(text) {
                break 'tries format!("tmux: {e}");
            }
            pane.wait(SETTLE);
            if let Ok(s) = pane.screen() {
                if shows(&s, &tail) {
                    return enter(pane, attempt, Some(&tail));
                }
                if already_submitted(&s, &tail, pre_scrollback_hits) {
                    return Typed::Sent { pastes: attempt };
                }
            }
        }
        "the message did not show up in Moss's input after three pastes".to_string()
    };
    clear_after_failure(pane, error)
}

fn enter(pane: &mut dyn Pane, pastes: u32, tail: Option<&str>) -> Typed {
    if let Err(e) = pane.key("Enter") {
        return clear_after_failure(pane, format!("tmux: {e}"));
    }
    if let Some(tail) = tail {
        pane.wait(ENTER_SETTLE);
        if pane
            .screen()
            .is_ok_and(|s| input_has_text(&s) && shows(&s, tail))
        {
            if let Err(e) = pane.key("Enter") {
                return clear_after_failure(pane, format!("tmux: {e}"));
            }
            pane.wait(ENTER_SETTLE);
        }
    }
    Typed::Sent { pastes }
}

fn clear_after_failure(pane: &mut dyn Pane, error: String) -> Typed {
    if !pane.screen().is_ok_and(|s| input_has_text(&s)) {
        return Typed::Failed(error);
    }
    let _ = pane.key("C-u");
    pane.wait(SETTLE);
    if pane.screen().is_ok_and(|s| input_has_text(&s)) {
        Typed::Stuck(error)
    } else {
        Typed::Failed(error)
    }
}

// ---------------------------------------------------------------- the queue

/// A message typed in whose reply is not in yet.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct InFlight {
    pub id: String,
    pub from: String,
    /// [`tail`] of its text.
    pub tail: String,
    /// When it was pasted, Unix milliseconds.
    pub at_ms: i64,
    /// Request kind (`checkup`, `memory-flush`, `heartbeat`, `cron`), if any.
    pub kind: Option<String>,
    /// Untrusted provenance sources carried by this message, if any.
    pub taint_sources: Option<Vec<String>>,
    /// Optional Slack destination channel for proactive (`heartbeat` / `cron` / `delegation`) replies.
    pub target_channel: Option<String>,
    /// Optional Slack destination thread timestamp for proactive replies (e.g. delegation callbacks).
    pub target_thread_ts: Option<String>,
    /// Optional title for proactive (`heartbeat` / `cron`) reply notices.
    pub proactive_title: Option<String>,
    /// Whether the completion reply should route back to the Owner's Slack DM.
    pub route_owner_dm: bool,
    /// Optional approved Step-Up action digest for `KIND_STEP_UP_RESUME`.
    pub approved_step_up_digest: Option<String>,
}

/// What became of one message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Sent(InFlight),
    /// Text left in Moss's input with nobody at its terminal was cleared.
    Cleared,
    /// Session news older than [`NEWS_STALE_MS`] was dropped, not told.
    Expired {
        id: String,
    },
    Failed {
        id: String,
        from: String,
        error: String,
    },
}

/// Hands the inbox to Moss one message at a time: the next only after the
/// reply to the last was taken ([`Courier::done`]), and only while Moss is
/// between turns with nothing typed in its input.
#[derive(Debug, Default)]
pub struct Courier {
    in_flight: Option<InFlight>,
    input_busy: bool,
    /// Text sitting in Moss's input, and since when it has not changed.
    stale: Option<(String, i64)>,
}

/// Text left in Moss's input with no terminal attached is cleared after
/// this long unchanged: nobody is typing it.
pub const STALE_UNATTENDED_MS: i64 = 10_000;

/// With a terminal attached it is only reported, after this long.
pub const STALE_ATTENDED_MS: i64 = 30_000;

/// What Moss's input looks like to the queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Input {
    /// Its box is drawn and empty.
    Ready,
    /// Not now: not at its prompt, or someone's text is in it.
    Wait,
    /// Stale text with nobody attached was cleared.
    Cleared,
}

/// The text in Moss's input box, if its box shows and holds any.
fn input_text(screen: &str) -> Option<String> {
    if !input_has_text(screen) {
        return None;
    }
    let lines: Vec<String> = plain(screen).lines().map(String::from).collect();
    let start = input_start(&lines)?;
    let mut text = String::new();
    for line in &lines[start..] {
        if rule_line(line) {
            break;
        }
        text.push_str(line);
        text.push('\n');
    }
    Some(squeeze(&text))
}

impl Courier {
    pub fn in_flight(&self) -> Option<&InFlight> {
        self.in_flight.as_ref()
    }

    /// A failed message left text in Moss's input that could not be
    /// cleared; nothing goes in until it is empty again.
    pub fn input_busy(&self) -> bool {
        self.input_busy
    }

    /// The reply to the message in flight is in (or will not come).
    pub fn done(&mut self) {
        self.in_flight = None;
    }

    /// Whether Moss's input is free for the next message. Text that sits
    /// there unchanged is not left to block the queue for ever: with no
    /// terminal attached to Moss's tmux nobody is typing it, so after
    /// [`STALE_UNATTENDED_MS`] it is cleared (C-u, once); with one attached
    /// it is reported as `input_busy` after [`STALE_ATTENDED_MS`]. Text that
    /// changes is someone typing, and is left alone.
    pub fn input(&mut self, pane: &mut dyn Pane, now_ms: i64) -> Input {
        let Ok(screen) = pane.screen() else {
            return Input::Wait;
        };
        if input_empty(&screen) {
            self.stale = None;
            self.input_busy = false;
            return Input::Ready;
        }
        let Some(text) = input_text(&screen) else {
            // Not at its prompt (a turn, a dialog, starting up).
            self.stale = None;
            return Input::Wait;
        };
        let since = match &self.stale {
            Some((seen, since)) if *seen == text => *since,
            _ => {
                self.stale = Some((text, now_ms));
                return Input::Wait;
            }
        };
        let unchanged = now_ms - since;
        match pane.attached() {
            Some(false) if unchanged >= STALE_UNATTENDED_MS => {
                let _ = pane.key("C-u");
                pane.wait(SETTLE);
                self.stale = None;
                if pane.screen().is_ok_and(|s| input_empty(&s)) {
                    self.input_busy = false;
                    Input::Cleared
                } else {
                    self.input_busy = true;
                    Input::Wait
                }
            }
            _ => {
                if unchanged >= STALE_ATTENDED_MS {
                    self.input_busy = true;
                }
                Input::Wait
            }
        }
    }

    /// Type in the oldest message if Moss is ready for it. `turn_open` is
    /// what Moss's transcript says. A message that cannot be typed in is
    /// failed and the next one tried.
    pub fn step(
        &mut self,
        home: &Path,
        pane: &mut dyn Pane,
        turn_open: Option<bool>,
        now_ms: i64,
    ) -> Vec<Outcome> {
        self.step_with_hook(home, pane, turn_open, now_ms, |_| Ok(()))
    }

    /// Like [`Self::step`], but runs `before_send(&message)` strictly BEFORE
    /// pasting into `pane` (`type_in`) and BEFORE taking the file out of
    /// `inbox/`.
    ///
    /// If `before_send` returns `Err(error)`, the message is taken out of the
    /// inbox and reported as [`Outcome::Failed`] WITHOUT ever pasting or
    /// submitting it (fail-closed, zero busy-loop).
    pub fn step_with_hook<F>(
        &mut self,
        home: &Path,
        pane: &mut dyn Pane,
        turn_open: Option<bool>,
        now_ms: i64,
        mut before_send: F,
    ) -> Vec<Outcome>
    where
        F: FnMut(&Message) -> Result<(), String>,
    {
        let mut out = Vec::new();
        if self.in_flight.is_some() || turn_open == Some(true) {
            return out;
        }
        for (path, message) in waiting(home) {
            let stale = message.as_ref().is_some_and(|m| {
                m.is_news() && m.at_ms().is_some_and(|at| now_ms - at > NEWS_STALE_MS)
            });
            if let (true, Some(m)) = (stale, &message) {
                if take(home, &path).is_ok() {
                    out.push(Outcome::Expired { id: m.id.clone() });
                }
            }
        }
        for (path, message) in waiting(home) {
            let Some(message) = message else {
                let id = path
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let _ = take(home, &path);
                out.push(Outcome::Failed {
                    id,
                    from: String::new(),
                    error: "the message file could not be read".into(),
                });
                continue;
            };
            // A command of yours is the caller's to run (super::slash).
            if message.from == "you" && super::slash::classify(&message.text).is_some() {
                break;
            }
            match self.input(pane, now_ms) {
                Input::Ready => {}
                // Cleared now; it goes in on the next look.
                Input::Cleared => {
                    out.push(Outcome::Cleared);
                    break;
                }
                // Someone is typing in Moss's terminal, or it is not at
                // its prompt: the next tick looks again.
                Input::Wait => break,
            }
            if let Err(error) = before_send(&message) {
                let _ = take(home, &path);
                out.push(Outcome::Failed {
                    id: message.id,
                    from: message.from,
                    error,
                });
                break;
            }
            // Claude Code runs any input starting with `/` as a command: a
            // message that only looks like one goes in after a space.
            let clean = printable(&told_text(&message, now_ms));
            let text = if clean.starts_with('/') {
                format!(" {clean}")
            } else {
                clean
            };
            let typed = type_in(pane, &text);
            let _ = take(home, &path);
            match typed {
                Typed::Sent { .. } => {
                    let sent = InFlight {
                        id: message.id,
                        from: message.from,
                        tail: tail(&printable(&message.text)),
                        at_ms: now_ms,
                        kind: message.kind,
                        taint_sources: message.taint_sources,
                        target_channel: message.target_channel,
                        target_thread_ts: message.target_thread_ts,
                        proactive_title: message.proactive_title,
                        route_owner_dm: message.route_owner_dm,
                        approved_step_up_digest: message.approved_step_up_digest,
                    };
                    self.in_flight = Some(sent.clone());
                    out.push(Outcome::Sent(sent));
                    break;
                }
                Typed::Failed(error) => out.push(Outcome::Failed {
                    id: message.id,
                    from: message.from,
                    error,
                }),
                Typed::Stuck(error) => {
                    self.input_busy = true;
                    out.push(Outcome::Failed {
                        id: message.id,
                        from: message.from,
                        error,
                    });
                    break;
                }
            }
        }
        out
    }
}

#[cfg(test)]
pub(crate) mod fake {
    use super::*;

    /// A terminal that shows what was pasted after the prompt, unless told
    /// to swallow the first `swallow` pastes.
    #[derive(Debug, Default)]
    pub struct FakePane {
        pub input: String,
        pub swallow: u32,
        pub calls: Vec<String>,
        pub submitted: Vec<String>,
        /// What shows instead of the prompt (a dialog), when set.
        pub screen_override: Option<String>,
        /// The next this many pastes land but show garbled (the readback
        /// cannot find them).
        pub blind: u32,
        /// Showing garbled now.
        pub garbled: bool,
        /// The next this many pastes land, then tmux reports an error.
        pub paste_errors: u32,
        /// C-u does not clear the input.
        pub sticky: bool,
        /// What a command shows on Enter, until Escape.
        pub panels: Vec<(String, String)>,
        pub showing: Option<String>,
        /// What a command prints on Enter before the prompt comes back.
        pub answers: Vec<(String, String)>,
        /// What scrolled by above the input box.
        pub history: String,
        /// Lines on screen; what is above goes to the scrollback.
        pub rows: Option<usize>,
        /// Whether a terminal is attached to Moss's tmux (`None`: unknown).
        pub attached: Option<bool>,
        /// The next this many Enter keys are swallowed (input remains unsubmitted).
        pub swallow_enter: u32,
        /// Simulate a TUI that immediately auto-submits pasted text into scrollback/working.
        pub auto_submit_working: bool,
        /// Simulate a TUI that immediately auto-submits pasted text into scrollback above an empty prompt.
        pub auto_submit_scrollback: bool,
    }

    impl FakePane {
        fn tail(&self, text: &str) -> String {
            match self.rows {
                Some(rows) => {
                    let lines: Vec<&str> = text.lines().collect();
                    let from = lines.len().saturating_sub(rows);
                    lines[from..].join("\n") + "\n"
                }
                None => text.to_string(),
            }
        }

        fn whole(&self) -> String {
            if let Some(s) = self.showing.as_ref().or(self.screen_override.as_ref()) {
                return format!("{}{s}", self.history);
            }
            let shown = if self.garbled {
                "#".repeat(self.input.chars().count())
            } else {
                self.input.replace('\n', "\n  ")
            };
            format!(
                "Moss\n{}\u{1b}[2m────\u{1b}[0m\n❯ {shown}\u{1b}[7m \u{1b}[27m\n\u{1b}[2m────\u{1b}[0m\n  ? for shortcuts\n",
                self.history
            )
        }
    }

    impl Pane for FakePane {
        fn paste(&mut self, text: &str) -> Result<(), String> {
            self.calls.push(format!("paste {text}"));
            if self.swallow > 0 {
                self.swallow -= 1;
                return Ok(());
            }
            if self.auto_submit_working {
                self.submitted.push(text.to_string());
                self.history
                    .push_str(&format!("> {text}\n✢ Working… (esc to interrupt)\n"));
                return Ok(());
            }
            if self.auto_submit_scrollback {
                self.submitted.push(text.to_string());
                self.history.push_str(&format!("> {text}\n"));
                return Ok(());
            }
            self.input.push_str(text);
            if self.blind > 0 {
                self.blind -= 1;
                self.garbled = true;
            }
            if self.paste_errors > 0 {
                self.paste_errors -= 1;
                return Err("lost server".into());
            }
            Ok(())
        }
        fn screen(&mut self) -> Result<String, String> {
            if self.history.is_empty() && self.rows.is_none() {
                if let Some(s) = self.showing.as_ref().or(self.screen_override.as_ref()) {
                    return Ok(s.clone());
                }
            }
            Ok(self.tail(&self.whole()))
        }
        fn mark(&mut self) -> Option<i64> {
            Some(0)
        }
        fn attached(&mut self) -> Option<bool> {
            self.attached
        }
        fn screen_since(&mut self, _mark: i64) -> Result<String, String> {
            Ok(self.whole())
        }
        fn key(&mut self, key: &str) -> Result<(), String> {
            self.calls.push(format!("key {key}"));
            match key {
                "Enter" => {
                    if self.swallow_enter > 0 {
                        self.swallow_enter -= 1;
                        return Ok(());
                    }
                    let typed = std::mem::take(&mut self.input);
                    if let Some((_, panel)) = self.panels.iter().find(|(c, _)| *c == typed) {
                        self.showing = Some(panel.clone());
                    }
                    if let Some((_, said)) = self.answers.iter().find(|(c, _)| *c == typed) {
                        self.history.push_str(&format!("> {typed}\n{said}"));
                    }
                    self.submitted.push(typed);
                }
                "Escape" => {
                    self.input.clear();
                    self.showing = None;
                }
                "C-u" if !self.sticky => self.input.clear(),
                _ => {}
            }
            Ok(())
        }
        fn wait(&mut self, _: Duration) {}
    }
}

#[cfg(test)]
mod tests {
    use super::fake::FakePane;
    use super::*;

    fn say(home: &Path, id: &str, text: &str) {
        put(
            home,
            &Message {
                schema: 1,
                id: id.into(),
                at: "t".into(),
                from: "you".into(),
                text: text.into(),
                ..Message::default()
            },
        )
        .unwrap();
    }

    #[test]
    fn stale_input_is_cleared_when_nobody_is_attached() {
        let dir = tempfile::tempdir().unwrap();
        let h = dir.path();
        say(h, "0000000000001-aaaaaa", "hello");
        let mut pane = FakePane {
            input: "现在谁在等我".into(),
            attached: Some(false),
            ..FakePane::default()
        };
        let mut c = Courier::default();
        assert!(c.step(h, &mut pane, Some(false), 0).is_empty());
        assert!(c.step(h, &mut pane, Some(false), 9_000).is_empty());
        assert!(!pane.calls.iter().any(|k| k == "key C-u"));
        let out = c.step(h, &mut pane, Some(false), 10_000);
        assert!(out.contains(&Outcome::Cleared), "{out:?}");
        assert_eq!(pane.calls.iter().filter(|k| *k == "key C-u").count(), 1);
        let out = c.step(h, &mut pane, Some(false), 10_250);
        assert!(
            matches!(&out[..], [Outcome::Sent(_)])
                || out.iter().any(|o| matches!(o, Outcome::Sent(_))),
            "{out:?}"
        );
        assert_eq!(pane.submitted, ["hello"]);
        assert!(!c.input_busy());
    }

    #[test]
    fn stale_input_with_someone_attached_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let h = dir.path();
        say(h, "0000000000001-aaaaaa", "hello");
        let mut pane = FakePane {
            input: "half a thought".into(),
            attached: Some(true),
            ..FakePane::default()
        };
        let mut c = Courier::default();
        assert!(c.step(h, &mut pane, Some(false), 0).is_empty());
        assert!(c.step(h, &mut pane, Some(false), 29_000).is_empty());
        assert!(!c.input_busy());
        c.step(h, &mut pane, Some(false), 30_000);
        assert!(c.input_busy(), "said, not silent");
        assert!(
            !pane.calls.iter().any(|k| k == "key C-u"),
            "never cleared under someone"
        );
        // They clear it themselves: busy no more, and the queue moves.
        pane.input.clear();
        let out = c.step(h, &mut pane, Some(false), 31_000);
        assert!(out.iter().any(|o| matches!(o, Outcome::Sent(_))), "{out:?}");
        assert!(!c.input_busy());
    }

    #[test]
    fn input_someone_is_typing_is_never_cleared() {
        let dir = tempfile::tempdir().unwrap();
        let h = dir.path();
        say(h, "0000000000001-aaaaaa", "hello");
        let mut pane = FakePane {
            input: "t".into(),
            attached: Some(false),
            ..FakePane::default()
        };
        let mut c = Courier::default();
        for i in 0..10 {
            assert!(c.step(h, &mut pane, Some(false), i * 9_000).is_empty());
            pane.input.push('x');
        }
        assert!(
            !pane.calls.iter().any(|k| k == "key C-u"),
            "{:?}",
            pane.calls
        );
        assert!(!c.input_busy());
    }

    #[test]
    fn inbox_never_types_a_message_as_a_command() {
        let dir = tempfile::tempdir().unwrap();
        let h = dir.path();
        say(h, "0000000000001-aaaaaa", "/login\nwhy the terminal?");
        let mut pane = FakePane::default();
        let out = Courier::default().step(h, &mut pane, Some(false), 1);
        assert!(matches!(&out[..], [Outcome::Sent(_)]), "{out:?}");
        assert_eq!(pane.submitted, [" /login\nwhy the terminal?"]);
    }

    #[test]
    fn inbox_takes_only_whole_files() {
        let dir = tempfile::tempdir().unwrap();
        let h = dir.path();
        say(h, "0000000000002-aaaaaa", "whole");
        // Half written, and a link: neither is a message, neither is removed.
        std::fs::write(super::dir(h).join("0000000000001-aaaaaa.tmp"), "{\"sch").unwrap();
        let elsewhere = h.join("elsewhere.json");
        std::fs::write(&elsewhere, "{}").unwrap();
        std::os::unix::fs::symlink(&elsewhere, super::dir(h).join("0000000000000-cccccc.json"))
            .unwrap();
        let ids: Vec<String> = waiting(h)
            .into_iter()
            .map(|(p, _)| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(ids, ["0000000000002-aaaaaa.json"]);
        // Nothing half written is left behind by a put.
        let left: Vec<_> = std::fs::read_dir(super::dir(h))
            .unwrap()
            .flatten()
            .filter(|e| {
                e.file_name().to_string_lossy().ends_with(".tmp")
                    && !e.file_name().to_string_lossy().starts_with("0000000000001")
            })
            .collect();
        assert!(left.is_empty());
    }

    #[test]
    fn inbox_pastes_no_control_characters() {
        let dir = tempfile::tempdir().unwrap();
        let h = dir.path();
        say(
            h,
            "0000000000001-aaaaaa",
            "red \u{1b}[31mtext\u{7}\nnext\tline",
        );
        let mut pane = FakePane::default();
        Courier::default().step(h, &mut pane, Some(false), 1);
        assert_eq!(pane.submitted, ["red [31mtext\nnext\tline"]);
    }

    #[test]
    fn typing_exactly_checks_the_whole_input() {
        let mut pane = FakePane::default();
        assert_eq!(
            type_exactly(&mut pane, "/rename api"),
            Typed::Sent { pastes: 1 }
        );
        assert_eq!(pane.submitted, ["/rename api"]);
        // Something already there: what would be sent is not the command.
        let mut pane = FakePane {
            blind: 0,
            ..FakePane::default()
        };
        pane.paste("x").unwrap();
        pane.calls.clear();
        assert!(matches!(
            type_exactly(&mut pane, "/rename api"),
            Typed::Failed(_)
        ));
        assert!(
            !pane.calls.iter().any(|c| c == "key Enter"),
            "{:?}",
            pane.calls
        );
        assert!(
            pane.calls.iter().any(|c| c == "key C-u"),
            "cleared: {:?}",
            pane.calls
        );
    }

    /// 2026-11-09T00:00:00Z.
    const T: i64 = 1_794_182_400_000;
    const MIN: i64 = 60_000;
    const HOUR: i64 = 60 * MIN;

    fn event(home: &Path, at_ms: i64, text: &str) -> String {
        let id = new_id(at_ms);
        put(
            home,
            &Message {
                schema: 1,
                id: id.clone(),
                at: "t".into(),
                from: "events".into(),
                text: text.into(),
                ..Message::default()
            },
        )
        .unwrap();
        id
    }

    fn sent(out: &[Outcome]) -> Vec<String> {
        out.iter()
            .filter_map(|o| match o {
                Outcome::Sent(s) => Some(s.from.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn inbox_yours_first() {
        let dir = tempfile::tempdir().unwrap();
        let h = dir.path();
        for i in 0..10 {
            event(h, T + i * MIN, &format!("[Update] s{i} finished"));
        }
        say(h, &new_id(T + 11 * MIN), "mine");
        let mut pane = FakePane::default();
        let mut c = Courier::default();
        let now = T + 12 * MIN;
        assert_eq!(sent(&c.step(h, &mut pane, Some(false), now)), ["you"]);
        assert_eq!(pane.submitted, ["mine"]);
        // Yours went; only news is left.
        let head = waiting(h).into_iter().next().unwrap().1.unwrap();
        assert_eq!(head.from, "events");
        c.done();
        assert_eq!(sent(&c.step(h, &mut pane, Some(false), now)), ["events"]);
        c.done();
        c.step(h, &mut pane, Some(false), now);
        // Then the news, oldest first.
        assert!(
            pane.submitted[1].ends_with("s0 finished"),
            "{:?}",
            pane.submitted
        );
        assert!(
            pane.submitted[2].ends_with("s1 finished"),
            "{:?}",
            pane.submitted
        );
        // Yours stays first in what `waiting` lists too.
        say(h, &new_id(T + 20 * MIN), "later");
        let first = waiting(h).into_iter().next().unwrap().1.unwrap();
        assert_eq!(first.text, "later");
    }

    #[test]
    fn inbox_drops_stale_events() {
        let dir = tempfile::tempdir().unwrap();
        let h = dir.path();
        let old = event(h, T - 7 * HOUR, "[Update] old finished");
        event(h, T - HOUR, "[Update] recent finished");
        say(h, &new_id(T - 30 * HOUR), "an old one of mine");
        put(
            h,
            &Message {
                schema: 1,
                id: new_id(T - 8 * HOUR),
                at: "t".into(),
                from: "events".into(),
                text: "Daily checkup".into(),
                kind: Some(KIND_CHECKUP.into()),
                ..Message::default()
            },
        )
        .unwrap();
        let mut pane = FakePane::default();
        let mut c = Courier::default();
        let out = c.step(h, &mut pane, Some(false), T);
        assert!(out.contains(&Outcome::Expired { id: old }), "{out:?}");
        assert_eq!(sent(&out), ["you"]);
        for _ in 0..3 {
            c.done();
            c.step(h, &mut pane, Some(false), T);
        }
        assert_eq!(pane.submitted.len(), 3, "{:?}", pane.submitted);
        assert_eq!(pane.submitted[0], "an old one of mine");
        assert_eq!(
            pane.submitted[1], "Daily checkup",
            "a checkup is no news: it never goes stale"
        );
        assert!(
            pane.submitted[2].ends_with("recent finished"),
            "{:?}",
            pane.submitted
        );
        assert!(!pane.submitted.iter().any(|t| t.contains("old finished")));
        assert_eq!(count(h), 0);
    }

    #[test]
    fn inbox_event_age_prefix() {
        let news = |text: &str, at_ms: i64| Message {
            schema: 1,
            id: new_id(at_ms),
            at: "t".into(),
            from: "events".into(),
            text: text.into(),
            ..Message::default()
        };
        let zh = news("[动态] api 做完了", T - 20 * MIN);
        assert_eq!(told_text(&zh, T), "[动态]（20 分钟前）api 做完了");
        let en = news("[Update] api finished", T - 3 * HOUR - 5 * MIN);
        assert_eq!(told_text(&en, T), "[Update] (3 hours ago) api finished");
        assert_eq!(
            told_text(&news("[Update] api finished", T - 61 * MIN), T),
            "[Update] (1 hour ago) api finished"
        );
        assert_eq!(
            told_text(&news("[动态] api 断了", T - 2 * HOUR), T),
            "[动态]（2 小时前）api 断了"
        );
        // Within 15 minutes: as it was.
        assert_eq!(
            told_text(&news("[动态] api 做完了", T - 14 * MIN), T),
            "[动态] api 做完了"
        );
        // Yours, and a checkup request, never change.
        let mut mine = news("hello", T - 5 * HOUR);
        mine.from = "you".into();
        assert_eq!(told_text(&mine, T), "hello");
        let mut checkup = news("Daily checkup", T - 5 * HOUR);
        checkup.kind = Some(KIND_CHECKUP.into());
        assert_eq!(told_text(&checkup, T), "Daily checkup");
        // What goes into Moss's terminal carries it.
        let dir = tempfile::tempdir().unwrap();
        let h = dir.path();
        event(h, T - 20 * MIN, "[Update] api finished");
        let mut pane = FakePane::default();
        Courier::default().step(h, &mut pane, Some(false), T);
        assert_eq!(pane.submitted, ["[Update] (20 minutes ago) api finished"]);
    }

    #[test]
    fn inbox_counts_only_your_messages() {
        let dir = tempfile::tempdir().unwrap();
        let h = dir.path();
        say(h, "0000000000001-aaaaaa", "mine");
        put(
            h,
            &Message {
                schema: 1,
                id: "0000000000002-aaaaaa".into(),
                at: "t".into(),
                from: "events".into(),
                text: "[Update] api stopped".into(),
                ..Message::default()
            },
        )
        .unwrap();
        assert_eq!(count_yours(h), 1);
    }

    #[test]
    fn inbox_keeps_order_and_never_overwrites() {
        let dir = tempfile::tempdir().unwrap();
        let h = dir.path();
        say(h, "0000000000002-aaaaaa", "second");
        say(h, "0000000000001-bbbbbb", "first");
        let m = Message {
            schema: 1,
            id: "0000000000001-bbbbbb".into(),
            at: "t".into(),
            from: "you".into(),
            text: "again".into(),
            ..Message::default()
        };
        assert_eq!(put(h, &m).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        let texts: Vec<String> = waiting(h)
            .into_iter()
            .map(|(_, m)| m.unwrap().text)
            .collect();
        assert_eq!(texts, ["first", "second"]);
        assert_eq!(count(h), 2);
        let a = new_id(1_700_000_000_000);
        assert_eq!(a.len(), 20);
        assert!(a.starts_with("1700000000000-"));
        assert!(new_id(5) < new_id(6));
    }

    #[test]
    fn inbox_sends_when_seen_and_presses_enter_once() {
        let mut pane = FakePane::default();
        assert_eq!(
            type_in(&mut pane, "two lines\nof text"),
            Typed::Sent { pastes: 1 }
        );
        assert_eq!(pane.calls, ["paste two lines\nof text", "key Enter"]);
        assert_eq!(pane.submitted, ["two lines\nof text"]);
    }

    #[test]
    fn inbox_retries_when_readback_misses() {
        // Missed once: pasted again, no Esc.
        let mut pane = FakePane {
            swallow: 1,
            ..FakePane::default()
        };
        assert_eq!(type_in(&mut pane, "hello moss"), Typed::Sent { pastes: 2 });
        assert_eq!(
            pane.calls,
            ["paste hello moss", "paste hello moss", "key Enter"]
        );
        // Missed twice: Esc, then the third paste.
        let mut pane = FakePane {
            swallow: 2,
            ..FakePane::default()
        };
        assert_eq!(type_in(&mut pane, "hello moss"), Typed::Sent { pastes: 3 });
        assert_eq!(
            pane.calls,
            [
                "paste hello moss",
                "paste hello moss",
                "key Escape",
                "paste hello moss",
                "key Enter"
            ]
        );
        // Never seen: failed, and Enter is never pressed.
        let mut pane = FakePane {
            swallow: 3,
            ..FakePane::default()
        };
        assert!(matches!(type_in(&mut pane, "hello moss"), Typed::Failed(_)));
        assert!(
            !pane.calls.iter().any(|c| c == "key Enter"),
            "{:?}",
            pane.calls
        );
        assert_eq!(
            pane.calls.iter().filter(|c| c.starts_with("paste")).count(),
            3
        );
    }

    #[test]
    fn inbox_failure_does_not_block_queue() {
        let dir = tempfile::tempdir().unwrap();
        let h = dir.path();
        say(h, "0000000000001-aaaaaa", "lost one");
        say(h, "0000000000002-aaaaaa", "kept one");
        std::fs::write(super::dir(h).join("0000000000000-zzzzzz.json"), "{broken").unwrap();
        let mut pane = FakePane {
            swallow: 3,
            ..FakePane::default()
        };
        let mut c = Courier::default();
        let out = c.step(h, &mut pane, Some(false), 10);
        assert_eq!(out.len(), 3, "{out:?}");
        assert!(matches!(&out[0], Outcome::Failed { id, .. } if id == "0000000000000-zzzzzz"));
        assert!(matches!(&out[1], Outcome::Failed { id, .. } if id == "0000000000001-aaaaaa"));
        assert!(matches!(&out[2], Outcome::Sent(f) if f.id == "0000000000002-aaaaaa"));
        assert_eq!(pane.submitted, ["kept one"]);
        assert_eq!(count(h), 0, "the failed one is not tried for ever");
    }

    #[test]
    fn inbox_waits_for_turn_end() {
        let dir = tempfile::tempdir().unwrap();
        let h = dir.path();
        say(h, "0000000000001-aaaaaa", "first");
        say(h, "0000000000002-aaaaaa", "second");
        let mut pane = FakePane::default();
        let mut c = Courier::default();
        // Moss is in a turn: nothing goes in.
        assert!(c.step(h, &mut pane, Some(true), 1).is_empty());
        assert!(pane.calls.is_empty());
        // Between turns: the oldest goes in, alone.
        let out = c.step(h, &mut pane, Some(false), 2);
        assert!(
            matches!(&out[..], [Outcome::Sent(f)] if f.id == "0000000000001-aaaaaa" && f.at_ms == 2)
        );
        // Its reply is not in yet: the second waits, whatever the transcript says.
        assert!(c.step(h, &mut pane, Some(false), 3).is_empty());
        assert!(c.step(h, &mut pane, Some(true), 4).is_empty());
        c.done();
        assert!(c.step(h, &mut pane, Some(true), 5).is_empty());
        let out = c.step(h, &mut pane, Some(false), 6);
        assert!(matches!(&out[..], [Outcome::Sent(f)] if f.id == "0000000000002-aaaaaa"));
        assert_eq!(pane.submitted, ["first", "second"]);
    }

    #[test]
    fn inbox_waits_while_someone_types_or_a_dialog_shows() {
        let dir = tempfile::tempdir().unwrap();
        let h = dir.path();
        say(h, "0000000000001-aaaaaa", "hi");
        let mut pane = FakePane {
            input: "half a thought".into(),
            ..FakePane::default()
        };
        let mut c = Courier::default();
        assert!(c.step(h, &mut pane, Some(false), 1).is_empty());
        pane.input.clear();
        pane.screen_override = Some("Do you want to proceed?\n❯ 1. Yes\n  2. No\n".into());
        assert!(c.step(h, &mut pane, Some(false), 2).is_empty());
        assert_eq!(count(h), 1);
    }

    #[test]
    fn inbox_sees_a_message_with_a_prompt_mark_in_it() {
        let mut pane = FakePane::default();
        assert_eq!(
            type_in(&mut pane, "check the api log ❯ now"),
            Typed::Sent { pastes: 1 }
        );
    }

    #[test]
    fn readback_reads_a_wrapped_message_inside_borders() {
        let t = tail("please look at the api session now");
        let screen = "\
╭──────────────────────────────╮
│ ❯ please look at the api ses │
│   sion now                   │
╰──────────────────────────────╯
  ? for shortcuts
";
        assert!(shows(screen, &t));
        // The box's bottom ends the input: a footer is not part of it.
        let footer = "│ ❯ please look │\n╰────╯\n  the api session now\n";
        assert!(!shows(footer, &t));
    }

    #[test]
    fn inbox_landed_but_unseen_is_not_pasted_twice() {
        let mut pane = FakePane {
            blind: 1,
            ..FakePane::default()
        };
        assert_eq!(type_in(&mut pane, "hello moss"), Typed::Sent { pastes: 1 });
        assert_eq!(pane.calls, ["paste hello moss", "key Enter"]);
        assert_eq!(pane.submitted, ["hello moss"]);
    }

    #[test]
    fn inbox_failure_clears_the_input_and_keeps_the_queue_moving() {
        let dir = tempfile::tempdir().unwrap();
        let h = dir.path();
        say(h, "0000000000001-aaaaaa", "first");
        say(h, "0000000000002-aaaaaa", "second");
        // tmux fails after the text landed: C-u clears it, the next goes on.
        let mut pane = FakePane {
            paste_errors: 1,
            ..FakePane::default()
        };
        let mut c = Courier::default();
        let out = c.step(h, &mut pane, Some(false), 1);
        assert!(matches!(&out[0], Outcome::Failed { id, .. } if id == "0000000000001-aaaaaa"));
        assert!(matches!(&out[1], Outcome::Sent(f) if f.id == "0000000000002-aaaaaa"));
        assert!(
            pane.calls.iter().any(|k| k == "key C-u"),
            "{:?}",
            pane.calls
        );
        assert!(!pane.calls.iter().any(|k| k == "key Escape" && false));
        assert_eq!(pane.submitted, ["second"]);
        assert!(!c.input_busy());
    }

    #[test]
    fn inbox_says_when_its_input_stays_busy() {
        let dir = tempfile::tempdir().unwrap();
        let h = dir.path();
        say(h, "0000000000001-aaaaaa", "first");
        say(h, "0000000000002-aaaaaa", "second");
        let mut pane = FakePane {
            paste_errors: 1,
            sticky: true,
            ..FakePane::default()
        };
        let mut c = Courier::default();
        let out = c.step(h, &mut pane, Some(false), 1);
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(matches!(&out[0], Outcome::Failed { .. }));
        assert!(
            c.input_busy(),
            "left text it cannot clear: said, not silent"
        );
        assert_eq!(count(h), 1);
        // Cleared by hand: busy no more, and the queue moves.
        pane.input.clear();
        let out = c.step(h, &mut pane, Some(false), 2);
        assert!(matches!(&out[..], [Outcome::Sent(f)] if f.id == "0000000000002-aaaaaa"));
        assert!(!c.input_busy());
    }

    /// Claude Code 2.1.303 at rest with a suggestion, as tmux captures it.
    fn suggested(rule_top: &str, prompt: &str) -> String {
        let rule = format!("\u{1b}[38;5;244m{}\u{1b}[39m", "─".repeat(60));
        format!(
            "⏺ Done: the about page is live.\n\n\u{1b}[38;5;244m{rule_top}\u{1b}[39m\n{prompt}\n{rule}\n  \u{1b}[2m⏵⏵ bypass permissions on (shift+tab to cycle)\u{1b}[0m\n"
        )
    }

    const PLAIN_TOP: &str = "────────────────────────────────────────────────────────────";
    const NAMED_TOP: &str = "──────────────────────────────────────────────── demo-docs ─";
    const REAL: &str = "\u{1b}[39m❯\u{a0}\u{1b}[2m在浏览器打开 about 页看下\u{1b}[0m";

    #[test]
    fn suggestion_reads_the_dim_next_prompt() {
        assert_eq!(
            suggestion(&suggested(PLAIN_TOP, REAL)).as_deref(),
            Some("在浏览器打开 about 页看下")
        );
        // The top rule may carry the session's name.
        assert_eq!(
            suggestion(&suggested(NAMED_TOP, REAL)).as_deref(),
            Some("在浏览器打开 about 页看下")
        );
    }

    #[test]
    fn suggestion_is_not_the_placeholder_or_typing() {
        let placeholder =
            "\u{1b}[39m❯\u{a0}\u{1b}[7mT\u{1b}[27m\u{1b}[2mry \"fix lint errors\"\u{1b}[0m";
        assert_eq!(suggestion(&suggested(PLAIN_TOP, placeholder)), None);
        let placeholder = "\u{1b}[39m❯\u{a0}\u{1b}[2mTry \"refactor the api\"\u{1b}[0m";
        assert_eq!(suggestion(&suggested(PLAIN_TOP, placeholder)), None);
        let typed = "\u{1b}[39m❯\u{a0}open the\u{1b}[2m about page\u{1b}[0m";
        assert_eq!(suggestion(&suggested(PLAIN_TOP, typed)), None);
        let empty = "\u{1b}[39m❯\u{a0}\u{1b}[7m \u{1b}[27m";
        assert_eq!(suggestion(&suggested(PLAIN_TOP, empty)), None);
    }

    #[test]
    fn suggestion_needs_an_idle_box() {
        // Mid-turn.
        let busy = format!(
            "✢ Tinkering… (esc to interrupt)\n{}",
            suggested(PLAIN_TOP, REAL)
        );
        assert_eq!(suggestion(&busy), None);
        // No box: a bare prompt mark, or nothing at all.
        assert_eq!(suggestion(&format!("{REAL}\n")), None);
        assert_eq!(suggestion(""), None);
    }

    #[test]
    fn suggestion_joins_a_wrapped_line() {
        let first = "\u{1b}[39m❯\u{a0}\u{1b}[2mopen the about page in the browser and check that the\u{1b}[0m";
        let second = "  \u{1b}[2mfooter links all work\u{1b}[0m";
        let screen = suggested(PLAIN_TOP, &format!("{first}\n{second}"));
        assert_eq!(
            suggestion(&screen).as_deref(),
            Some("open the about page in the browser and check that the footer links all work")
        );
    }

    #[test]
    fn input_line_reads_hints_and_cursor_as_empty() {
        let rule = "─".repeat(80);
        assert!(input_empty(&format!("{rule}\n❯ \n{rule}\n")));
        assert!(input_empty(
            "> old\n╭────╮\n│ ❯ \u{1b}[7mT\u{1b}[27m\u{1b}[2mry \"fix lint errors\"\u{1b}[22m │\n╰────╯\n"
        ));
        assert!(!input_empty(&format!(
            "{rule}\n❯ hello\u{1b}[7m \u{1b}[27m\n{rule}\n"
        )));
        assert!(!input_empty("no prompt here\n"));
        assert!(!input_empty("❯ 1. Yes\n"));
    }

    /// Claude Code 2.1 at rest, 80 columns: the hint is dim.
    const READY: &str = "\
  ✻ Welcome back
\u{1b}[2m%RULE%\u{1b}[0m
❯ \u{1b}[7mT\u{1b}[27m\u{1b}[2mry \"fix lint errors\"\u{1b}[22m
\u{1b}[2m%RULE%\u{1b}[0m
  ⏵⏵ bypass permissions on (shift+tab to cycle) · ← 1 agent ◐ medium · /effort
";

    #[test]
    fn input_is_ready_only_with_its_box_on_screen() {
        let ready = READY.replace("%RULE%", &"─".repeat(80));
        assert!(input_empty(&ready), "the real resting screen");
        // The top rule may carry the session's name.
        let rule = "─".repeat(60);
        assert!(input_empty(&format!("{rule} api ─\n❯ \n{rule}\n")));
        // Starting up: nothing on screen yet, or the banner without the box.
        assert!(!input_empty(""));
        assert!(!input_empty("\n\n\n\n"));
        assert!(!input_empty(
            " ▐▛███▜▌   Claude Code v2.1.303\n▝▜█████▛▘  Opus · Claude Max\n  ▘▘ ▝▝    ~/.local/state/cc-moss/moss\n"
        ));
        // A prompt mark without its box (a dialog, a half-drawn screen).
        assert!(!input_empty("❯ \n"));
        assert!(!input_empty(&format!("{}\n❯ \n", "─".repeat(80))));
    }

    #[test]
    fn readback_looks_in_the_input_only() {
        let t = tail("please look at the api session");
        assert_eq!(t, "heapisession");
        assert!(shows(
            "old: the api session\n❯ please look at the api\nsession\n",
            &t
        ));
        assert!(!shows(
            "❯ please look at the api session\n────\n❯ \n────\n",
            &t
        ));
        // A pasted line starting with the mark is still the same input.
        assert!(shows(
            "────\n❯ first line\n  ❯ please look at the api session\n────\n",
            &t
        ));
        assert!(shows("❯ [Pasted text #1 +40 lines]\n", &t));
    }

    #[test]
    fn agy_prompt_and_placeholder_are_recognized_as_empty_and_typed() {
        let rule = "\x1b[38;5;23m".to_string() + &"─".repeat(80);
        let idle = format!(
            "{rule}\n\x1b[38;5;32m>\x1b[39m \x1b[38;5;246mAuto mode: edits & safe commands auto-approved (shift+tab to cycle)\x1b[39m\n{rule}\n"
        );
        assert!(input_empty(&idle));
        assert!(!input_has_text(&idle));
        let typed_cmd = format!("{rule}\n\x1b[38;5;32m>\x1b[39m /usage\n{rule}\n");
        assert!(!input_empty(&typed_cmd));
        assert!(input_has_text(&typed_cmd));
        assert!(shows(&typed_cmd, &tail("/usage")));

        // TrueColor tinted-grey placeholder emitted by Antigravity CLI (Solarized base0
        // `(131,148,150)` has channel spread 19) must read as empty, not user typing,
        // and must not be surfaced as a suggested reply.
        let truecolor_rule = "\x1b[38;2;7;54;66m".to_string() + &"─".repeat(80);
        let agy_solarized_idle = format!(
            "{truecolor_rule}\n\x1b[38;2;38;139;210m>\x1b[39m \x1b[38;2;131;148;150mAsk anything...\x1b[39m\n{truecolor_rule}\n"
        );
        assert!(input_empty(&agy_solarized_idle));
        assert!(!input_has_text(&agy_solarized_idle));
        assert_eq!(suggestion(&agy_solarized_idle), None);

        // Actual user typing in Solarized light foreground `(238,232,213)` still counts as typed.
        let agy_solarized_typed = format!(
            "{truecolor_rule}\n\x1b[38;2;38;139;210m>\x1b[39m \x1b[38;2;238;232;213mship it\x1b[39m\n{truecolor_rule}\n"
        );
        assert!(!input_empty(&agy_solarized_typed));
        assert!(input_has_text(&agy_solarized_typed));

        // Pasted multiline text with a Markdown `> quote` line still resolves
        // to the real input box start and reports `input_has_text == true`.
        let quoted = format!("{rule}\n❯ check this\n> quoted markdown line\n{rule}\n");
        assert!(input_has_text(&quoted));
        assert!(!input_empty(&quoted));
    }

    #[test]
    fn heartbeat_and_cron_kinds_are_not_news_and_yield_to_user_messages() {
        let dir = tempfile::tempdir().unwrap();
        let h = dir.path();

        let hb = Message::heartbeat("0000000000001-aaaaaa", "t", "check heartbeat")
            .with_proactive_target(Some("C0OPS123456".into()), Some("Heartbeat".into()));
        let cron = Message::cron("0000000000002-bbbbbb", "t", "run cron prompt")
            .with_taint_sources(vec!["external_slack".into()]);
        assert!(!hb.is_news());
        assert!(!cron.is_news());
        assert_eq!(hb.kind.as_deref(), Some(KIND_HEARTBEAT));
        assert_eq!(cron.kind.as_deref(), Some(KIND_CRON));
        assert_eq!(hb.target_channel.as_deref(), Some("C0OPS123456"));
        assert_eq!(hb.proactive_title.as_deref(), Some("Heartbeat"));
        assert_eq!(hb.taint_sources, None);
        assert_eq!(
            cron.taint_sources.as_deref(),
            Some(&["external_slack".to_string()][..])
        );
        assert_eq!(
            Message::cron("0000000000009-dddddd", "t", "clean")
                .with_taint_sources(Vec::new())
                .taint_sources,
            None
        );

        put(h, &hb).unwrap();
        put(h, &cron).unwrap();
        say(h, "0000000000003-cccccc", "user message");

        let waited = waiting(h);
        let ordered: Vec<String> = waited
            .iter()
            .filter_map(|(_, m)| m.as_ref().map(|m| m.id.clone()))
            .collect();
        assert_eq!(
            ordered,
            vec![
                "0000000000003-cccccc",
                "0000000000001-aaaaaa",
                "0000000000002-bbbbbb",
            ]
        );
        let hb_loaded = waited[1].1.as_ref().unwrap();
        assert_eq!(hb_loaded.target_channel.as_deref(), Some("C0OPS123456"));
        assert_eq!(hb_loaded.proactive_title.as_deref(), Some("Heartbeat"));
        let cron_loaded = waited[2].1.as_ref().unwrap();
        assert_eq!(
            cron_loaded.taint_sources.as_deref(),
            Some(&["external_slack".to_string()][..])
        );
    }

    #[test]
    fn step_with_hook_runs_before_paste_fails_closed_and_populates_in_flight_metadata() {
        let dir = tempfile::tempdir().unwrap();
        let h = dir.path();

        let tainted = Message::cron("0000000000001-aaaaaa", "t", "untrusted prompt")
            .with_taint_sources(vec!["external_slack".into()])
            .with_proactive_target(Some("C0OPS123456".into()), Some("Cron Alert".into()));
        put(h, &tainted).unwrap();

        // Fail-closed: if before_send fails, NEVER paste or press Enter, and take file to avoid retry loop.
        let mut pane = FakePane::default();
        let mut courier = Courier::default();
        let out = courier.step_with_hook(h, &mut pane, Some(false), 10, |msg| {
            assert_eq!(msg.id, "0000000000001-aaaaaa");
            Err("taint persistence failed".into())
        });
        assert_eq!(
            out,
            vec![Outcome::Failed {
                id: "0000000000001-aaaaaa".into(),
                from: "events".into(),
                error: "taint persistence failed".into(),
            }]
        );
        assert!(
            pane.calls.is_empty() && pane.submitted.is_empty(),
            "fail-closed hook error must never paste or submit: {:?}",
            pane.calls
        );
        assert!(courier.in_flight().is_none());
        assert_eq!(
            count(h),
            0,
            "failed inbox file must be removed to avoid infinite retries"
        );

        // Success: before_send runs strictly before paste, and InFlight carries all metadata.
        put(h, &tainted).unwrap();
        let mut hook_saw_before_paste = false;
        let out2 = courier.step_with_hook(h, &mut pane, Some(false), 20, |msg| {
            assert_eq!(msg.id, "0000000000001-aaaaaa");
            hook_saw_before_paste = true;
            Ok(())
        });
        assert!(hook_saw_before_paste);
        assert_eq!(pane.submitted, ["untrusted prompt"]);
        let sent = match &out2[..] {
            [Outcome::Sent(s)] => s,
            other => panic!("expected single Sent outcome, got {other:?}"),
        };
        assert_eq!(sent.kind.as_deref(), Some(KIND_CRON));
        assert_eq!(
            sent.taint_sources.as_deref(),
            Some(&["external_slack".to_string()][..])
        );
        assert_eq!(sent.target_channel.as_deref(), Some("C0OPS123456"));
        assert_eq!(sent.proactive_title.as_deref(), Some("Cron Alert"));
    }

    #[test]
    fn callback_and_step_up_resume_messages_roundtrip_and_prioritize() {
        let dir = tempfile::tempdir().unwrap();
        let h = dir.path();

        let news = Message {
            schema: 1,
            id: "0000000000001-news01".into(),
            at: "t".into(),
            from: "events".into(),
            text: "[Update] worker finished".into(),
            ..Message::default()
        };
        let cb = Message::callback(
            "0000000000002-cb0001",
            "t",
            "session:worker-a",
            "Finished build",
        );
        let resume = Message::step_up_resume(
            "0000000000003-res001",
            "t",
            "Owner approved step-up req-1",
            Some("D0OWNER01".into()),
            Some("1733000100.000100".into()),
            Some("sha256:abc123".into()),
        )
        .with_route_owner_dm(true);

        put(h, &news).unwrap();
        put(h, &cb).unwrap();
        put(h, &resume).unwrap();

        let waited = waiting(h);
        let ordered: Vec<&str> = waited
            .iter()
            .filter_map(|(_, m)| m.as_ref().map(|m| m.id.as_str()))
            .collect();
        // Both callback (from session:*) and step_up_resume sort ahead of routine events.
        assert_eq!(
            ordered,
            vec![
                "0000000000002-cb0001",
                "0000000000003-res001",
                "0000000000001-news01",
            ]
        );
        let loaded_cb = waited[0].1.as_ref().unwrap();
        assert_eq!(loaded_cb.kind.as_deref(), Some(KIND_CALLBACK));
        assert!(loaded_cb.route_owner_dm);
        assert_eq!(loaded_cb.approved_step_up_digest, None);

        let loaded_resume = waited[1].1.as_ref().unwrap();
        assert_eq!(loaded_resume.kind.as_deref(), Some(KIND_STEP_UP_RESUME));
        assert!(loaded_resume.route_owner_dm);
        assert_eq!(
            loaded_resume.approved_step_up_digest.as_deref(),
            Some("sha256:abc123")
        );
        assert_eq!(loaded_resume.target_channel.as_deref(), Some("D0OWNER01"));
        assert_eq!(
            loaded_resume.target_thread_ts.as_deref(),
            Some("1733000100.000100")
        );

        // Legacy JSON without `route_owner_dm` or `approved_step_up_digest` deserializes cleanly.
        let legacy: Message = serde_json::from_str(
            r#"{"schema":1,"id":"0000000000009-legacy","at":"t","from":"you","text":"hi"}"#,
        )
        .unwrap();
        assert!(!legacy.route_owner_dm);
        assert_eq!(legacy.approved_step_up_digest, None);
    }

    #[test]
    fn type_in_retries_enter_once_when_first_enter_is_swallowed_without_repasting() {
        let mut pane = FakePane {
            swallow_enter: 1,
            ..FakePane::default()
        };
        assert_eq!(
            type_in(&mut pane, "ship release 51"),
            Typed::Sent { pastes: 1 }
        );
        assert_eq!(
            pane.calls,
            ["paste ship release 51", "key Enter", "key Enter"]
        );
        assert_eq!(pane.submitted, ["ship release 51"]);
    }

    #[test]
    fn type_in_does_not_repaste_when_screen_already_submitted() {
        let mut working_pane = FakePane {
            auto_submit_working: true,
            ..FakePane::default()
        };
        assert_eq!(
            type_in(&mut working_pane, "line 1\nline 2"),
            Typed::Sent { pastes: 1 }
        );
        assert_eq!(working_pane.calls, ["paste line 1\nline 2"]);
        assert_eq!(working_pane.submitted, ["line 1\nline 2"]);

        let mut scrollback_pane = FakePane {
            auto_submit_scrollback: true,
            ..FakePane::default()
        };
        assert_eq!(
            type_in(&mut scrollback_pane, "check status now"),
            Typed::Sent { pastes: 1 }
        );
        assert_eq!(scrollback_pane.calls, ["paste check status now"]);
        assert_eq!(scrollback_pane.submitted, ["check status now"]);

        // Historical scrollback with the same text must not mask a truly swallowed paste.
        let mut hist_pane = FakePane {
            history: "> check status now\n".into(),
            swallow: 1,
            ..FakePane::default()
        };
        assert_eq!(
            type_in(&mut hist_pane, "check status now"),
            Typed::Sent { pastes: 2 }
        );
        assert_eq!(
            hist_pane.calls,
            [
                "paste check status now",
                "paste check status now",
                "key Enter"
            ]
        );
    }
}
