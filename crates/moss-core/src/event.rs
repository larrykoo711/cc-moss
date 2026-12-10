//! Agent-neutral session events.

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartSource {
    Startup,
    Resume,
    Clear,
    Compact,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EndReason {
    /// The user ended the session on purpose (`/exit`, logout).
    Closed(String),
    /// `/clear`: a new session id follows in the same process.
    Clear,
    /// Anything else: signals, crashes, unknown reasons.
    Abnormal(String),
}

impl EndReason {
    /// Map Claude Code's `SessionEnd.reason`. Only reasons the user chose count
    /// as closed; everything else, including values we have never seen, is
    /// treated as an interruption so the session stays recoverable.
    pub fn parse(raw: &str) -> Self {
        match raw {
            // `resume`: the user switched this process to another conversation (F11).
            "prompt_input_exit" | "logout" | "resume" => EndReason::Closed(raw.to_string()),
            "clear" => EndReason::Clear,
            other => EndReason::Abnormal(other.to_string()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Start {
        source: StartSource,
        session_id: String,
        cwd: String,
        title: Option<String>,
        transcript_path: Option<String>,
    },
    Prompt {
        session_id: String,
        title: Option<String>,
        /// What the user typed (UserPromptSubmit's `prompt`).
        prompt: Option<String>,
    },
    Stop {
        session_id: String,
    },
    End {
        session_id: String,
        reason: EndReason,
    },
    /// The session waits for the user: a permission prompt, a question, input.
    Attention {
        session_id: String,
        reason: AttentionReason,
        /// The agent's own words for it, if any.
        message: Option<String>,
    },
    /// A tool finished: whatever the session waited on was answered.
    ToolDone {
        session_id: String,
    },
}

impl Event {
    /// The session the event is about.
    pub fn session_id(&self) -> &str {
        match self {
            Event::Start { session_id, .. }
            | Event::Prompt { session_id, .. }
            | Event::Stop { session_id }
            | Event::End { session_id, .. }
            | Event::Attention { session_id, .. }
            | Event::ToolDone { session_id } => session_id,
        }
    }
}

/// Why a session waits for the user. Stored as `slots.attention` and shown
/// as `ls --json`'s `attention`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttentionReason {
    Permission,
    Question,
    Input,
}

impl AttentionReason {
    pub fn as_str(self) -> &'static str {
        match self {
            AttentionReason::Permission => "permission",
            AttentionReason::Question => "question",
            AttentionReason::Input => "input",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "permission" => Some(AttentionReason::Permission),
            "question" => Some(AttentionReason::Question),
            "input" => Some(AttentionReason::Input),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TmuxLoc {
    pub socket: String,
    pub session_id: Option<String>,
    pub session_name: Option<String>,
    pub pane_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Context {
    pub pid: Option<u32>,
    pub pid_start: Option<String>,
    pub tmux: Option<TmuxLoc>,
    /// Whitelisted command-line flags, captured on SessionStart only.
    pub launch_args: Option<Vec<String>>,
    /// The provider a session starts with, captured on a fresh SessionStart
    /// and written in the same transaction that records the session running:
    /// a restart or restore never sees it running with no config source yet.
    pub provider: Option<StartedProvider>,
    pub now_ms: i64,
}

/// What a session's provider looked like when it started (JSON, as stored).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartedProvider {
    pub started: String,
    pub seen_keys: String,
}

/// Environment variable carrying the slot ULID injected by `new` / `restore` / `restart`.
pub const SLOT_ID_ENV: &str = "CC_MOSS_SLOT_ID";
/// Environment variable carrying the display session name injected by `new` / `restore` / `restart`.
pub const SESSION_NAME_ENV: &str = "CC_MOSS_SESSION_NAME";
/// Environment variable carrying the expected session ID paired with [`SLOT_ID_ENV`]
/// so subshells or subagents cannot hijack a parent slot.
pub const SESSION_ID_ENV: &str = "CC_MOSS_SESSION_ID";

/// Caller-provided slot ID hint captured from the process environment on `SessionStart`.
///
/// Only adopted by [`crate::registry::Registry`] when `expected_session_id` strictly
/// matches the event's `session_id`, `slot_id` is a canonical 26-character ULID, and
/// no row with that `slot_id` exists yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlotHint {
    pub slot_id: String,
    pub expected_session_id: String,
}
