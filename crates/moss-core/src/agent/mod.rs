//! Agent adapters turn an agent's hook payloads into neutral events.

pub mod agy;
pub mod claude;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::event::Event;

/// Which AI coding agent a session runs.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AgentKind {
    #[default]
    Claude,
    Agy,
}

impl AgentKind {
    pub const ALL: [AgentKind; 2] = [AgentKind::Claude, AgentKind::Agy];

    pub fn as_str(self) -> &'static str {
        match self {
            AgentKind::Claude => "claude",
            AgentKind::Agy => "agy",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "claude" => Some(AgentKind::Claude),
            "agy" => Some(AgentKind::Agy),
            _ => None,
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            AgentKind::Claude => "Claude Code",
            AgentKind::Agy => "Antigravity",
        }
    }

    pub fn short_name(self) -> &'static str {
        match self {
            AgentKind::Claude => "Claude",
            AgentKind::Agy => "AGY",
        }
    }
}

impl std::fmt::Display for AgentKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The hook entry points cc-moss registers with an agent.
/// These strings are a protocol literal: `cc-moss setup` writes them into the
/// agent's settings (see T1.2) and `cc-moss hook <event>` parses them back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookKind {
    SessionStart,
    UserPromptSubmit,
    PreInvocation,
    PostInvocation,
    Stop,
    SessionEnd,
    Notification,
    PostToolUse,
    /// Before AskUserQuestion / ask_question: notes the question, never waits.
    PreToolUse,
    /// A session waits on a question or a permission: the one hook that
    /// may wait for an answer from outside (T1.3).
    PermissionRequest,
}

impl HookKind {
    /// Hooks registered in Claude Code's `settings.json`.
    pub const CLAUDE: [HookKind; 8] = [
        HookKind::SessionStart,
        HookKind::UserPromptSubmit,
        HookKind::Stop,
        HookKind::SessionEnd,
        HookKind::Notification,
        HookKind::PostToolUse,
        HookKind::PreToolUse,
        HookKind::PermissionRequest,
    ];

    /// Hooks registered in Antigravity CLI's `hooks.json`.
    pub const AGY: [HookKind; 6] = [
        HookKind::SessionStart,
        HookKind::PreInvocation,
        HookKind::PostInvocation,
        HookKind::PreToolUse,
        HookKind::PostToolUse,
        HookKind::Stop,
    ];

    /// Every hook kind across all supported agents.
    pub const ALL: [HookKind; 10] = [
        HookKind::SessionStart,
        HookKind::UserPromptSubmit,
        HookKind::PreInvocation,
        HookKind::PostInvocation,
        HookKind::Stop,
        HookKind::SessionEnd,
        HookKind::Notification,
        HookKind::PostToolUse,
        HookKind::PreToolUse,
        HookKind::PermissionRequest,
    ];

    pub fn cli_name(self) -> &'static str {
        match self {
            HookKind::SessionStart => "session-start",
            HookKind::UserPromptSubmit => "user-prompt-submit",
            HookKind::PreInvocation => "pre-invocation",
            HookKind::PostInvocation => "post-invocation",
            HookKind::Stop => "stop",
            HookKind::SessionEnd => "session-end",
            HookKind::Notification => "notification",
            HookKind::PostToolUse => "post-tool-use",
            HookKind::PreToolUse => "pre-tool-use",
            HookKind::PermissionRequest => "permission-request",
        }
    }

    pub fn from_cli_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.cli_name() == name)
    }
}

pub trait Agent {
    /// Stable identifier stored in the registry, e.g. `"claude"`.
    fn name(&self) -> &'static str;

    /// Parse one hook payload (the JSON the agent writes to the hook's stdin).
    /// `None` when the payload is something cc-moss deliberately ignores.
    fn parse_hook(&self, kind: HookKind, payload: &str) -> Result<Option<Event>>;
}
