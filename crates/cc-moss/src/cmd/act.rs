//! Moss's hands (T2.4): `cc-moss moss act <action> …` leaves a request in
//! `<home>/actions/<id>.json`; the daemon checks it, carries it out (Moss's
//! sandbox cannot reach tmux or the user's sessions), writes the result next
//! to it and a line to `<state>/audit.jsonl`. `--wait` reads the result.
//!
//! Actions that lose nothing run at once: `setup-fix`, `sync-name`, `name`,
//! `forget-gone`, `archive`, `archive-idle` (archiving can be undone). Those
//! that start or end work or forget a session the user may want (`restore`,
//! `forget`, `end`, and `purge`, `purge-archived`, which delete archived
//! sessions and put their transcripts in the Trash) need `--because <id>`: the user's
//! tap, under ten minutes old, on the yes button cc-moss put under the Moss
//! message that proposed exactly that (`[[confirm:]]`). Moss cannot write the
//! conversation file, so it cannot make one up, and it never words the button.
//! Nothing is ever done to Moss itself.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use moss_core::agent::AgentKind;
use moss_core::config::{Config, MossMode};
use moss_core::host::{
    AnyHostBackend, BackendKind, HostBackend, HostCaptureOptions, HostHandle, SendTextMode,
    SendTextOptions,
};
use moss_core::moss::act::{audit_path, dir, result_path, Outcome, Request};
use moss_core::moss::chat::{self, Line};
use moss_core::moss::dir::Dir;
use moss_core::moss::grants::{GrantCapability, GrantDecision, GrantStore};
use moss_core::moss::inbox::{self, Pane, Typed};
use moss_core::moss::orchestrator::{self, DelegatedTask, DelegationRegistry};
use moss_core::proactive::{
    enqueue_notice, new_notice_id, ProactiveNotice, ProactiveNoticeKind, PROACTIVE_NOTICE_SCHEMA,
};
use moss_core::registry::Registry;
use moss_core::slack::step_up::{self, StepUpActionKind, StepUpStore};
use moss_core::slot::{now_ms, rfc3339, Notes, Slot, Status};
use moss_core::tmux::{Socket, Tmux};
use moss_core::{moss, store_dir};

/// How old the user's go-ahead may be.
const CONSENT_MS: i64 = 10 * 60 * 1000;

/// How long `--wait` waits for the daemon.
const WAIT: Duration = Duration::from_secs(120);

/// Marker filename inside `<home>/actions/` while a `moss act` request is actively executing
/// in `Hands` (allowing `moss_talk` to extend long-turn timeouts while `act restart` runs).
pub(crate) const ACTION_RUNNING_MARKER: &str = ".running";

struct ActionRunningGuard {
    path: PathBuf,
}

impl ActionRunningGuard {
    fn start(home: &Path, id: &str) -> Self {
        let path = dir(home).join(ACTION_RUNNING_MARKER);
        let _ = std::fs::write(&path, format!("{id}\n"));
        Self { path }
    }
}

impl Drop for ActionRunningGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Maximum character length of a note set via `moss act note`.
const NOTE_MAX_CHARS: usize = 240;

/// Maximum character length of text sent via `moss act send`.
const SEND_MAX_CHARS: usize = 1000;

/// How an action is gated across Moss permission modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConsentTier {
    /// Safe read-only or reversible housekeeping: runs automatically in all modes.
    Never,
    /// Requires explicit user confirmation in Steward mode (T3.2 may relax in Host mode).
    StewardGated,
    /// Irreversible destructive action: always requires user confirmation in every mode.
    AlwaysGated,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    SetupFix,
    SyncNames,
    SyncName(String),
    Name(String, String),
    ForgetGone(String),
    Restore(String),
    Forget(String),
    End(String),
    Archive(String),
    ArchiveIdle,
    Purge(String),
    PurgeArchived,
    /// Sessions by what was said in them (F44); only with `[moss] search_history` on.
    Find(String),
    /// Sanitized read-only diagnosis of a session (T3.1).
    Inspect {
        session: String,
        lines: usize,
    },
    /// Take an archived session back into the active list.
    Unarchive(String),
    /// Update a session's free-form note (`slot.notes.note`).
    Note(String, String),
    /// Cancel a queued restart for a session.
    RestartCancel(String),
    /// Restart a running session in place (consent-gated in Steward mode).
    Restart(String),
    /// Move a session running outside tmux into tmux (consent-gated in Steward mode).
    Adopt(String),
    /// Send text into a running tmux session's pane (consent-gated in Steward mode).
    Send(String, String),
    /// Start a new detached session in a validated working directory (consent-gated in Steward mode).
    New {
        dir: String,
        agent: Option<AgentKind>,
        name: Option<String>,
    },
    /// Enroll a session into moss-team (StewardGated: auto-audited in Host mode).
    TeamEnroll {
        session: String,
        parent: Option<String>,
        role: Option<String>,
        group: Option<String>,
    },
    /// Move a session out of moss-team into the unmanaged/orphan pool.
    TeamUnenroll(String),
    /// Change an enrolled session's direct superior (`<slot>` or `moss`).
    TeamParent(String, String),
    /// Set or clear an enrolled session's organization role label.
    TeamRole(String, String),
    /// Set or clear an enrolled session's project/squad group label.
    TeamGroup(String, String),
    /// Create a symmetric lateral collaboration link between two sessions.
    TeamLink {
        session_a: String,
        session_b: String,
        note: Option<String>,
    },
    /// Remove any lateral collaboration link between two sessions.
    TeamUnlink(String, String),
    /// Atomically replace an existing session with a new one, inheriting cwd,
    /// org placement, peers, and direct subordinates.
    TeamHandoff {
        old: String,
        new_name: String,
        agent: Option<AgentKind>,
        dir: Option<String>,
        prompt: Option<String>,
        prompt_file: Option<String>,
        parent: Option<String>,
        role: Option<String>,
        group: Option<String>,
        no_copy_peers: bool,
        no_transfer_subordinates: bool,
        archive_old: bool,
        force_archive_old: bool,
        ready_timeout: Option<String>,
        safe: bool,
        bypass: bool,
    },
}

/// Expand leading `~` or `~/` against `$HOME`; otherwise return `dir` as-is.
pub fn expand_tilde(dir: &str) -> PathBuf {
    if let Some(rest) = dir.strip_prefix('~') {
        if rest.is_empty() || rest.starts_with('/') {
            if let Some(home) = std::env::var_os("HOME").filter(|h| !h.is_empty()) {
                return PathBuf::from(home).join(rest.trim_start_matches('/'));
            }
        }
    }
    PathBuf::from(dir)
}

/// Extract `--wait` and `--because <id>` from trailing `moss act` arguments
/// captured by clap's `trailing_var_arg`, leaving every action-specific flag
/// (`--parent`, `--role`, `--group`, `--note`, `--agent`, etc.) untouched in
/// exact order so free-text actions (`send`, `note`, `find`) are never hijacked.
pub fn extract_control_flags(
    action: &str,
    raw_args: Vec<String>,
    mut because: Option<String>,
    mut wait: bool,
) -> Result<(Vec<String>, Option<String>, bool)> {
    let keeps_double_dash = matches!(action, "new" | "send" | "restore");
    let mut out = Vec::with_capacity(raw_args.len());
    let mut i = 0;
    let mut after_double_dash = false;
    while i < raw_args.len() {
        let arg = &raw_args[i];
        i += 1;
        if after_double_dash {
            out.push(arg.clone());
            continue;
        }
        if arg == "--" {
            after_double_dash = true;
            if keeps_double_dash {
                out.push(arg.clone());
            }
            continue;
        }
        if arg == "--wait" {
            wait = true;
        } else if arg == "--because" {
            let val = raw_args
                .get(i)
                .ok_or_else(|| anyhow::anyhow!("--because requires a message id"))?;
            i += 1;
            because = Some(val.clone());
        } else if let Some(val) = arg.strip_prefix("--because=") {
            because = Some(val.to_string());
        } else {
            out.push(arg.clone());
        }
    }
    Ok((out, because, wait))
}

/// Optional Slack thread callback metadata attached to `moss act new|send|restore`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DelegationMeta {
    pub origin_channel: Option<String>,
    pub origin_thread: Option<String>,
    pub summary: Option<String>,
}

/// Extract optional `--origin-channel`, `--origin-thread`, and `--summary`
/// delegation flags for `new`, `send`, and `restore`, returning the remaining
/// action arguments and validated metadata.
fn extract_delegation_flags(
    action: &str,
    args: &[String],
) -> Result<(Vec<String>, DelegationMeta), String> {
    let supports_delegation = matches!(action, "new" | "send" | "restore");
    if !supports_delegation {
        if args.iter().any(|a| {
            a == "--origin-channel"
                || a.starts_with("--origin-channel=")
                || a == "--origin-thread"
                || a.starts_with("--origin-thread=")
                || a == "--summary"
                || a.starts_with("--summary=")
        }) {
            return Err(format!(
                "delegation flags (--origin-channel/--origin-thread/--summary) are only supported for new, send, and restore (not `{action}`)"
            ));
        }
        return Ok((args.to_vec(), DelegationMeta::default()));
    }
    let mut rest = Vec::with_capacity(args.len());
    let mut meta = DelegationMeta::default();
    let mut i = 0;
    let mut end_of_flags = false;
    while i < args.len() {
        let arg = &args[i];
        i += 1;
        if end_of_flags {
            rest.push(arg.clone());
            continue;
        }
        if arg == "--" {
            end_of_flags = true;
            continue;
        }
        if arg == "--origin-channel" {
            let val = args
                .get(i)
                .ok_or_else(|| format!("{action} --origin-channel requires a Slack channel ID"))?;
            i += 1;
            let trimmed = val.trim();
            orchestrator::validate_origin_channel(trimmed).map_err(|e| format!("{e:#}"))?;
            meta.origin_channel = Some(trimmed.to_string());
        } else if let Some(val) = arg.strip_prefix("--origin-channel=") {
            let trimmed = val.trim();
            orchestrator::validate_origin_channel(trimmed).map_err(|e| format!("{e:#}"))?;
            meta.origin_channel = Some(trimmed.to_string());
        } else if arg == "--origin-thread" {
            let val = args
                .get(i)
                .ok_or_else(|| format!("{action} --origin-thread requires a Slack thread ts"))?;
            i += 1;
            let trimmed = val.trim();
            orchestrator::validate_origin_thread_ts(trimmed).map_err(|e| format!("{e:#}"))?;
            meta.origin_thread = Some(trimmed.to_string());
        } else if let Some(val) = arg.strip_prefix("--origin-thread=") {
            let trimmed = val.trim();
            orchestrator::validate_origin_thread_ts(trimmed).map_err(|e| format!("{e:#}"))?;
            meta.origin_thread = Some(trimmed.to_string());
        } else if arg == "--summary" {
            let val = args
                .get(i)
                .ok_or_else(|| format!("{action} --summary requires a summary text"))?;
            i += 1;
            let clean = orchestrator::sanitize_summary(val);
            if clean.is_empty() {
                return Err(format!("{action} --summary must be non-empty"));
            }
            meta.summary = Some(clean);
        } else if let Some(val) = arg.strip_prefix("--summary=") {
            let clean = orchestrator::sanitize_summary(val);
            if clean.is_empty() {
                return Err(format!("{action} --summary must be non-empty"));
            }
            meta.summary = Some(clean);
        } else {
            rest.push(arg.clone());
        }
    }
    if (meta.origin_thread.is_some() || meta.summary.is_some()) && meta.origin_channel.is_none() {
        return Err(format!(
            "{action} --origin-thread and --summary require --origin-channel"
        ));
    }
    Ok((rest, meta))
}

impl Action {
    pub fn parse(action: &str, args: &[String]) -> Result<Action, String> {
        Self::parse_with_delegation(action, args).map(|(parsed, _)| parsed)
    }

    pub fn parse_with_delegation(
        action: &str,
        args: &[String],
    ) -> Result<(Action, DelegationMeta), String> {
        let (clean_args, delegation) = extract_delegation_flags(action, args)?;
        let args = clean_args.as_slice();
        let one = |make: fn(String) -> Action| match args {
            [s] => Ok(make(s.clone())),
            _ => Err(format!("{action} takes one session")),
        };
        let parsed = match action {
            "setup-fix" if args.is_empty() => Ok(Action::SetupFix),
            "setup-fix" => Err("setup-fix takes nothing".into()),
            "sync-names" if args.is_empty() => Ok(Action::SyncNames),
            "sync-names" => Err("sync-names takes nothing: it looks at every session".into()),
            "sync-name" => one(Action::SyncName),
            "forget-gone" => one(Action::ForgetGone),
            "restore" => one(Action::Restore),
            "forget" => one(Action::Forget),
            "end" => one(Action::End),
            "archive" => one(Action::Archive),
            "purge" => one(Action::Purge),
            "unarchive" => one(Action::Unarchive),
            "restart-cancel" => one(Action::RestartCancel),
            "restart" => one(Action::Restart),
            "adopt" => one(Action::Adopt),
            "archive-idle" if args.is_empty() => Ok(Action::ArchiveIdle),
            "archive-idle" => Err("archive-idle takes nothing: it looks at every session".into()),
            "purge-archived" if args.is_empty() => Ok(Action::PurgeArchived),
            "purge-archived" => Err(
                "purge-archived takes nothing: it covers the archived sessions the user agreed to"
                    .into(),
            ),
            "inspect" => parse_inspect(args),
            "note" => parse_note(args),
            "send" => parse_send(args),
            "new" => parse_new(args),
            "team-enroll" => parse_team_enroll(args),
            "team-unenroll" => one(Action::TeamUnenroll),
            "team-parent" => parse_team_parent(args),
            "team-role" => parse_team_role(args),
            "team-group" => parse_team_group(args),
            "team-link" => parse_team_link(args),
            "team-unlink" => match args {
                [a, b] => Ok(Action::TeamUnlink(a.clone(), b.clone())),
                _ => Err("team-unlink takes two sessions".into()),
            },
            "team-handoff" => parse_team_handoff(args),
            "find" => {
                let words = args.join(" ");
                let words = words.trim();
                if words.is_empty()
                    || words.chars().count() > 200
                    || words.chars().any(char::is_control)
                {
                    Err(
                        "find takes the words to look for, one line of at most 200 characters"
                            .into(),
                    )
                } else {
                    Ok(Action::Find(words.to_string()))
                }
            }
            "name" => match args {
                [s, given] => {
                    let name = given.trim();
                    if name.is_empty()
                        || name.chars().count() > 60
                        || name.chars().any(char::is_control)
                    {
                        Err("a name is one line of at most 60 characters".into())
                    } else if moss_core::naming::has_hidden_chars(given) {
                        Err("a name has no invisible characters (direction marks, \
                             zero-width spaces, line separators)"
                            .into())
                    } else {
                        Ok(Action::Name(s.clone(), name.to_string()))
                    }
                }
                _ => Err("name takes a session and a name".into()),
            },
            other => Err(format!("`{other}` is not an action Moss can take")),
        }?;
        Ok((parsed, delegation))
    }

    /// Consent tier for this action (Steward vs Host mode gating).
    pub fn consent_tier(&self) -> ConsentTier {
        match self {
            Action::SetupFix
            | Action::SyncNames
            | Action::SyncName(_)
            | Action::Name(..)
            | Action::ForgetGone(_)
            | Action::ArchiveIdle
            | Action::Find(_)
            | Action::Inspect { .. }
            | Action::Unarchive(_)
            | Action::Note(..)
            | Action::RestartCancel(_) => ConsentTier::Never,

            Action::Restore(_)
            | Action::Forget(_)
            | Action::End(_)
            | Action::Archive(_)
            | Action::Restart(_)
            | Action::Adopt(_)
            | Action::Send(..)
            | Action::New { .. }
            | Action::TeamEnroll { .. }
            | Action::TeamUnenroll(_)
            | Action::TeamParent(..)
            | Action::TeamRole(..)
            | Action::TeamGroup(..)
            | Action::TeamLink { .. }
            | Action::TeamUnlink(..)
            | Action::TeamHandoff { .. } => ConsentTier::StewardGated,

            Action::Purge(_) | Action::PurgeArchived => ConsentTier::AlwaysGated,
        }
    }

    /// Whether the user has to have said yes under `mode`.
    ///
    /// - `Steward`: both `StewardGated` and `AlwaysGated` require `--because`.
    /// - `Host` (Q1 = A): `Never` and `StewardGated` execute automatically (audited);
    ///   ONLY `AlwaysGated` (`purge`, `purge-archived`) still require `--because`.
    pub fn needs_consent_in(&self, mode: MossMode) -> bool {
        match (self.consent_tier(), mode) {
            (ConsentTier::Never, _) => false,
            (ConsentTier::StewardGated, MossMode::Steward) => true,
            (ConsentTier::StewardGated, MossMode::Host) => false,
            (ConsentTier::AlwaysGated, _) => true,
        }
    }

    /// Whether the user has to have said yes (Steward mode default).
    #[cfg(test)]
    pub fn needs_consent(&self) -> bool {
        self.needs_consent_in(MossMode::Steward)
    }

    /// Whether this action requires single-turn Step-Up approval whenever
    /// `OWNER_MAIN_PLANE` is tainted by untrusted content.
    ///
    /// Returns `true` for every `Action` variant (including `Note`,
    /// `ForgetGone`, `Unarchive`, `RestartCancel`, `SyncName`, `SyncNames`,
    /// `SetupFix`, `Find`, `Inspect`, `Name`, `ArchiveIdle`, and all
    /// `StewardGated` / `AlwaysGated` actions) so a tainted turn can NEVER read
    /// sensitive host/session state or mutate `registry.db` metadata without
    /// explicit Owner Step-Up approval.
    fn requires_step_up_when_tainted(&self) -> bool {
        let _ = self;
        true
    }

    /// Owner Decision D1: read-only `inspect`/`find` and internal `send` follow-ups
    /// are exempted from Step-Up ONLY when every taint source on the active turn is
    /// strictly a local enrolled subordinate delegation/callback (never external/Slack).
    /// Destructive, spawn, restart, adopt, config, and handoff actions stay strictly gated.
    fn is_exempt_for_enrolled_local_taint(&self) -> bool {
        matches!(
            self,
            Action::Inspect { .. } | Action::Find(_) | Action::Send(..)
        )
    }

    fn session(&self) -> Option<&str> {
        match self {
            Action::SetupFix
            | Action::SyncNames
            | Action::ArchiveIdle
            | Action::PurgeArchived
            | Action::Find(_)
            | Action::New { .. } => None,
            Action::Archive(s)
            | Action::Purge(s)
            | Action::SyncName(s)
            | Action::Name(s, _)
            | Action::ForgetGone(s)
            | Action::Restore(s)
            | Action::Forget(s)
            | Action::End(s)
            | Action::Inspect { session: s, .. }
            | Action::Unarchive(s)
            | Action::Note(s, _)
            | Action::RestartCancel(s)
            | Action::Restart(s)
            | Action::Adopt(s)
            | Action::Send(s, _)
            | Action::TeamEnroll { session: s, .. }
            | Action::TeamUnenroll(s)
            | Action::TeamParent(s, _)
            | Action::TeamRole(s, _)
            | Action::TeamGroup(s, _)
            | Action::TeamLink { session_a: s, .. }
            | Action::TeamUnlink(s, _)
            | Action::TeamHandoff { old: s, .. } => Some(s),
        }
    }
}

fn parse_inspect(args: &[String]) -> Result<Action, String> {
    let mut session: Option<String> = None;
    let mut lines = moss::inspect::DEFAULT_LINES;
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        i += 1;
        if arg == "--lines" {
            let val = args
                .get(i)
                .ok_or_else(|| "inspect --lines requires a number".to_string())?;
            i += 1;
            let n: usize = val
                .parse()
                .map_err(|_| "inspect --lines expects a positive integer".to_string())?;
            lines = moss::inspect::clamp_lines(n);
        } else if let Some(val) = arg.strip_prefix("--lines=") {
            let n: usize = val
                .parse()
                .map_err(|_| "inspect --lines expects a positive integer".to_string())?;
            lines = moss::inspect::clamp_lines(n);
        } else if arg.starts_with('-') {
            return Err(format!("unknown option `{arg}` for inspect"));
        } else if session.is_none() {
            session = Some(arg.clone());
        } else {
            return Err("inspect takes one session and optional --lines <N>".into());
        }
    }
    let session = session.ok_or_else(|| "inspect takes one session".to_string())?;
    Ok(Action::Inspect { session, lines })
}

fn parse_note(args: &[String]) -> Result<Action, String> {
    if args.len() < 2 {
        return Err("note takes a session and note text".into());
    }
    let session = args[0].clone();
    let raw = args[1..].join(" ");
    let text = raw.trim();
    if text.is_empty()
        || text.chars().count() > NOTE_MAX_CHARS
        || text.chars().any(char::is_control)
    {
        return Err(format!(
            "a note is one line of at most {NOTE_MAX_CHARS} characters without control characters"
        ));
    }
    Ok(Action::Note(session, text.to_string()))
}

fn parse_send(args: &[String]) -> Result<Action, String> {
    if args.len() < 2 {
        return Err("send takes a session and text to send".into());
    }
    let session = args[0].clone();
    let raw = args[1..].join(" ");
    if raw
        .chars()
        .any(|c| c.is_control() && c != '\n' && c != '\t')
    {
        return Err("send text cannot contain control characters (except newline and tab)".into());
    }
    let trimmed = raw.trim_end_matches('\n');
    if trimmed.trim().is_empty() || trimmed.chars().count() > SEND_MAX_CHARS {
        return Err(format!(
            "send text must be non-empty and at most {SEND_MAX_CHARS} characters"
        ));
    }
    Ok(Action::Send(session, trimmed.to_string()))
}

fn parse_new(args: &[String]) -> Result<Action, String> {
    let mut dir: Option<String> = None;
    let mut agent: Option<AgentKind> = None;
    let mut name: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        i += 1;
        if arg == "--agent" {
            let val = args
                .get(i)
                .ok_or_else(|| "new --agent requires `claude` or `agy`".to_string())?;
            i += 1;
            agent = Some(
                AgentKind::parse(val)
                    .ok_or_else(|| format!("unknown agent `{val}`; expected `claude` or `agy`"))?,
            );
        } else if let Some(val) = arg.strip_prefix("--agent=") {
            agent = Some(
                AgentKind::parse(val)
                    .ok_or_else(|| format!("unknown agent `{val}`; expected `claude` or `agy`"))?,
            );
        } else if arg == "--name" {
            let val = args
                .get(i)
                .ok_or_else(|| "new --name requires a name".to_string())?;
            i += 1;
            name = Some(validate_session_name(val)?);
        } else if let Some(val) = arg.strip_prefix("--name=") {
            name = Some(validate_session_name(val)?);
        } else if arg.starts_with('-') {
            return Err(format!("unknown option `{arg}` for new"));
        } else if dir.is_none() {
            let trimmed = arg.trim();
            if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
                return Err(
                    "new requires a valid working directory without control characters".into(),
                );
            }
            dir = Some(trimmed.to_string());
        } else {
            return Err("new takes a directory and optional --agent / --name".into());
        }
    }
    let dir = dir.ok_or_else(|| "new takes a working directory".to_string())?;
    Ok(Action::New { dir, agent, name })
}

fn parse_team_enroll(args: &[String]) -> Result<Action, String> {
    let mut session: Option<String> = None;
    let mut parent: Option<String> = None;
    let mut role: Option<String> = None;
    let mut group: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        i += 1;
        if arg == "--parent" {
            let val = args.get(i).ok_or_else(|| {
                "team-enroll --parent requires a parent session or `moss`".to_string()
            })?;
            i += 1;
            parent = Some(val.clone());
        } else if let Some(val) = arg.strip_prefix("--parent=") {
            parent = Some(val.to_string());
        } else if arg == "--role" {
            let val = args
                .get(i)
                .ok_or_else(|| "team-enroll --role requires a role label".to_string())?;
            i += 1;
            role = Some(val.clone());
        } else if let Some(val) = arg.strip_prefix("--role=") {
            role = Some(val.to_string());
        } else if arg == "--group" {
            let val = args
                .get(i)
                .ok_or_else(|| "team-enroll --group requires a group label".to_string())?;
            i += 1;
            group = Some(val.clone());
        } else if let Some(val) = arg.strip_prefix("--group=") {
            group = Some(val.to_string());
        } else if arg.starts_with('-') {
            return Err(format!("unknown option `{arg}` for team-enroll"));
        } else if session.is_none() {
            session = Some(arg.clone());
        } else {
            return Err(
                "team-enroll takes one session and optional --parent / --role / --group".into(),
            );
        }
    }
    let session = session.ok_or_else(|| "team-enroll takes one session".to_string())?;
    Ok(Action::TeamEnroll {
        session,
        parent,
        role,
        group,
    })
}

fn parse_team_parent(args: &[String]) -> Result<Action, String> {
    let mut pos: Vec<String> = Vec::new();
    let mut parent: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        i += 1;
        if arg == "--parent" {
            let val = args.get(i).ok_or_else(|| {
                "team-parent --parent requires a parent session or `moss`".to_string()
            })?;
            i += 1;
            parent = Some(val.clone());
        } else if let Some(val) = arg.strip_prefix("--parent=") {
            parent = Some(val.to_string());
        } else if arg.starts_with('-') {
            return Err(format!("unknown option `{arg}` for team-parent"));
        } else {
            pos.push(arg.clone());
        }
    }
    match (pos.as_slice(), parent) {
        ([s], Some(p)) => Ok(Action::TeamParent(s.clone(), p)),
        ([s, p], None) => Ok(Action::TeamParent(s.clone(), p.clone())),
        _ => Err("team-parent takes a session and a parent (`moss` or session)".into()),
    }
}

fn parse_team_role(args: &[String]) -> Result<Action, String> {
    let mut pos: Vec<String> = Vec::new();
    let mut role: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        i += 1;
        if arg == "--role" {
            let val = args
                .get(i)
                .ok_or_else(|| "team-role --role requires a role label".to_string())?;
            i += 1;
            role = Some(val.clone());
        } else if let Some(val) = arg.strip_prefix("--role=") {
            role = Some(val.to_string());
        } else if arg.starts_with('-') {
            return Err(format!("unknown option `{arg}` for team-role"));
        } else {
            pos.push(arg.clone());
        }
    }
    match (pos.as_slice(), role) {
        ([s], Some(r)) => Ok(Action::TeamRole(s.clone(), r)),
        ([s], None) => Ok(Action::TeamRole(s.clone(), String::new())),
        ([s, r], None) => Ok(Action::TeamRole(s.clone(), r.clone())),
        _ => Err("team-role takes a session and a role label".into()),
    }
}

fn parse_team_group(args: &[String]) -> Result<Action, String> {
    let mut pos: Vec<String> = Vec::new();
    let mut group: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        i += 1;
        if arg == "--group" {
            let val = args
                .get(i)
                .ok_or_else(|| "team-group --group requires a group label".to_string())?;
            i += 1;
            group = Some(val.clone());
        } else if let Some(val) = arg.strip_prefix("--group=") {
            group = Some(val.to_string());
        } else if arg.starts_with('-') {
            return Err(format!("unknown option `{arg}` for team-group"));
        } else {
            pos.push(arg.clone());
        }
    }
    match (pos.as_slice(), group) {
        ([s], Some(g)) => Ok(Action::TeamGroup(s.clone(), g)),
        ([s], None) => Ok(Action::TeamGroup(s.clone(), String::new())),
        ([s, g], None) => Ok(Action::TeamGroup(s.clone(), g.clone())),
        _ => Err("team-group takes a session and a group label".into()),
    }
}

fn parse_team_link(args: &[String]) -> Result<Action, String> {
    let mut pos: Vec<String> = Vec::new();
    let mut note: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        i += 1;
        if arg == "--note" {
            let val = args
                .get(i)
                .ok_or_else(|| "team-link --note requires text".to_string())?;
            i += 1;
            note = Some(val.clone());
        } else if let Some(val) = arg.strip_prefix("--note=") {
            note = Some(val.to_string());
        } else if arg.starts_with('-') {
            return Err(format!("unknown option `{arg}` for team-link"));
        } else {
            pos.push(arg.clone());
        }
    }
    if pos.len() != 2 {
        return Err("team-link takes two sessions and optional --note <text>".into());
    }
    Ok(Action::TeamLink {
        session_a: pos[0].clone(),
        session_b: pos[1].clone(),
        note,
    })
}

fn parse_team_handoff(args: &[String]) -> Result<Action, String> {
    let mut pos: Vec<String> = Vec::new();
    let mut agent: Option<AgentKind> = None;
    let mut dir: Option<String> = None;
    let mut prompt: Option<String> = None;
    let mut prompt_file: Option<String> = None;
    let mut parent: Option<String> = None;
    let mut role: Option<String> = None;
    let mut group: Option<String> = None;
    let mut ready_timeout: Option<String> = None;
    let mut no_copy_peers = false;
    let mut no_transfer_subordinates = false;
    let mut archive_old = false;
    let mut force_archive_old = false;
    let mut safe = false;
    let mut bypass = false;
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        i += 1;
        let take_val = |flag: &str, idx: &mut usize| -> Result<String, String> {
            let v = args
                .get(*idx)
                .ok_or_else(|| format!("team-handoff {flag} requires a value"))?;
            *idx += 1;
            Ok(v.clone())
        };
        if arg == "--agent" || arg == "-a" {
            let val = take_val(arg, &mut i)?;
            agent = Some(parse_agent_kind(&val)?);
        } else if let Some(val) = arg.strip_prefix("--agent=") {
            agent = Some(parse_agent_kind(val)?);
        } else if arg == "--dir" || arg == "-C" {
            dir = Some(take_val(arg, &mut i)?);
        } else if let Some(val) = arg.strip_prefix("--dir=") {
            dir = Some(val.to_string());
        } else if arg == "--prompt" {
            prompt = Some(take_val(arg, &mut i)?);
        } else if let Some(val) = arg.strip_prefix("--prompt=") {
            prompt = Some(val.to_string());
        } else if arg == "--prompt-file" {
            prompt_file = Some(take_val(arg, &mut i)?);
        } else if let Some(val) = arg.strip_prefix("--prompt-file=") {
            prompt_file = Some(val.to_string());
        } else if arg == "--parent" {
            parent = Some(take_val(arg, &mut i)?);
        } else if let Some(val) = arg.strip_prefix("--parent=") {
            parent = Some(val.to_string());
        } else if arg == "--role" {
            role = Some(take_val(arg, &mut i)?);
        } else if let Some(val) = arg.strip_prefix("--role=") {
            role = Some(val.to_string());
        } else if arg == "--group" {
            group = Some(take_val(arg, &mut i)?);
        } else if let Some(val) = arg.strip_prefix("--group=") {
            group = Some(val.to_string());
        } else if arg == "--ready-timeout" {
            ready_timeout = Some(take_val(arg, &mut i)?);
        } else if let Some(val) = arg.strip_prefix("--ready-timeout=") {
            ready_timeout = Some(val.to_string());
        } else if arg == "--no-copy-peers" {
            no_copy_peers = true;
        } else if arg == "--no-transfer-subordinates" {
            no_transfer_subordinates = true;
        } else if arg == "--archive-old" {
            archive_old = true;
        } else if arg == "--force-archive-old" {
            force_archive_old = true;
        } else if arg == "--safe" {
            safe = true;
        } else if arg == "--bypass" {
            bypass = true;
        } else if arg.starts_with('-') {
            return Err(format!("unknown option `{arg}` for team-handoff"));
        } else {
            pos.push(arg.clone());
        }
    }
    if pos.len() != 2 {
        return Err("team-handoff takes `<old-session>` and `<new-name>`".into());
    }
    if safe && bypass {
        return Err("team-handoff cannot combine --safe and --bypass".into());
    }
    if prompt.is_some() && prompt_file.is_some() {
        return Err("team-handoff cannot combine --prompt and --prompt-file".into());
    }
    let new_name = pos[1].trim();
    if new_name.is_empty()
        || new_name.chars().count() > 60
        || new_name.chars().any(char::is_control)
    {
        return Err(
            "team-handoff `<new-name>` must be a single line of at most 60 characters".into(),
        );
    }
    if moss_core::naming::has_hidden_chars(new_name) {
        return Err("team-handoff `<new-name>` cannot contain invisible characters".into());
    }
    Ok(Action::TeamHandoff {
        old: pos[0].clone(),
        new_name: new_name.to_string(),
        agent,
        dir,
        prompt,
        prompt_file,
        parent,
        role,
        group,
        no_copy_peers,
        no_transfer_subordinates,
        archive_old,
        force_archive_old,
        ready_timeout,
        safe,
        bypass,
    })
}

fn parse_agent_kind(raw: &str) -> Result<AgentKind, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "claude" => Ok(AgentKind::Claude),
        "agy" => Ok(AgentKind::Agy),
        other => Err(format!(
            "unknown agent `{other}` for team-handoff (expected `claude` or `agy`)"
        )),
    }
}

fn validate_session_name(given: &str) -> Result<String, String> {
    let name = given.trim();
    if name.is_empty()
        || name.chars().count() > 60
        || name.chars().any(char::is_control)
        || name.starts_with('-')
    {
        return Err("a name is one line of at most 60 characters and cannot start with `-`".into());
    }
    if moss_core::naming::has_hidden_chars(given) {
        return Err(
            "a name has no invisible characters (direction marks, zero-width spaces, line separators)"
                .into(),
        );
    }
    Ok(name.to_string())
}

/// The key a used go-ahead is remembered by.
pub fn consent_key(because: &str, action: &str, slot_id: &str) -> String {
    format!("{because} {action} {slot_id}")
}

/// Whether `because` is the user's go-ahead for `action` on `slot_id`: a
/// message of theirs, at most ten minutes old, answering the Moss message
/// right before it, which proposed exactly this action for exactly this
/// session (`[[confirm:]]`, recorded by the daemon), and whose text is that
/// proposal's yes button, worded by cc-moss. Each go-ahead works once per
/// action and session (`used`).
pub fn consent(
    lines: &[Line],
    because: Option<&str>,
    action: &str,
    slot_id: &str,
    now_ms: i64,
    used: &dyn Fn(&str) -> bool,
) -> Result<(), String> {
    let Some(because) = because else {
        return Err("this needs the user's go-ahead (--because <their message id>)".into());
    };
    let messages: Vec<&Line> = lines.iter().filter(|l| l.state.is_none()).collect();
    let Some(at) = messages
        .iter()
        .position(|l| l.id == because && l.from.as_deref() == Some(chat::FROM_YOU))
    else {
        return Err(format!("{because} is not a message from the user"));
    };
    let said = moss::reply::parse_ms(&messages[at].at).unwrap_or(i64::MIN);
    if now_ms - said > CONSENT_MS || said - now_ms > 60_000 {
        return Err("the user's reply is too old; ask again".into());
    }
    let reply = messages[at].text.as_deref().unwrap_or("").trim();
    let asked = messages[..at]
        .iter()
        .rev()
        .find(|l| l.from.as_deref() == Some(chat::FROM_MOSS));
    let agreed = asked.is_some_and(|m| {
        m.proposals
            .iter()
            .any(|p| p.action == action && p.slot_id == slot_id && p.yes.iter().any(|y| y == reply))
    });
    if !agreed {
        return Err(
            "the user's reply is not a yes to this action for this session; ask with \
             [[confirm: <action> <session>]] and let them tap the yes button cc-moss adds"
                .into(),
        );
    }
    if used(&consent_key(because, action, slot_id)) {
        return Err("that go-ahead was used already; ask again".into());
    }
    Ok(())
}

/// What to do about the session an action names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Check {
    Go(Box<Slot>),
    Refuse(String),
    Skip(String),
}

/// Find the session and make sure the action still fits it. `status` is
/// how it is now; `folder_gone` whether its folder is plainly not there.
pub fn check(
    action: &Action,
    slots: &[Slot],
    status: &dyn Fn(&Slot) -> Status,
    folder_gone: &dyn Fn(&Slot) -> bool,
) -> Check {
    let Some(query) = action.session() else {
        return Check::Refuse("no session named".into());
    };
    let slot = match moss_core::restore::resolve(slots, query) {
        Ok(s) => s,
        Err(e) => return Check::Refuse(e.to_string()),
    };
    if slot.is_moss() {
        return Check::Refuse("Moss does not act on itself".into());
    }
    let now = status(slot);
    let fits = match action {
        Action::SetupFix
        | Action::SyncNames
        | Action::ArchiveIdle
        | Action::PurgeArchived
        | Action::Find(_)
        | Action::New { .. }
        | Action::Inspect { .. }
        | Action::Note(..)
        | Action::RestartCancel(_) => true,
        Action::Archive(_) => now != Status::Running && !slot.is_archived(),
        Action::Unarchive(_) => slot.is_archived(),
        Action::Purge(_) => now != Status::Running && slot.is_archived(),
        Action::SyncName(_) => now != Status::Closed,
        Action::TeamEnroll { .. }
        | Action::TeamUnenroll(_)
        | Action::TeamParent(..)
        | Action::TeamRole(..)
        | Action::TeamGroup(..)
        | Action::TeamLink { .. }
        | Action::TeamUnlink(..)
        | Action::TeamHandoff { .. } => now != Status::Closed && !slot.is_archived(),
        Action::Name(..) | Action::End(_) | Action::Restart(_) => now == Status::Running,
        Action::Adopt(_) => now == Status::Running && slot.resolved_host_handle().is_none(),
        Action::Send(..) => now == Status::Running && slot.resolved_host_handle().is_some(),
        Action::Restore(_) => {
            matches!(now, Status::Interrupted | Status::Closed) && !slot.is_archived()
        }
        Action::Forget(_) => now == Status::Interrupted,
        Action::ForgetGone(_) => now == Status::Interrupted && folder_gone(slot),
    };
    if !fits {
        let why = match (action, now) {
            (Action::ForgetGone(_), Status::Interrupted) => "its folder is still there".to_string(),
            (Action::Restore(_), Status::Running) => "it is running again".to_string(),
            (Action::Restore(_), _) if slot.is_archived() => {
                "it is archived; unarchive it first".to_string()
            }
            (Action::Archive(_), Status::Running) => {
                "it is running; it can't be archived".to_string()
            }
            (Action::Archive(_), _) => "it is archived already".to_string(),
            (Action::Unarchive(_), _) => "it is not archived".to_string(),
            (Action::Purge(_), Status::Running) => "it is running again".to_string(),
            (Action::Purge(_), _) => {
                "it is not archived; only archived sessions can be deleted".to_string()
            }
            (Action::Adopt(_), Status::Running) => {
                if slot.backend == BackendKind::Rex {
                    "it is hosted in rex already".to_string()
                } else {
                    "it is in tmux already".to_string()
                }
            }
            (Action::Send(..), Status::Running) => {
                "it is not running in a managed terminal backend".to_string()
            }
            (_, s) => format!("it is {} now", s.as_str()),
        };
        return Check::Skip(why);
    }
    // Validate secondary target for 2-target `team-*` actions before consent/execution.
    match action {
        Action::TeamEnroll {
            parent: Some(parent),
            ..
        }
        | Action::TeamHandoff {
            parent: Some(parent),
            ..
        }
        | Action::TeamParent(_, parent) => {
            let p = parent.trim();
            if !p.is_empty() && !p.eq_ignore_ascii_case(moss_core::team::MOSS_ROOT_ID) {
                let p_slot = match moss_core::restore::resolve(slots, p) {
                    Ok(s) => s,
                    Err(e) => return Check::Refuse(e.to_string()),
                };
                if !p_slot.is_moss() {
                    if p_slot.slot_id == slot.slot_id {
                        return Check::Refuse("a session cannot report to itself".into());
                    }
                    if p_slot.is_archived() || status(p_slot) == Status::Closed {
                        return Check::Skip(format!("parent `{p}` is closed or archived"));
                    }
                }
            }
        }
        Action::TeamLink { session_b, .. } => {
            let slot_b = match moss_core::restore::resolve(slots, session_b) {
                Ok(s) => s,
                Err(e) => return Check::Refuse(e.to_string()),
            };
            if slot_b.is_moss() {
                return Check::Refuse("cannot link moss-kube as a lateral peer".into());
            }
            if slot_b.slot_id == slot.slot_id {
                return Check::Refuse("cannot link a session to itself".into());
            }
            if slot_b.is_archived() || status(slot_b) == Status::Closed {
                return Check::Skip(format!("peer `{session_b}` is closed or archived"));
            }
        }
        Action::TeamUnlink(_, session_b) => {
            let slot_b = match moss_core::restore::resolve(slots, session_b) {
                Ok(s) => s,
                Err(e) => return Check::Refuse(e.to_string()),
            };
            if slot_b.is_moss() {
                return Check::Refuse("cannot unlink moss-kube".into());
            }
        }
        _ => {}
    }
    Check::Go(Box::new(slot.clone()))
}

/// Configured `[moss] mode` from the daemon's config file, failing safe to
/// `MossMode::Steward` if the file cannot be read.
fn current_mode() -> MossMode {
    Config::load_from(&super::moss::config_file())
        .map(|c| c.moss.mode)
        .unwrap_or(MossMode::Steward)
}

/// Guardrail for daemon-initiated session launches (`new`, `restore`, `restart`):
/// refuse to start the *default* tmux server for a directory under `~/Documents`
/// when this process lacks macOS TCC Documents access and no default server is
/// already running.
pub(super) fn check_tcc_tmux_guardrail(target_cwd: &Path) -> Result<(), String> {
    let Some(home) = std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
    else {
        return Ok(());
    };
    let config = Config::load_from(&super::moss::config_file()).unwrap_or_default();
    let custom_socket = config.tmux_socket().is_some();
    if custom_socket {
        return Ok(());
    }
    let tcc_access = moss::tcc::probe_documents_access(&home);
    if tcc_access != Some(false) {
        return Ok(());
    }
    if !moss::tcc::path_is_under_documents(&home, target_cwd) {
        return Ok(());
    }
    let default_server_running = Tmux::with_socket(Socket::Default).panes_checked().is_some();
    moss::tcc::daemon_tmux_launch_allowed(
        &home,
        target_cwd,
        custom_socket,
        default_server_running,
        tcc_access,
    )
}

// ---------------------------------------------------------------- the command

/// `cc-moss moss act <action> [args] [--because id] [--wait]`.
pub fn run(action: &str, args: &[String], because: Option<&str>, wait: bool) -> Result<bool> {
    if super::moss_worker::is_worker_context() {
        bail!("channel workers cannot run moss act");
    }
    if orchestrator::is_subtask_env() {
        bail!("read-only subtasks cannot run moss act");
    }
    let parsed = Action::parse(action, args).map_err(anyhow::Error::msg)?;
    let mode = current_mode();
    if parsed.needs_consent_in(mode) && because.is_none() {
        bail!("{action} needs the user's go-ahead: --because <their message id>");
    }
    let home = moss::home_dir(&super::daemon::state());
    let now = now_ms();
    let request = Request {
        schema: 1,
        id: inbox::new_id(now),
        at: rfc3339(now),
        action: action.to_string(),
        args: args.to_vec(),
        because: because.map(String::from),
    };
    let actions = moss::home::ensure_real_dir(&home, "actions")
        .with_context(|| format!("{}", dir(&home).display()))?;
    let path = actions.join(format!("{}.json", request.id));
    // Whole or not at all: the daemon never sees half a request.
    inbox::put_whole(&path, &serde_json::to_string(&request)?)
        .with_context(|| format!("{}", path.display()))?;
    if !wait {
        println!("{}", serde_json::json!({ "schema": 1, "id": request.id }));
        return Ok(true);
    }
    let until = Instant::now() + WAIT;
    let result = result_path(&home, &request.id);
    loop {
        if let Some(out) = std::fs::read_to_string(&result)
            .ok()
            .and_then(|t| serde_json::from_str::<Outcome>(&t).ok())
        {
            println!("{}", serde_json::to_string(&out)?);
            // Read: gone. The audit log is the record.
            let _ = std::fs::remove_file(&result);
            return Ok(out.outcome == "done");
        }
        if Instant::now() >= until {
            println!(
                "{}",
                serde_json::json!({ "schema": 1, "id": request.id, "outcome": "pending",
                    "message": "the daemon has not answered yet; it may still be working on it" })
            );
            return Ok(false);
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

// ---------------------------------------------------------------- the daemon

type InFlightHandle = std::thread::JoinHandle<(Option<super::archive::Disposal>, Option<String>)>;

/// Maximum time `Hands::shutdown` waits for an in-flight background action before
/// detaching so daemon `SIGTERM` always finishes well inside launchd's 20s kill window.
const HANDS_SHUTDOWN_GRACE: Duration = Duration::from_secs(5);

/// The daemon's side: one request at a time, in order.
pub struct Hands {
    home: PathBuf,
    state: PathBuf,
    exe: String,
    next: Instant,
    /// Where purged transcripts go; none without a home folder.
    trash: Option<super::archive::Disposal>,
    /// When `true` (daemon runtime), slow actions run on a single bounded worker
    /// thread so the 100ms daemon event loop never stalls for 30–120s.
    offload_to_worker: bool,
    /// Currently executing background action worker (at most one at a time, preserving
    /// strict FIFO ordering and idempotency).
    in_flight: Option<InFlightHandle>,
    #[cfg(test)]
    mode_override: Option<MossMode>,
}

impl Hands {
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn new(state: &Path, exe: &str) -> Hands {
        Hands {
            home: moss::home_dir(state),
            state: state.to_path_buf(),
            exe: exe.to_string(),
            next: Instant::now(),
            trash: super::archive::Disposal::current(),
            offload_to_worker: false,
            in_flight: None,
            #[cfg(test)]
            mode_override: None,
        }
    }

    /// Daemon constructor: dispatches blocking `carry_out` work onto a single
    /// bounded background thread so the 100ms main loop never stalls.
    pub fn new_background(state: &Path, exe: &str) -> Hands {
        let mut h = Self::new(state, exe);
        h.offload_to_worker = true;
        h
    }

    fn resolve_mode(&self) -> MossMode {
        #[cfg(test)]
        if let Some(mode) = self.mode_override {
            return mode;
        }
        current_mode()
    }

    /// Poll and reap a finished background worker without blocking the caller.
    /// Returns `true` if a worker is still running in the background.
    fn poll_in_flight(&mut self, log: &dyn Fn(&str)) -> bool {
        let Some(ref handle) = self.in_flight else {
            return false;
        };
        if !handle.is_finished() {
            return true;
        }
        if let Some(handle) = self.in_flight.take() {
            match handle.join() {
                Ok((returned_trash, log_line)) => {
                    self.trash = returned_trash;
                    if let Some(line) = log_line {
                        log(&line);
                    }
                }
                Err(_) => {
                    self.trash = super::archive::Disposal::current();
                    log("moss: error: act worker thread panicked");
                }
            }
        }
        false
    }

    /// Finish executing one claimed request, writing `<id>.result.json` and auditing.
    fn finish_request(
        &self,
        actions: &Dir,
        id: &str,
        request: Option<&Request>,
        mode: MossMode,
        outcome: &str,
        message: &str,
    ) -> String {
        let out = Outcome {
            schema: 1,
            id: id.to_string(),
            outcome: outcome.to_string(),
            message: message.to_string(),
        };
        let _ = actions.write(
            &format!("{id}.result.json"),
            &serde_json::to_string(&out).unwrap_or_default(),
        );
        // What a search or inspect found is multi-line detail:
        // audit records keep the summary line, not the full body.
        let recorded = match request {
            Some(r) if matches!(r.action.as_str(), "find" | "inspect") => {
                message.lines().next().unwrap_or_default()
            }
            _ => message,
        };
        self.audit(id, request, mode, outcome, recorded);
        format!(
            "moss: act {}: {outcome}: {recorded}",
            request.map_or("?", |r| r.action.as_str())
        )
    }

    /// Wait briefly for any in-flight background action on daemon shutdown so
    /// fast actions complete cleanly without blocking launchd's 20s stop window.
    pub fn shutdown(&mut self, log: &dyn Fn(&str)) {
        let deadline = Instant::now() + HANDS_SHUTDOWN_GRACE;
        while self.poll_in_flight(log) {
            if Instant::now() >= deadline {
                log("moss: act worker still busy at shutdown; detaching cleanly");
                self.in_flight = None;
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
    }

    /// Carry out what waits. `enabled` is `[moss] actions`.
    pub fn tick(&mut self, now: Instant, enabled: bool, log: &dyn Fn(&str)) {
        // Always reap any finished background job first; if one is still running,
        // return immediately to preserve strict 1-at-a-time ordering without blocking.
        if self.poll_in_flight(log) {
            return;
        }
        if now < self.next {
            return;
        }
        self.next = now + Duration::from_millis(300);
        if !self.home.exists() {
            return;
        }
        // A real folder, never a link Moss put there, held open: renaming
        // it and putting a link in its place afterwards changes nothing.
        let Ok(actions) = Dir::open(&self.home, "actions") else {
            return;
        };
        self.prune_results(&actions);
        let pending: Vec<String> = actions
            .files("json")
            .into_iter()
            .filter(|n| !n.ends_with(".result.json"))
            .collect();
        // One a go: a long restore never holds up Moss's conversation more
        // than once in a row.
        if let Some(name) = pending.into_iter().next() {
            let id = name.trim_end_matches(".json").to_string();
            let request = actions
                .read(&name)
                .ok()
                .and_then(|t| serde_json::from_str::<Request>(&t).ok());
            let _ = actions.remove(&name);
            let mode = self.resolve_mode();
            match request {
                None => {
                    let line = self.finish_request(
                        &actions,
                        &id,
                        None,
                        mode,
                        "refused",
                        "the request could not be read",
                    );
                    log(&line);
                }
                Some(ref r) if !enabled => {
                    let line = self.finish_request(
                        &actions,
                        &id,
                        Some(r),
                        mode,
                        "refused",
                        "the user switched Moss's actions off ([moss] actions = false)",
                    );
                    log(&line);
                }
                Some(req) if self.offload_to_worker => {
                    let worker_hands = Hands {
                        home: self.home.clone(),
                        state: self.state.clone(),
                        exe: self.exe.clone(),
                        next: now,
                        trash: self.trash.take(),
                        offload_to_worker: false,
                        in_flight: None,
                        #[cfg(test)]
                        mode_override: self.mode_override,
                    };
                    let worker_id = id.clone();
                    let worker_req = req.clone();
                    let spawned = std::thread::Builder::new()
                        .name("moss-act-worker".into())
                        .stack_size(8 * 1024 * 1024)
                        .spawn(move || {
                            let _running_guard =
                                ActionRunningGuard::start(&worker_hands.home, &worker_id);
                            let (outcome, message) = worker_hands.carry_out(&worker_req, mode);
                            let line = match Dir::open(&worker_hands.home, "actions") {
                                Ok(dir) => Some(worker_hands.finish_request(
                                    &dir,
                                    &worker_id,
                                    Some(&worker_req),
                                    mode,
                                    outcome,
                                    &message,
                                )),
                                Err(_) => {
                                    worker_hands.audit(
                                        &worker_id,
                                        Some(&worker_req),
                                        mode,
                                        outcome,
                                        &message,
                                    );
                                    Some(format!(
                                        "moss: act {}: {outcome}: {message}",
                                        worker_req.action
                                    ))
                                }
                            };
                            (worker_hands.trash, line)
                        });
                    match spawned {
                        Ok(handle) => {
                            self.in_flight = Some(handle);
                        }
                        Err(e) => {
                            self.trash = super::archive::Disposal::current();
                            let err_msg = format!("failed to spawn act worker thread: {e}");
                            let line = self.finish_request(
                                &actions,
                                &id,
                                Some(&req),
                                mode,
                                "failed",
                                &err_msg,
                            );
                            log(&line);
                        }
                    }
                }
                Some(ref r) => {
                    let _running_guard = ActionRunningGuard::start(&self.home, &id);
                    let (outcome, message) = self.carry_out(r, mode);
                    let line = self.finish_request(&actions, &id, Some(r), mode, outcome, &message);
                    log(&line);
                }
            }
        }
    }

    /// `<state>/daemon/consents.txt`: go-aheads already used, one key a
    /// line (the last 500). In the daemon's folder, out of Moss's reach.
    fn consents_path(&self) -> PathBuf {
        moss_core::daemon::Paths::new(&self.state)
            .dir
            .join("consents.txt")
    }

    /// `<state>/daemon/user-say.txt`: genuine user message IDs written by
    /// `cc-moss moss say` (outside Moss's workspace). When present, `--because`
    /// must match an ID recorded here so forged `chat.jsonl` lines cannot
    /// authorize gated actions.
    fn is_genuine_user_say(&self, because: Option<&str>) -> Result<(), String> {
        let path = user_say_path(&self.state);
        let Ok(content) = std::fs::read_to_string(&path) else {
            return Ok(());
        };
        let Some(id) = because else {
            return Err("this needs the user's go-ahead (--because <their message id>)".into());
        };
        if content.lines().any(|line| line.trim() == id) {
            Ok(())
        } else {
            Err(format!("{id} is not a verified message from the user"))
        }
    }

    fn used_consents(&self) -> Vec<String> {
        std::fs::read_to_string(self.consents_path())
            .unwrap_or_default()
            .lines()
            .map(String::from)
            .collect()
    }

    fn use_consent(&self, key: &str) {
        let path = self.consents_path();
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let mut all = self.used_consents();
        all.push(key.to_string());
        let keep = all.len().saturating_sub(500);
        let text = all[keep..].join("\n") + "\n";
        let _ = moss::home::write_if_changed(&path, &text);
    }

    /// Results nobody read within an hour.
    fn prune_results(&self, actions: &Dir) {
        let hour_ago = std::time::SystemTime::now() - Duration::from_secs(3600);
        for name in actions.files("json") {
            let result = name.ends_with(".result.json");
            let old = actions.modified(&name).is_ok_and(|t| t < hour_ago);
            if result && old {
                let _ = actions.remove(&name);
            }
        }
    }

    fn audit(
        &self,
        id: &str,
        request: Option<&Request>,
        mode: MossMode,
        outcome: &str,
        message: &str,
    ) {
        let line = serde_json::json!({
            "schema": 1,
            "at": rfc3339(now_ms()),
            "by": "moss",
            "mode": mode.as_str(),
            "id": id,
            "action": request.map(|r| r.action.clone()),
            "args": request.map(|r| r.args.clone()),
            "because": request.and_then(|r| r.because.clone()),
            "outcome": outcome,
            "message": message,
        });
        let _ = moss_core::moss::act::append_audit(&audit_path(&self.state), &line.to_string());
    }

    /// Owner Decision D1: returns `true` ONLY when `sources` is non-empty and
    /// EVERY taint source is strictly a local enrolled subordinate delegation or
    /// callback (never external Slack, channel, or unverified sources).
    fn is_purely_enrolled_local_taint(&self, sources: &[String]) -> bool {
        if sources.is_empty() {
            return false;
        }
        let db_path = self.state.join("registry.db");
        let registry = db_path
            .exists()
            .then(|| Registry::open_read_only(&db_path).ok())
            .flatten();
        let delegations = DelegationRegistry::list_all(&self.state).ok();

        let slot_is_enrolled = |slot_id: &str| -> bool {
            let trimmed = slot_id.trim();
            if trimmed.is_empty() {
                return false;
            }
            registry
                .as_ref()
                .and_then(|reg| reg.team_member(trimmed).ok().flatten())
                .is_some_and(|m| m.enrolled)
        };

        sources.iter().all(|raw| {
            let src = raw.trim();
            if let Some(rest) = src.strip_prefix("enrolled_delegation:") {
                let rest = rest.trim();
                if rest.is_empty() {
                    return false;
                }
                if let Some((_, slot_id)) = rest.split_once(':') {
                    if registry.is_some() {
                        return slot_is_enrolled(slot_id);
                    }
                }
                true
            } else if let Some(slot_id) = src.strip_prefix("enrolled_session:") {
                slot_is_enrolled(slot_id)
            } else if let Some(del_id) = src.strip_prefix("delegation:") {
                let del_id = del_id.trim();
                if del_id.is_empty() {
                    return false;
                }
                delegations
                    .as_ref()
                    .and_then(|list| list.iter().find(|t| t.id == del_id))
                    .is_some_and(|task| slot_is_enrolled(&task.slot_id))
            } else {
                false
            }
        })
    }

    /// Enforce single-turn Step-Up approval for sensitive `moss act` operations
    /// when `OWNER_MAIN_PLANE`'s daemon turn taint marks the active turn tainted.
    fn check_step_up(
        &self,
        r: &Request,
        action: &Action,
        delegation: &DelegationMeta,
    ) -> Result<(), (&'static str, String)> {
        if !action.requires_step_up_when_tainted() {
            return Ok(());
        }
        let taint = match step_up::read_turn_taint_for_plane(&self.state, step_up::OWNER_MAIN_PLANE)
        {
            Ok(Some(t)) => t,
            Ok(None) => return Ok(()),
            Err(e) => {
                return Err((
                    "refused",
                    format!("step-up taint verification failed (fail-closed): {e:#}"),
                ));
            }
        };
        if action.is_exempt_for_enrolled_local_taint()
            && self.is_purely_enrolled_local_taint(&taint.sources)
        {
            return Ok(());
        }
        let now = now_ms();
        let canonical_payload = serde_json::json!({
            "action": r.action,
            "args": r.args,
        })
        .to_string();
        match StepUpStore::consume_approved_for_action(
            &self.state,
            &taint.turn_id,
            StepUpActionKind::MossAct,
            &canonical_payload,
            now,
        ) {
            Ok(Some(_)) => {
                if moss_core::debug::should_record(moss_core::debug::DebugLevel::Info, "guard") {
                    moss_core::debug::DebugEvent::builder(
                        moss_core::debug::DebugLevel::Info,
                        "guard",
                        "step_up_resumed",
                    )
                    .trace_id(taint.turn_id.clone())
                    .decision("allow")
                    .reason(r.action.clone())
                    .emit();
                }
                return Ok(());
            }
            Ok(None) => {}
            Err(e) => {
                return Err((
                    "refused",
                    format!("step-up approval check failed (fail-closed): {e:#}"),
                ));
            }
        }
        let expected_digest = StepUpStore::compute_action_digest(
            &taint.turn_id,
            StepUpActionKind::MossAct,
            &canonical_payload,
        );
        let existing_id = StepUpStore::list_pending(&self.state, now)
            .ok()
            .and_then(|pending| {
                pending.into_iter().find(|req| {
                    req.turn_id == taint.turn_id
                        && req.action_kind == StepUpActionKind::MossAct
                        && req.action_digest.eq_ignore_ascii_case(&expected_digest)
                })
            })
            .map(|req| req.id);
        let req_id = match existing_id {
            Some(id) => id,
            None => {
                let summary = format!("moss act {} {}", r.action, r.args.join(" "))
                    .trim()
                    .to_string();
                let inherited_target = if delegation.origin_channel.is_none() {
                    moss_core::moss::progress::read_active_target(&self.home)
                } else {
                    None
                };
                let eff_origin_channel = delegation.origin_channel.as_deref().or_else(|| {
                    inherited_target
                        .as_ref()
                        .map(|t| t.channel_id.as_str())
                        .filter(|s| !s.trim().is_empty())
                });
                let eff_origin_thread = delegation.origin_thread.as_deref().or_else(|| {
                    inherited_target
                        .as_ref()
                        .map(|t| t.thread_ts.as_str())
                        .filter(|s| !s.trim().is_empty())
                });
                match StepUpStore::create_request(
                    &self.state,
                    &taint.turn_id,
                    StepUpActionKind::MossAct,
                    &summary,
                    &canonical_payload,
                    taint.sources,
                    eff_origin_channel,
                    eff_origin_thread,
                    now,
                ) {
                    Ok(req) => {
                        moss_core::debug::DebugEvent::builder(
                            moss_core::debug::DebugLevel::Warn,
                            "guard",
                            "step_up_challenged",
                        )
                        .trace_id(req.id.clone())
                        .decision("deny")
                        .reason(r.action.clone())
                        .emit();
                        req.id
                    }
                    Err(e) => {
                        return Err((
                            "refused",
                            format!(
                                "step-up approval required but request could not be recorded: {e:#}"
                            ),
                        ));
                    }
                }
            }
        };
        Err((
            "refused",
            format!(
                "step-up approval required (request `{req_id}`): current turn is tainted by \
                 untrusted content; wait for the Owner to approve in Slack or the cc-moss app"
            ),
        ))
    }

    /// Check (and atomically consume if `single_use`) an Owner-issued ephemeral
    /// per-session [`GrantCapability::ExternalAction`] grant for a Steward-gated
    /// session action when no chat `--because` button tap was supplied.
    fn check_ephemeral_grant(
        &self,
        slot_id: &str,
        action_name: &str,
    ) -> Result<bool, (&'static str, String)> {
        let now = now_ms();
        for label in [format!("moss_act:{action_name}"), action_name.to_string()] {
            let cap = GrantCapability::ExternalAction { action: label };
            match GrantStore::check_or_consume(&self.state, slot_id, &cap, now) {
                Ok(GrantDecision::Granted { .. }) => return Ok(true),
                Ok(GrantDecision::NeedsGrant { .. }) => {}
                Err(e) => {
                    return Err((
                        "refused",
                        format!("ephemeral grant verification failed (fail-closed): {e:#}"),
                    ));
                }
            }
        }
        Ok(false)
    }

    /// Record a delegated task in `<state>/daemon/delegations.json` and enqueue
    /// a stage-progress notice back to the originating Slack thread when
    /// `--origin-channel` was provided on `new`, `send`, or `restore` — or
    /// automatically inherited from `<moss_home>/active-slack-target.json`.
    fn record_delegation(
        &self,
        slot_id: &str,
        slot_name: Option<String>,
        tmux_pane_id: Option<String>,
        action_label: &str,
        delegation: &DelegationMeta,
    ) -> Option<String> {
        let (origin_channel, origin_thread) = match delegation
            .origin_channel
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(ch) => (ch.to_string(), delegation.origin_thread.clone()),
            None => {
                let target =
                    moss_core::moss::progress::read_active_target(&moss::home_dir(&self.state))?;
                let ch = target.channel_id.trim();
                if ch.is_empty() {
                    return None;
                }
                let th = (!target.thread_ts.trim().is_empty())
                    .then(|| target.thread_ts.trim().to_string());
                (ch.to_string(), th)
            }
        };
        let now = now_ms();
        let zh = crate::i18n::lang() == crate::i18n::Lang::Zh;
        let friendly_label = slot_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(if zh { "助手会话" } else { "a session" });
        let summary = delegation
            .summary
            .clone()
            .unwrap_or_else(|| format!("{action_label} {friendly_label}"));
        let task = DelegatedTask::new(
            slot_id,
            slot_name,
            origin_channel,
            origin_thread,
            summary,
            now,
        )
        .with_tmux_pane_id(tmux_pane_id);
        let saved = DelegationRegistry::register(&self.state, task).ok()?;
        let moss_live = moss::read(&moss::status_path(&self.state)).is_some()
            && moss::read_error(&self.state).is_none()
            && moss::read_blocked(&self.state).is_none()
            && moss::home_dir(&self.state).join("inbox").is_dir();
        // When Moss is live and handling the turn itself, suppress the direct notice
        // so it does not duplicate Moss's own reply.
        if !moss_live {
            let who = saved
                .slot_name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(if zh { "助手会话" } else { "a session" });
            let clean_summary = saved.summary.trim();
            let body = if clean_summary.is_empty() {
                if zh {
                    format!("已经转给「{who}」去跟进了。")
                } else {
                    format!("Handed this off to \"{who}\".")
                }
            } else if zh {
                format!("已经转给「{who}」去跟进了：{clean_summary}")
            } else {
                format!("Handed this off to \"{who}\": {clean_summary}")
            };
            let notice = ProactiveNotice {
                schema: PROACTIVE_NOTICE_SCHEMA,
                id: new_notice_id(now),
                kind: ProactiveNoticeKind::DelegationStarted,
                title: crate::cmd::proactive::PROACTIVE_NO_HEADER_TITLE.to_string(),
                body,
                target_channel: Some(saved.origin_channel.clone()),
                target_thread_ts: saved.origin_thread_ts.clone(),
                dedup_key: Some(format!("delegation-start:{}", saved.id)),
                created_at_ms: now,
            };
            let _ = enqueue_notice(&self.state, &notice);
        }
        Some(saved.id)
    }

    fn carry_out(&self, r: &Request, mode: MossMode) -> (&'static str, String) {
        let (action, delegation) = match Action::parse_with_delegation(&r.action, &r.args) {
            Ok(parsed) => parsed,
            Err(e) => return ("refused", e),
        };
        if let Err(denied) = self.check_step_up(r, &action, &delegation) {
            return denied;
        }
        if action == Action::SetupFix {
            return self.setup_fix();
        }
        if action == Action::SyncNames {
            return match sync_names(&self.state) {
                Ok(n) => (
                    "done",
                    format!("renamed {n} tmux session(s) after their names"),
                ),
                Err(e) => ("failed", format!("{e:#}")),
            };
        }
        if let Action::New { dir, agent, name } = &action {
            return self.carry_out_new(dir, *agent, name.as_deref(), r, &action, mode, &delegation);
        }
        let db = self.state.join("registry.db");
        let registry = match Registry::open(&db) {
            Ok(r) => r,
            Err(e) => return ("failed", format!("{e:#}")),
        };
        let slots = match registry.slots() {
            Ok(s) => s,
            Err(e) => return ("failed", format!("{e:#}")),
        };
        if action == Action::ArchiveIdle {
            return archive_idle(&self.state, &registry, Config::load());
        }
        if action == Action::PurgeArchived {
            return self.purge_archived(&registry, &slots, r);
        }
        if let Action::Find(words) = &action {
            return self.find(&slots, words);
        }
        let gone = |s: &Slot| {
            super::checkup::folder_fact(&std::fs::metadata(&s.cwd)) == super::checkup::Fact::No
        };
        let slot = match check(
            &action,
            &slots,
            &crate::reconcile::slot_effective_status,
            &gone,
        ) {
            Check::Go(slot) => slot,
            Check::Refuse(why) => return ("refused", why),
            Check::Skip(why) => return ("skipped", why),
        };
        let needs_consent = action_needs_consent_for_slot(&action, mode, &slot);
        let mut spend_chat_consent = false;
        if needs_consent {
            let granted_by_ephemeral =
                if r.because.is_none() && action.consent_tier() == ConsentTier::StewardGated {
                    match self.check_ephemeral_grant(&slot.slot_id, &r.action) {
                        Ok(granted) => granted,
                        Err(denied) => return denied,
                    }
                } else {
                    false
                };
            if !granted_by_ephemeral {
                if let Err(e) = self.is_genuine_user_say(r.because.as_deref()) {
                    return ("refused", e);
                }
                let used = self.used_consents();
                if let Err(e) = consent(
                    &chat::lines(&self.home),
                    r.because.as_deref(),
                    &r.action,
                    &slot.slot_id,
                    now_ms(),
                    &|key| used.iter().any(|u| u == key),
                ) {
                    return ("refused", e);
                }
                spend_chat_consent = true;
            }
        }
        if matches!(action, Action::Restore(_) | Action::Restart(_)) {
            if let Err(e) = check_tcc_tmux_guardrail(Path::new(&slot.cwd)) {
                return ("refused", e);
            }
        }
        let result = match &action {
            Action::SyncName(_) => sync_name(&registry, &slot),
            Action::Name(_, name) => name_it(&registry, &slot, name),
            Action::ForgetGone(_) | Action::Forget(_) => {
                registry.close_by_user(&slot.slot_id, now_ms()).map(|()| {
                    let _ = GrantStore::revoke_all_for_slot(&self.state, &slot.slot_id);
                    "it won't be offered for restore again".to_string()
                })
            }
            Action::End(_) => end(&registry, &slot).inspect(|_| {
                let _ = GrantStore::revoke_all_for_slot(&self.state, &slot.slot_id);
            }),
            Action::Restore(_) => self.restore(&slot).map(|mut msg| {
                // Never bind the pre-restore (dead/possibly recycled) tmux pane_id;
                // `restore` already targets the exact immutable `slot.slot_id`.
                if let Some(del_id) = self.record_delegation(
                    &slot.slot_id,
                    slot.name.clone(),
                    None,
                    "restore",
                    &delegation,
                ) {
                    msg.push_str(&format!(" (delegation {del_id})"));
                }
                msg
            }),
            Action::Archive(_) => registry
                .archive(
                    std::slice::from_ref(&slot.slot_id),
                    "moss",
                    &|s| crate::reconcile::slot_effective_status(s) == Status::Running,
                    now_ms(),
                )
                .and_then(|done| match done.is_empty() {
                    false => {
                        let _ = GrantStore::revoke_all_for_slot(&self.state, &slot.slot_id);
                        Ok("archived; `cc-moss unarchive` brings it back".to_string())
                    }
                    true => Err(anyhow::anyhow!("it could not be archived")),
                }),
            Action::Purge(_) => self.purge_one(&registry, &slot).inspect(|_| {
                let _ = GrantStore::revoke_all_for_slot(&self.state, &slot.slot_id);
            }),
            Action::Inspect { lines, .. } => {
                super::moss::collect_inspect(&self.state, &slot, &registry, *lines)
                    .map(|report| moss::inspect::format_text(&report))
            }
            Action::Unarchive(_) => registry
                .unarchive(std::slice::from_ref(&slot.slot_id), "moss", now_ms())
                .and_then(|done| match done.is_empty() {
                    false => Ok("unarchived; it is back in the list".to_string()),
                    true => Err(anyhow::anyhow!("it could not be unarchived")),
                }),
            Action::Note(_, text) => {
                let notes = Notes {
                    goal: slot.notes.goal.clone(),
                    state: slot.notes.state.clone(),
                    note: Some(text.clone()),
                };
                registry
                    .set_notes(&slot.slot_id, &notes)
                    .map(|()| "note updated".to_string())
            }
            Action::RestartCancel(_) => match super::provider::cancel(&self.state, &slot.slot_id) {
                Ok(super::provider::CancelOutcome::Removed) => {
                    Ok("cancelled the queued restart".to_string())
                }
                Ok(super::provider::CancelOutcome::NotQueued) => {
                    Err(Busy("there is no queued restart for this session").into())
                }
                Ok(super::provider::CancelOutcome::InProgress) => Err(anyhow::anyhow!(
                    "the restart has already started; it cannot be cancelled"
                )),
                Err(e) => Err(e.into()),
            },
            Action::Restart(_) => self.restart(&slot),
            Action::Adopt(_) => self.adopt(&slot),
            Action::Send(_, text) => (|| -> Result<String> {
                // Route through durable SlotInbox + SlotCourier (4 safety gates: alive,
                // idle, TUI prompt-ready, post-paste readback) instead of raw blind-pasting
                // into a freshly restored/booting TUI pane. If the target is already idle at
                // its prompt, `try_deliver_one_now` delivers immediately with zero extra delay.
                let moss_home = moss::home_dir(&self.state);
                let bot_name = super::web::api_overview_todos::resolve_bot_display_name(
                    &self.state,
                    &moss_home,
                    None,
                );
                let msg = moss_core::slot_inbox::SlotMessage::new(
                    slot.slot_id.clone(),
                    Some(moss_core::team::MOSS_ROOT_ID.to_string()),
                    bot_name,
                    moss_core::slot_inbox::SenderRelation::Superior,
                    moss_core::slot_inbox::SlotMessageKind::Chat,
                    moss_core::slot_inbox::SlotMessagePriority::Normal,
                    text,
                );
                let queued = moss_core::slot_inbox::enqueue(&self.state, msg)?;
                let delivered = super::slot_courier::try_deliver_one_now(
                    &self.state,
                    &slot,
                    &queued.id,
                    moss_core::slot::now_ms(),
                )
                .unwrap_or(queued);
                if delivered.status == moss_core::slot_inbox::SlotMessageStatus::Failed {
                    return Err(anyhow::anyhow!(
                        "{}",
                        delivered
                            .last_error
                            .as_deref()
                            .unwrap_or("message delivery failed")
                    ));
                }
                let mut status_msg =
                    if delivered.status == moss_core::slot_inbox::SlotMessageStatus::Delivered {
                        "sent".to_string()
                    } else {
                        "queued for delivery once prompt is ready".to_string()
                    };
                let pane_id = slot.tmux.as_ref().map(|t| t.pane_id.clone());
                if let Some(del_id) = self.record_delegation(
                    &slot.slot_id,
                    slot.name.clone(),
                    pane_id,
                    "send",
                    &delegation,
                ) {
                    status_msg.push_str(&format!(" (delegation {del_id})"));
                }
                Ok(status_msg)
            })(),
            Action::TeamEnroll {
                parent,
                role,
                group,
                ..
            } => (|| -> Result<String> {
                let parent_id = match parent.as_deref() {
                    Some(p) => super::team::resolve_parent_id(&slots, p)?,
                    None => moss_core::team::MOSS_ROOT_ID.to_string(),
                };
                let fallback_group = super::team::default_group_from_cwd(&slot.cwd);
                let eff_group = group
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .or(fallback_group);
                let member = registry.team_enroll(
                    &slot.slot_id,
                    Some(&parent_id),
                    role.as_deref(),
                    eff_group.as_deref(),
                    now_ms(),
                )?;
                let sync = super::team::sync_charter_if_idle(&self.state, &registry, &slot, false);
                Ok(format!(
                    "enrolled `{}` under `{}` (role: {}, group: {}, rev {}, sync: {})",
                    slot.name.as_deref().unwrap_or(&slot.slot_id),
                    member.effective_parent(),
                    member.org_role.as_deref().unwrap_or("-"),
                    member.team_group.as_deref().unwrap_or("-"),
                    member.org_rev,
                    sync.as_code()
                ))
            })(),
            Action::TeamUnenroll(_) => registry.team_unenroll(&slot.slot_id, now_ms()).map(|()| {
                format!(
                    "unenrolled `{}`",
                    slot.name.as_deref().unwrap_or(&slot.slot_id)
                )
            }),
            Action::TeamParent(_, parent) => (|| -> Result<String> {
                let parent_id = super::team::resolve_parent_id(&slots, parent)?;
                let member = registry.team_update_member(
                    &slot.slot_id,
                    Some(&parent_id),
                    None,
                    None,
                    now_ms(),
                )?;
                let sync = super::team::sync_charter_if_idle(&self.state, &registry, &slot, false);
                Ok(format!(
                    "reparented `{}` under `{}` (rev {}, sync: {})",
                    slot.name.as_deref().unwrap_or(&slot.slot_id),
                    member.effective_parent(),
                    member.org_rev,
                    sync.as_code()
                ))
            })(),
            Action::TeamRole(_, role) => (|| -> Result<String> {
                let member =
                    registry.team_update_member(&slot.slot_id, None, Some(role), None, now_ms())?;
                let sync = super::team::sync_charter_if_idle(&self.state, &registry, &slot, false);
                Ok(format!(
                    "updated role of `{}` to `{}` (rev {}, sync: {})",
                    slot.name.as_deref().unwrap_or(&slot.slot_id),
                    member.org_role.as_deref().unwrap_or("-"),
                    member.org_rev,
                    sync.as_code()
                ))
            })(),
            Action::TeamGroup(_, group) => (|| -> Result<String> {
                let member = registry.team_update_member(
                    &slot.slot_id,
                    None,
                    None,
                    Some(group),
                    now_ms(),
                )?;
                Ok(format!(
                    "updated group of `{}` to `{}` (rev {})",
                    slot.name.as_deref().unwrap_or(&slot.slot_id),
                    member.team_group.as_deref().unwrap_or("-"),
                    member.org_rev
                ))
            })(),
            Action::TeamLink {
                session_b, note, ..
            } => (|| -> Result<String> {
                let slot_b = super::team::resolve_slot_by_ref(&slots, session_b)?;
                if slot_b.is_moss() {
                    anyhow::bail!("cannot link moss-kube as a lateral peer");
                }
                registry.team_add_link(
                    &slot.slot_id,
                    &slot_b.slot_id,
                    moss_core::team::LinkKind::Peer,
                    note.as_deref(),
                    now_ms(),
                )?;
                Ok(format!(
                    "linked `{}` <-> `{}`",
                    slot.name.as_deref().unwrap_or(&slot.slot_id),
                    slot_b.name.as_deref().unwrap_or(&slot_b.slot_id)
                ))
            })(),
            Action::TeamUnlink(_, session_b) => (|| -> Result<String> {
                let slot_b = super::team::resolve_slot_by_ref(&slots, session_b)?;
                let removed =
                    registry.team_remove_link(&slot.slot_id, &slot_b.slot_id, now_ms())?;
                Ok(format!(
                    "unlinked `{}` <-> `{}` ({removed} removed)",
                    slot.name.as_deref().unwrap_or(&slot.slot_id),
                    slot_b.name.as_deref().unwrap_or(&slot_b.slot_id)
                ))
            })(),
            Action::TeamHandoff {
                old,
                new_name,
                agent,
                dir,
                prompt,
                prompt_file,
                parent,
                role,
                group,
                no_copy_peers,
                no_transfer_subordinates,
                archive_old,
                force_archive_old,
                ready_timeout,
                safe,
                bypass,
            } => (|| -> Result<String> {
                let raw_dir = dir.as_deref().unwrap_or(slot.cwd.as_str());
                if raw_dir.trim().is_empty() {
                    bail!("old session has no recorded working directory; pass `--dir <dir>`");
                }
                let target_path = expand_tilde(raw_dir);
                let resolved_agent = agent.unwrap_or_else(|| match slot.agent.as_str() {
                    "agy" => AgentKind::Agy,
                    "claude" => AgentKind::Claude,
                    _ => Config::load()
                        .map(|c| c.sessions.default_agent)
                        .unwrap_or_default(),
                });
                let wd_context = match resolved_agent {
                    AgentKind::Claude => super::working_directory::current_context(),
                    AgentKind::Agy => super::working_directory::agy_context(),
                };
                let validated = wd_context
                    .and_then(|ctx| Ok(moss_core::working_directory::check(&target_path, &ctx)?))?;
                if let Ok(canon_state) = std::fs::canonicalize(&self.state) {
                    if validated.canonical().starts_with(&canon_state) {
                        bail!("cannot start a user session inside cc-moss's own state directory");
                    }
                }
                if let Err(e) = check_tcc_tmux_guardrail(validated.canonical()) {
                    bail!("{e}");
                }
                let outcome = super::team::execute_handoff_with_authority(
                    &self.state,
                    super::team::CallerAuthority::Owner,
                    super::team::HandoffArgs {
                        old: old.clone(),
                        new_name: new_name.clone(),
                        agent: *agent,
                        dir: Some(validated.canonical().to_path_buf()),
                        prompt: prompt.clone(),
                        prompt_file: prompt_file.as_deref().map(expand_tilde),
                        parent: parent.clone(),
                        role: role.clone(),
                        group: group.clone(),
                        no_copy_peers: *no_copy_peers,
                        no_transfer_subordinates: *no_transfer_subordinates,
                        archive_old: *archive_old,
                        force_archive_old: *force_archive_old,
                        ready_timeout: ready_timeout.clone(),
                        safe: *safe,
                        bypass: *bypass,
                        request: false,
                        reason: None,
                        json: false,
                    },
                )?;
                let sub_ok = outcome
                    .transferred_subordinates
                    .iter()
                    .filter(|s| s.ok)
                    .count();
                let new_slot = outcome.receipt.slot_id.as_deref().unwrap_or("pending");
                Ok(format!(
                    "handed off `{}` -> `{}` [{} · slot {} · prompt_delivered={} · peers={} · subordinates={} · old_archived={}]",
                    outcome.old_name,
                    outcome.receipt.name,
                    outcome.receipt.agent,
                    new_slot,
                    outcome.receipt.prompt_delivered,
                    outcome.copied_peer_count,
                    sub_ok,
                    outcome.old_archived
                ))
            })(),
            Action::SetupFix
            | Action::SyncNames
            | Action::ArchiveIdle
            | Action::PurgeArchived
            | Action::Find(_)
            | Action::New { .. } => unreachable!(),
        };
        settle(result, || {
            if spend_chat_consent {
                self.use_consent(&consent_key(
                    r.because.as_deref().unwrap_or_default(),
                    &r.action,
                    &slot.slot_id,
                ));
            }
        })
    }

    /// Search what was said in the sessions, if the user lets Moss (F44).
    /// What it finds goes to the model; the message says where it came from.
    fn find(&self, slots: &[Slot], words: &str) -> (&'static str, String) {
        // A config that can't be read is no go-ahead.
        if !Config::load().is_ok_and(|c| c.moss.search_history) {
            return (
                "refused",
                "searching what was said in sessions is off; the user can turn on \
                 \"Let Moss search conversations\" in Settings › Moss, or search the panel themselves"
                    .into(),
            );
        }
        let (found, indexing) = match super::find::search(&self.state, slots, words, 10) {
            Ok(r) => r,
            Err(e) => return ("failed", format!("{e:#}")),
        };
        let now = now_ms();
        let mut lines = vec![format!(
            "from the user's conversation records, {} session(s) mention \"{words}\":",
            found.hits.len()
        )];
        for h in &found.hits {
            let Some(slot) = slots.iter().find(|s| s.slot_id == h.slot_id) else {
                continue;
            };
            lines.push(format!(
                "- {} | {} | {} | {} ago | {}",
                slot.name.as_deref().unwrap_or("(no name)"),
                slot.slot_id,
                slot.effective_status(moss_core::proc::is_alive).as_str(),
                super::ls::ago(now - h.at_ms),
                h.snippet
            ));
        }
        if found.partial || indexing {
            lines.push("(the search didn't finish; there may be more)".into());
        }
        ("done", lines.join("\n"))
    }

    /// Delete one archived session the user agreed to.
    fn purge_one(&self, registry: &Registry, slot: &Slot) -> Result<String> {
        let Some(trash) = &self.trash else {
            bail!("there is no Trash to move its transcript to (no home folder)");
        };
        let done = super::archive::purge(registry, std::slice::from_ref(&slot.slot_id), trash)?;
        if let Some((_, why)) = done.kept.first() {
            bail!("it was kept: {why}");
        }
        Ok(format!(
            "deleted; {} transcript(s) moved to the Trash",
            done.trashed.len()
        ))
    }

    /// Delete the archived sessions the user's yes covers: those the
    /// `[[confirm: purge-archived]]` they tapped named when Moss asked.
    /// One archived later is not touched, nor is anything not archived.
    fn purge_archived(
        &self,
        registry: &Registry,
        slots: &[Slot],
        r: &Request,
    ) -> (&'static str, String) {
        let archived: Vec<&Slot> = slots
            .iter()
            .filter(|s| s.is_archived() && !s.is_moss())
            .filter(|s| crate::reconcile::slot_effective_status(s) != Status::Running)
            .collect();
        if archived.is_empty() {
            return ("skipped", "there are no archived sessions".into());
        }
        if let Err(e) = self.is_genuine_user_say(r.because.as_deref()) {
            return ("refused", e);
        }
        let lines = chat::lines(&self.home);
        let used = self.used_consents();
        let now = now_ms();
        let mut agreed: Vec<String> = Vec::new();
        let mut refusal = None;
        for slot in archived {
            match consent(
                &lines,
                r.because.as_deref(),
                &r.action,
                &slot.slot_id,
                now,
                &|key| used.iter().any(|u| u == key),
            ) {
                Ok(()) => agreed.push(slot.slot_id.clone()),
                Err(e) => refusal = Some(e),
            }
        }
        if agreed.is_empty() {
            return (
                "refused",
                refusal.unwrap_or_else(|| "the user did not agree".into()),
            );
        }
        let Some(trash) = &self.trash else {
            return (
                "failed",
                "there is no Trash to move transcripts to (no home folder)".into(),
            );
        };
        let done = match super::archive::purge(registry, &agreed, trash) {
            Ok(d) => d,
            Err(e) => return ("failed", format!("{e:#}")),
        };
        for id in &done.removed {
            let _ = GrantStore::revoke_all_for_slot(&self.state, id);
            self.use_consent(&consent_key(
                r.because.as_deref().unwrap_or_default(),
                &r.action,
                id,
            ));
        }
        let mut said = format!(
            "deleted {} archived session(s); {} transcript(s) moved to the Trash",
            done.removed.len(),
            done.trashed.len()
        );
        if !done.kept.is_empty() {
            said.push_str(&format!("; kept {}", done.kept.len()));
            if let Some((_, why)) = done.kept.first() {
                said.push_str(&format!(" ({why})"));
            }
        }
        if done.removed.is_empty() {
            ("failed", said)
        } else {
            ("done", said)
        }
    }

    /// `cc-moss setup --yes`, then `cc-moss doctor --fix`.
    fn setup_fix(&self) -> (&'static str, String) {
        let run = |args: &[&str]| {
            moss_core::command::run_with_timeout(
                Command::new(&self.exe).args(args),
                Duration::from_secs(60),
            )
        };
        match run(&["setup", "--yes"]) {
            Ok(out) if out.status.success() => {}
            Ok(out) => {
                return (
                    "failed",
                    format!("setup: {}", String::from_utf8_lossy(&out.stderr).trim()),
                )
            }
            Err(e) => return ("failed", format!("setup did not finish: {e:?}")),
        }
        // doctor says non-zero while something stays broken; the links are
        // fixed either way.
        let _ = run(&["doctor", "--fix"]);
        ("done", "hooks and alias links are set up".into())
    }

    fn restore(&self, slot: &Slot) -> Result<String> {
        let out = moss_core::command::run_with_timeout(
            Command::new(&self.exe).args(["restore", "--yes", "--json", "--", &slot.session_id]),
            Duration::from_secs(90),
        )
        .map_err(|e| anyhow::anyhow!("restore did not finish: {e:?}"))?;
        if !out.status.success() {
            bail!("restore: {}", String::from_utf8_lossy(&out.stderr).trim());
        }
        let said: serde_json::Value =
            serde_json::from_slice(&out.stdout).context("restore said something unreadable")?;
        let results = said["results"].as_array().cloned().unwrap_or_default();
        match results.first() {
            Some(r) if r["ok"] == true => Ok("it is running again".into()),
            Some(r) => bail!(
                "restore: {}",
                r["message"]
                    .as_str()
                    .unwrap_or("it could not be brought back")
            ),
            None => bail!("there was nothing to restore (it left nothing to resume)"),
        }
    }

    fn restart(&self, slot: &Slot) -> Result<String> {
        let out = moss_core::command::run_with_timeout(
            Command::new(&self.exe).args(["restart", "--json", "--", &slot.slot_id]),
            Duration::from_secs(90),
        )
        .map_err(|e| anyhow::anyhow!("restart did not finish: {e:?}"))?;
        let said: serde_json::Value = serde_json::from_slice(&out.stdout).with_context(|| {
            let stderr = String::from_utf8_lossy(&out.stderr);
            format!("restart said something unreadable: {}", stderr.trim())
        })?;
        let results = said["results"].as_array().cloned().unwrap_or_default();
        match results.first() {
            Some(r)
                if matches!(
                    r["result"].as_str(),
                    Some("restarted" | "starting" | "queued")
                ) =>
            {
                Ok(r["message"].as_str().unwrap_or("restarted").to_string())
            }
            Some(r) => bail!(
                "restart: {}",
                r["message"].as_str().unwrap_or("it could not be restarted")
            ),
            None if !out.status.success() => {
                bail!("restart: {}", String::from_utf8_lossy(&out.stderr).trim())
            }
            None => bail!("restart returned no result"),
        }
    }

    fn adopt(&self, slot: &Slot) -> Result<String> {
        let out = moss_core::command::run_with_timeout(
            Command::new(&self.exe).args(["adopt", "--json", "--", &slot.slot_id]),
            Duration::from_secs(90),
        )
        .map_err(|e| anyhow::anyhow!("adopt did not finish: {e:?}"))?;
        let said: serde_json::Value = serde_json::from_slice(&out.stdout).with_context(|| {
            let stderr = String::from_utf8_lossy(&out.stderr);
            format!("adopt said something unreadable: {}", stderr.trim())
        })?;
        match said["result"].as_str() {
            Some("moved") => {
                let tmux_session = said["tmux_session"].as_str().unwrap_or("tmux");
                Ok(format!("moved into tmux session {tmux_session}"))
            }
            _ => bail!(
                "adopt: {}",
                said["message"]
                    .as_str()
                    .filter(|m| !m.is_empty())
                    .unwrap_or("it could not be moved into tmux")
            ),
        }
    }

    /// Validate `dir` via `working_directory::check`, enforce TCC default-tmux
    /// guardrail, check consent in Steward mode, and launch a detached session
    /// via `cc-moss new --detach --json`.
    #[allow(clippy::too_many_arguments)]
    fn carry_out_new(
        &self,
        dir: &str,
        agent: Option<AgentKind>,
        name: Option<&str>,
        r: &Request,
        action: &Action,
        mode: MossMode,
        delegation: &DelegationMeta,
    ) -> (&'static str, String) {
        let resolved_agent = agent.unwrap_or_else(|| {
            Config::load()
                .map(|c| c.sessions.default_agent)
                .unwrap_or_default()
        });
        let target_path = expand_tilde(dir);
        let wd_context = match resolved_agent {
            AgentKind::Claude => super::working_directory::current_context(),
            AgentKind::Agy => super::working_directory::agy_context(),
        };
        let validated = match wd_context
            .and_then(|ctx| Ok(moss_core::working_directory::check(&target_path, &ctx)?))
        {
            Ok(v) => v,
            Err(e) => return ("refused", format!("{e:#}")),
        };
        if let Ok(canon_state) = std::fs::canonicalize(&self.state) {
            if validated.canonical().starts_with(&canon_state) {
                return (
                    "refused",
                    "cannot start a user session inside cc-moss's own state directory".into(),
                );
            }
        }
        if let Err(e) = check_tcc_tmux_guardrail(validated.canonical()) {
            return ("refused", e);
        }
        let canonical_dir = validated.canonical().to_string_lossy().into_owned();
        let mut matched_target = canonical_dir.clone();
        let needs_consent = action.needs_consent_in(mode);
        if needs_consent {
            if let Err(e) = self.is_genuine_user_say(r.because.as_deref()) {
                return ("refused", e);
            }
            let lines = chat::lines(&self.home);
            let used = self.used_consents();
            let now = now_ms();
            let is_used = |key: &str| used.iter().any(|u| u == key);
            if let Err(err) = consent(
                &lines,
                r.because.as_deref(),
                &r.action,
                &canonical_dir,
                now,
                &is_used,
            ) {
                let raw_ok = canonical_dir != dir
                    && consent(&lines, r.because.as_deref(), &r.action, dir, now, &is_used).is_ok();
                if raw_ok {
                    matched_target = dir.to_string();
                } else {
                    return ("refused", err);
                }
            }
        }
        let outcome = self.new_session(&canonical_dir, agent, name).map(
            |(mut msg, slot_id, started_name, tmux_pane_id)| {
                if let Some(del_id) =
                    self.record_delegation(&slot_id, started_name, tmux_pane_id, "new", delegation)
                {
                    msg.push_str(&format!(" (delegation {del_id})"));
                }
                msg
            },
        );
        settle(outcome, || {
            if needs_consent {
                self.use_consent(&consent_key(
                    r.because.as_deref().unwrap_or_default(),
                    &r.action,
                    &matched_target,
                ));
            }
        })
    }

    fn new_session(
        &self,
        canonical_dir: &str,
        agent: Option<AgentKind>,
        name: Option<&str>,
    ) -> Result<(String, String, Option<String>, Option<String>)> {
        let mut cmd = Command::new(&self.exe);
        cmd.args(["new", "--detach", "--json", "--dir", canonical_dir]);
        if let Some(a) = agent {
            cmd.args(["--agent", a.as_str()]);
        }
        if let Some(n) = name {
            cmd.arg(n);
        }
        let out = moss_core::command::run_with_timeout(&mut cmd, Duration::from_secs(30))
            .map_err(|e| anyhow::anyhow!("new did not finish: {e:?}"))?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            bail!(
                "new: {}",
                if stderr.is_empty() {
                    "could not start session".to_string()
                } else {
                    stderr
                }
            );
        }
        let said: serde_json::Value =
            serde_json::from_slice(&out.stdout).context("new said something unreadable")?;
        match said["result"].as_str() {
            Some("starting") => {
                let started_name = said["name"].as_str().unwrap_or("session");
                let started_agent = said["agent"].as_str().unwrap_or("claude");
                let sid = said["session_id"].as_str().unwrap_or("");
                let resolved_slot_id = said["slot_id"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .map(String::from)
                    .or_else(|| {
                        if sid.is_empty() {
                            return None;
                        }
                        Registry::open(&self.state.join("registry.db"))
                            .ok()
                            .and_then(|reg| reg.slots().ok())
                            .and_then(|slots| {
                                slots
                                    .into_iter()
                                    .find(|s| s.session_id == sid)
                                    .map(|s| s.slot_id)
                            })
                    })
                    .unwrap_or_else(|| sid.to_string());
                let opt_name = if started_name.is_empty() {
                    name.map(String::from)
                } else {
                    Some(started_name.to_string())
                };
                let tmux_pane_id = said["tmux"]["pane_id"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(String::from);
                Ok((
                    format!("started {started_name} ({started_agent}, {sid}) in {canonical_dir}"),
                    resolved_slot_id,
                    opt_name,
                    tmux_pane_id,
                ))
            }
            Some(other) => bail!("new: launch result was {other}"),
            None => bail!("new returned no result"),
        }
    }
}

/// `archive-idle`: what the daily tidy-up does, now. Never on a guess: an
/// unreadable config archives nothing.
fn archive_idle(
    state: &Path,
    registry: &Registry,
    config: Result<Config>,
) -> (&'static str, String) {
    let days = match config {
        Ok(c) => c.sessions.archive_after_days,
        Err(e) => {
            return (
                "refused",
                format!("config.toml can't be read, so nothing is archived: {e:#}"),
            )
        }
    };
    match super::archive::archive_idle(registry, days, now_ms()) {
        Ok(_) if days == 0 => (
            "skipped",
            "archiving is off ([sessions] archive_after_days = 0)".to_string(),
        ),
        Ok(done) => {
            for slot_id in &done {
                let _ = GrantStore::revoke_all_for_slot(state, slot_id);
            }
            (
                "done",
                format!(
                    "archived {} session(s) not used for over {days} days",
                    done.len()
                ),
            )
        }
        Err(e) => ("failed", format!("{e:#}")),
    }
}

fn user_say_path(state: &Path) -> PathBuf {
    moss_core::daemon::Paths::new(state)
        .dir
        .join("user-say.txt")
}

/// Record a genuine user message ID written by `cc-moss moss say` into
/// `<state>/daemon/user-say.txt` (last 500 IDs, outside Moss's workspace).
pub(super) fn record_user_say(state: &Path, id: &str) {
    let path = user_say_path(state);
    if let Some(dir) = path.parent() {
        let _ = store_dir::ensure_private_dir(dir);
    }
    let mut all: Vec<String> = std::fs::read_to_string(&path)
        .unwrap_or_default()
        .lines()
        .map(String::from)
        .collect();
    all.push(id.to_string());
    let keep = all.len().saturating_sub(500);
    let text = all[keep..].join("\n") + "\n";
    let _ = moss::home::write_if_changed(&path, &text);
}

/// Every running session whose tmux name is not its derived name (a `-2`
/// style suffix counts as matching) gets it back, by session id. Moss keeps
/// its own. How many were renamed.
fn sync_names(state: &Path) -> Result<usize> {
    let registry = Registry::open(&state.join("registry.db"))?;
    let prefix = super::checkup::prefix();
    let mut servers = std::collections::HashMap::new();
    let mut renamed = 0;
    for slot in registry.slots()? {
        if slot.is_moss() || crate::reconcile::slot_effective_status(&slot) != Status::Running {
            continue;
        }
        let Some(loc) = slot.tmux.as_ref() else {
            continue;
        };
        let live = servers
            .entry(loc.socket.clone())
            .or_insert_with(|| super::checkup::live_names(&loc.socket));
        if super::checkup::tmux_fact(&slot, prefix.as_deref(), live)
            == Some(super::checkup::Fact::No)
        {
            super::hook::sync_tmux_name_of(&registry, &slot)?;
            renamed += 1;
        }
    }
    Ok(renamed)
}

/// The outcome of an action. The user's go-ahead is spent (`spend`) only
/// when it was done: a busy session or a failure leaves it for a retry.
fn settle(result: Result<String>, spend: impl FnOnce()) -> (&'static str, String) {
    match result {
        Ok(said) => {
            spend();
            ("done", said)
        }
        Err(e) if e.downcast_ref::<Busy>().is_some() => ("skipped", format!("{e}")),
        Err(e) => ("failed", format!("{e:#}")),
    }
}

/// The session is in the middle of something; try again later.
#[derive(Debug)]
struct Busy(&'static str);

impl std::fmt::Display for Busy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for Busy {}

/// The name from the session's transcript (Claude's last `/rename`) or
/// Antigravity's `conversation_summaries.db`, and the tmux name after it.
fn sync_name(registry: &Registry, slot: &Slot) -> Result<String> {
    let mut slot = slot.clone();
    let discovered = if slot.agent == "agy" {
        moss_core::agent::agy::data_dir().and_then(|dir| {
            moss_core::agent::agy::read_summary_by_id(
                &dir.join("conversation_summaries.db"),
                &slot.session_id,
            )
            .and_then(|s| s.effective_title(slot.name.is_some()).map(str::to_string))
            .or_else(|| {
                moss_core::agent::agy::read_explicit_rename_for(&dir, &slot.session_id).or_else(
                    || {
                        if slot.name.is_none() {
                            moss_core::agent::agy::read_annotation_title(&dir, &slot.session_id)
                        } else {
                            None
                        }
                    },
                )
            })
        })
    } else {
        slot.transcript_path
            .as_deref()
            .and_then(|p| moss_core::transcript::last_custom_title(Path::new(p)))
    };
    if let Some(name) = discovered {
        slot.name = registry.take_name(&slot.slot_id, &name)?;
    }
    super::hook::sync_tmux_name_of(registry, &slot)?;
    Ok(match &slot.name {
        Some(n) => format!("named {n}, in tmux too"),
        None => "it has no name to sync".into(),
    })
}

/// Decide whether `action` targeting `slot` requires explicit user consent (`--because`)
/// in `mode`:
/// - `Steward`: renaming an already-named session (`Action::Name` when `slot.name.is_some()`)
///   requires consent, while assigning a name to an unnamed session runs directly.
/// - `Host`: `Action::Name` runs directly (still audited, never targeting Moss, never
///   relaxing destructive `AlwaysGated` actions or taint Step-Up gates).
fn action_needs_consent_for_slot(action: &Action, mode: MossMode, slot: &Slot) -> bool {
    action.needs_consent_in(mode)
        || (mode == MossMode::Steward && matches!(action, Action::Name(..)) && slot.name.is_some())
}

/// Type `/rename <name>` into the session, only while it is idle with an
/// empty input; then record the name and rename its tmux session.
fn name_it(registry: &Registry, slot: &Slot, name: &str) -> Result<String> {
    let Some(handle) = slot.resolved_host_handle() else {
        bail!("it is not running in a managed terminal backend, so nothing can be typed into it");
    };
    let backend = AnyHostBackend::for_handle(&handle, Duration::from_secs(5))?;
    let in_turn = slot.busy
        || slot
            .transcript_path
            .as_deref()
            .and_then(|p| moss_core::transcript::turn_open(Path::new(p)))
            == Some(true);
    let mut pane = SessionPane {
        backend,
        handle,
        scratch_dir: store_dir::state_dir(),
    };
    let ready = !in_turn && pane.screen().is_ok_and(|s| inbox::input_empty(&s));
    if !ready {
        return Err(
            Busy("it is busy or something is typed in it; try again when it is idle").into(),
        );
    }
    match inbox::type_exactly(&mut pane, &format!("/rename {name}")) {
        Typed::Sent { .. } => {}
        Typed::Failed(e) | Typed::Stuck(e) => bail!("/rename did not go in: {e}"),
    }
    registry.set_name(&slot.slot_id, name)?;
    let mut named = slot.clone();
    named.name = Some(name.to_string());
    super::hook::sync_tmux_name_of(registry, &named)?;
    Ok(format!("named {name}"))
}

/// End a running session: closed first (never offered for restore), then
/// its tmux session and any SIGHUP-ignoring pane process.
fn end(registry: &Registry, slot: &Slot) -> Result<String> {
    super::end::end_slot(registry, slot)?;
    Ok("ended".into())
}

/// A user session's pane, for typing `/rename`.
struct SessionPane {
    backend: AnyHostBackend,
    handle: HostHandle,
    scratch_dir: PathBuf,
}

impl Pane for SessionPane {
    fn paste(&mut self, text: &str) -> Result<(), String> {
        let buffer = format!("cc-moss-act-{}", std::process::id());
        self.backend
            .send_text(
                &self.handle,
                text,
                &SendTextOptions {
                    mode: SendTextMode::BracketedPaste,
                    scratch_dir: Some(&self.scratch_dir),
                    buffer_name: Some(&buffer),
                },
            )
            .map_err(|e| format!("{e:#}"))
    }
    fn screen(&mut self) -> Result<String, String> {
        self.backend
            .capture(
                &self.handle,
                HostCaptureOptions {
                    escape_sequences: true,
                    tail_lines: None,
                },
            )
            .map_err(|e| format!("{e:#}"))
    }
    fn key(&mut self, key: &str) -> Result<(), String> {
        self.backend
            .send_key(&self.handle, key)
            .map_err(|e| format!("{e:#}"))
    }
    fn wait(&mut self, how_long: Duration) {
        std::thread::sleep(how_long);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use moss_core::trash::Trash;

    #[test]
    fn act_spends_the_go_ahead_only_when_done() {
        let spent = std::cell::Cell::new(0);
        let busy: Result<String> = Err(Busy("busy").into());
        assert_eq!(settle(busy, || spent.set(spent.get() + 1)).0, "skipped");
        let failed: Result<String> = Err(anyhow::anyhow!("restore: no"));
        assert_eq!(settle(failed, || spent.set(spent.get() + 1)).0, "failed");
        assert_eq!(spent.get(), 0, "a busy or failed action keeps the go-ahead");
        assert_eq!(
            settle(Ok("ended".into()), || spent.set(spent.get() + 1)).0,
            "done"
        );
        assert_eq!(spent.get(), 1);
    }

    fn slot(id: &str, name: &str, role: Option<&str>) -> Slot {
        Slot {
            slot_id: id.into(),
            agent: "claude".into(),
            session_id: format!("{id}-0000-1111"),
            session_ids: vec![],
            name: Some(name.into()),
            cwd: "/work".into(),
            pid: None,
            pid_start: None,
            tmux: None,
            status: Status::Interrupted,
            end_reason: None,
            notes: Default::default(),
            launch_args: vec![],
            transcript_path: None,
            busy: false,
            attention: None,
            last_prompt: None,
            restore_started_at_ms: None,
            role: role.map(String::from),
            created_at_ms: 0,
            last_active_at_ms: 0,
            ended_at_ms: None,
            archived_at_ms: None,
            archived_by: None,
            provider_started: None,
            provider_seen_keys: None,
            osc_state: None,
            osc_updated_at_ms: None,
            backend: moss_core::host::BackendKind::Tmux,
            host_handle: None,
            context_usage: None,
            stop_notify_muted: false,
        }
    }

    fn as_recorded(s: &Slot) -> Status {
        s.status
    }

    #[test]
    fn act_never_follows_a_linked_actions_folder() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        let home = moss::home_dir(&state);
        std::fs::create_dir_all(&home).unwrap();
        // Somewhere else, full of things that look like requests.
        let elsewhere = dir.path().join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        let request = r#"{"schema":1,"id":"x","at":"t","action":"setup-fix","args":[]}"#;
        std::fs::write(elsewhere.join("0000000000001-aaaaaa.json"), request).unwrap();
        std::fs::write(elsewhere.join("keep.json"), "{}").unwrap();
        symlink(&elsewhere, home.join("actions")).unwrap();
        let mut hands = Hands::new(&state, "/nonexistent/cc-moss");
        hands.tick(Instant::now(), true, &|_| {});
        assert!(elsewhere.join("0000000000001-aaaaaa.json").exists());
        assert!(elsewhere.join("keep.json").exists());
        assert!(!elsewhere.join("0000000000001-aaaaaa.result.json").exists());
        let meta = std::fs::symlink_metadata(home.join("actions")).unwrap();
        assert!(
            meta.file_type().is_dir(),
            "the link was replaced by a folder"
        );
        // A link inside the folder is not a request either.
        std::fs::write(dir.path().join("target.json"), request).unwrap();
        symlink(
            dir.path().join("target.json"),
            home.join("actions/0000000000002-bbbbbb.json"),
        )
        .unwrap();
        hands.next = Instant::now();
        hands.tick(Instant::now(), true, &|_| {});
        assert!(dir.path().join("target.json").exists());
        assert!(!home
            .join("actions/0000000000002-bbbbbb.result.json")
            .exists());
    }

    #[test]
    fn act_takes_only_whole_requests_one_at_a_time() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        let actions = moss::home_dir(&state).join("actions");
        std::fs::create_dir_all(&actions).unwrap();
        // Half written: left alone.
        std::fs::write(actions.join("0000000000001-aaaaaa.tmp"), "{\"schema\":1,").unwrap();
        for id in ["0000000000002-aaaaaa", "0000000000003-aaaaaa"] {
            std::fs::write(
                actions.join(format!("{id}.json")),
                format!(
                    r#"{{"schema":1,"id":"{id}","at":"t","action":"forget","args":["nobody"]}}"#
                ),
            )
            .unwrap();
        }
        let mut hands = Hands::new(&state, "/nonexistent/cc-moss");
        hands.tick(Instant::now(), false, &|_| {});
        assert!(actions.join("0000000000001-aaaaaa.tmp").exists());
        // One per go: the daemon's loop is never held up by a queue.
        assert!(actions.join("0000000000002-aaaaaa.result.json").exists());
        assert!(!actions.join("0000000000003-aaaaaa.result.json").exists());
        // Old results go.
        let old = actions.join("0000000000002-aaaaaa.result.json");
        let hour_ago = std::time::SystemTime::now() - Duration::from_secs(2 * 3600);
        std::fs::File::options()
            .write(true)
            .open(&old)
            .unwrap()
            .set_modified(hour_ago)
            .unwrap();
        hands.next = Instant::now();
        hands.tick(Instant::now(), false, &|_| {});
        assert!(!old.exists(), "results over an hour old are cleared");
        assert!(actions.join("0000000000003-aaaaaa.result.json").exists());
    }

    #[test]
    fn act_refuses_moss() {
        let mut moss = slot("m", "Moss", Some("moss"));
        moss.status = Status::Running;
        let slots = vec![moss];
        for action in [
            Action::End("Moss".into()),
            Action::Name("Moss".into(), "x".into()),
            Action::SyncName("Moss".into()),
            Action::Forget("Moss".into()),
            Action::Restore("Moss".into()),
            Action::Inspect {
                session: "Moss".into(),
                lines: 30,
            },
            Action::Unarchive("Moss".into()),
            Action::Note("Moss".into(), "hi".into()),
            Action::RestartCancel("Moss".into()),
            Action::Restart("Moss".into()),
            Action::Adopt("Moss".into()),
            Action::Send("Moss".into(), "hello".into()),
        ] {
            assert!(
                matches!(
                    check(&action, &slots, &as_recorded, &|_| true),
                    Check::Refuse(_)
                ),
                "{action:?}"
            );
        }
    }

    #[test]
    fn act_skips_a_changed_session() {
        // Restored by the user meanwhile: no second restore, no forgetting.
        let mut api = slot("a", "api", None);
        api.status = Status::Running;
        let slots = vec![api];
        for action in [Action::Restore("api".into()), Action::Forget("api".into())] {
            assert!(
                matches!(
                    check(&action, &slots, &as_recorded, &|_| false),
                    Check::Skip(_)
                ),
                "{action:?}"
            );
        }
        // Its folder came back: not "gone".
        let slots = vec![slot("b", "web", None)];
        assert!(matches!(
            check(
                &Action::ForgetGone("web".into()),
                &slots,
                &as_recorded,
                &|_| false
            ),
            Check::Skip(_)
        ));
        assert!(matches!(
            check(
                &Action::ForgetGone("web".into()),
                &slots,
                &as_recorded,
                &|_| true
            ),
            Check::Go(_)
        ));
        // Ended already: nothing to end.
        let slots = vec![slot("c", "docs", None)];
        assert!(matches!(
            check(&Action::End("docs".into()), &slots, &as_recorded, &|_| {
                false
            }),
            Check::Skip(_)
        ));
        // Not there at all.
        assert!(matches!(
            check(&Action::End("nope".into()), &slots, &as_recorded, &|_| {
                false
            }),
            Check::Refuse(_)
        ));
    }

    #[test]
    fn act_restore_allows_interrupted_and_closed_while_skipping_running_and_archived() {
        // 1. Interrupted (unarchived) -> Go.
        let mut interrupted = slot("s-int", "worker-int", None);
        interrupted.status = Status::Interrupted;
        let slots = vec![interrupted];
        assert!(matches!(
            check(
                &Action::Restore("worker-int".into()),
                &slots,
                &as_recorded,
                &|_| false
            ),
            Check::Go(_)
        ));

        // 2. Closed (unarchived) -> Go for Restore, still Skip for Forget.
        let mut closed = slot("s-cls", "worker-cls", None);
        closed.status = Status::Closed;
        let slots = vec![closed];
        assert!(matches!(
            check(
                &Action::Restore("worker-cls".into()),
                &slots,
                &as_recorded,
                &|_| false
            ),
            Check::Go(_)
        ));
        assert!(matches!(
            check(
                &Action::Forget("worker-cls".into()),
                &slots,
                &as_recorded,
                &|_| false
            ),
            Check::Skip(_)
        ));

        // 3. Running -> Skip with clear human reason.
        let mut running = slot("s-run", "worker-run", None);
        running.status = Status::Running;
        let slots = vec![running];
        match check(
            &Action::Restore("worker-run".into()),
            &slots,
            &as_recorded,
            &|_| false,
        ) {
            Check::Skip(why) => assert_eq!(why, "it is running again"),
            other => panic!("expected Skip for running slot, got {other:?}"),
        }

        // 4. Archived (Interrupted or Closed) -> Skip with clear unarchive hint.
        for st in [Status::Interrupted, Status::Closed] {
            let mut archived = slot("s-arc", "worker-arc", None);
            archived.status = st;
            archived.archived_at_ms = Some(1_700_000_000_000);
            let slots = vec![archived];
            match check(
                &Action::Restore("worker-arc".into()),
                &slots,
                &as_recorded,
                &|_| false,
            ) {
                Check::Skip(why) => assert_eq!(why, "it is archived; unarchive it first"),
                other => panic!("expected Skip for archived {st:?} slot, got {other:?}"),
            }
        }
    }

    fn said(id: &str, from: &str, at: i64, buttons: &[&str]) -> Line {
        Line {
            buttons: buttons.iter().map(|b| b.to_string()).collect(),
            ..Line::message(id, &rfc3339(at), from, "x")
        }
    }

    fn proposed(id: &str, at: i64, buttons: &[&str], proposals: &[(&str, &str, &[&str])]) -> Line {
        Line {
            proposals: proposals
                .iter()
                .map(|(action, slot, yes)| chat::Proposal {
                    action: action.to_string(),
                    slot_id: slot.to_string(),
                    yes: yes.iter().map(|y| y.to_string()).collect(),
                })
                .collect(),
            ..said(id, chat::FROM_MOSS, at, buttons)
        }
    }

    fn you(id: &str, at: i64, text: &str) -> Line {
        Line::message(id, &rfc3339(at), chat::FROM_YOU, text)
    }

    #[test]
    fn act_consent_needs_the_users_yes_to_that_proposal() {
        let now = 1_800_000_000_000;
        let lines = vec![
            proposed(
                "q1",
                now - 60_000,
                &["全部找回", "不要"],
                &[
                    ("restore", "SLOT-A", &["全部找回"]),
                    ("restore", "SLOT-B", &["全部找回"]),
                ],
            ),
            you("y1", now - 30_000, "全部找回"),
            you("y2", now - 25_000, "不要"),
            said("q2", chat::FROM_MOSS, now - 20_000, &["Yes"]),
            you("y3", now - 10_000, "Yes"),
            proposed(
                "q3",
                now - 13 * 60_000,
                &["找回"],
                &[("restore", "SLOT-A", &["找回"])],
            ),
            you("old", now - 11 * 60_000, "找回"),
        ];
        let none = |_: &str| false;
        let ok = |because, action, slot| consent(&lines, Some(because), action, slot, now, &none);
        assert_eq!(ok("y1", "restore", "SLOT-A"), Ok(()));
        assert_eq!(
            ok("y1", "restore", "SLOT-B"),
            Ok(()),
            "one yes for each session it named"
        );
        assert!(ok("y2", "restore", "SLOT-A").is_err(), "不要 is no yes");
        assert!(
            ok("y1", "restore", "SLOT-C").is_err(),
            "a session the proposal didn't name"
        );
        assert!(
            ok("y1", "end", "SLOT-A").is_err(),
            "an action it didn't propose"
        );
        assert!(
            ok("y3", "restore", "SLOT-A").is_err(),
            "a reply to a message with no proposal"
        );
        assert!(ok("q1", "restore", "SLOT-A").is_err(), "Moss's own words");
        assert!(
            ok("forged", "restore", "SLOT-A").is_err(),
            "no such message"
        );
        assert!(ok("old", "restore", "SLOT-A").is_err(), "too old");
        assert!(consent(&lines, None, "restore", "SLOT-A", now, &none).is_err());
        // Used once.
        let used = |key: &str| key == consent_key("y1", "restore", "SLOT-A");
        assert!(consent(&lines, Some("y1"), "restore", "SLOT-A", now, &used).is_err());
        assert_eq!(
            consent(&lines, Some("y1"), "restore", "SLOT-B", now, &used),
            Ok(())
        );
    }

    #[test]
    fn archive_idle_refuses_on_an_unreadable_config() {
        let dir = tempfile::tempdir().unwrap();
        let r = Registry::open(&dir.path().join("registry.db")).unwrap();
        let (outcome, said) = archive_idle(dir.path(), &r, Err(anyhow::anyhow!("bad toml")));
        assert_eq!(outcome, "refused", "{said}");
        assert_eq!(
            archive_idle(dir.path(), &r, Ok(Config::default())).0,
            "done"
        );
    }

    #[test]
    fn act_parses_its_actions() {
        let a = |s: &[&str]| s.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(Action::parse("setup-fix", &[]), Ok(Action::SetupFix));
        assert_eq!(Action::parse("sync-names", &[]), Ok(Action::SyncNames));
        assert!(Action::parse("sync-names", &a(&["x"])).is_err());
        assert!(!Action::SyncNames.needs_consent());
        assert_eq!(
            Action::parse("name", &a(&["abc123", "webshop"])),
            Ok(Action::Name("abc123".into(), "webshop".into()))
        );
        assert!(Action::parse("name", &a(&["abc", "two\nlines"])).is_err());
        // Names that would look like another session's in a yes button.
        for hidden in ["ap\u{202E}i", "a\u{200B}pi", "api\u{2028}", "a\u{200D}pi"] {
            assert!(
                Action::parse("name", &a(&["abc", hidden])).is_err(),
                "{hidden:?}"
            );
        }
        assert!(Action::parse("name", &a(&["abc", "👩\u{200D}💻 notes"])).is_ok());
        assert!(Action::parse("dispatch", &a(&["x"])).is_err());
        assert!(Action::parse("restore", &[]).is_err());
        assert!(Action::Restore("x".into()).needs_consent());
        assert!(!Action::ForgetGone("x".into()).needs_consent());
        assert_eq!(
            Action::parse("purge-archived", &[]),
            Ok(Action::PurgeArchived)
        );
        assert!(Action::parse("purge-archived", &a(&["x"])).is_err());
        assert!(Action::parse("purge", &[]).is_err());
        assert!(Action::Purge("x".into()).needs_consent());
        assert!(Action::PurgeArchived.needs_consent());
        // Archiving one session is Moss's idea: the user says yes first
        // (purge-archived could otherwise follow right away).
        assert!(Action::Archive("x".into()).needs_consent());
        assert!(!Action::ArchiveIdle.needs_consent());
        assert_eq!(
            Action::Purge("x".into()).consent_tier(),
            ConsentTier::AlwaysGated
        );
        assert_eq!(
            Action::PurgeArchived.consent_tier(),
            ConsentTier::AlwaysGated
        );

        // New T3.1 safe auto-run actions
        assert_eq!(
            Action::parse("inspect", &a(&["api"])),
            Ok(Action::Inspect {
                session: "api".into(),
                lines: moss::inspect::DEFAULT_LINES,
            })
        );
        assert_eq!(
            Action::parse("inspect", &a(&["api", "--lines", "120"])),
            Ok(Action::Inspect {
                session: "api".into(),
                lines: moss::inspect::MAX_LINES,
            })
        );
        assert!(!Action::Inspect {
            session: "api".into(),
            lines: 30
        }
        .needs_consent());
        assert_eq!(
            Action::parse("unarchive", &a(&["api"])),
            Ok(Action::Unarchive("api".into()))
        );
        assert!(!Action::Unarchive("api".into()).needs_consent());
        assert_eq!(
            Action::parse("note", &a(&["api", "waiting", "on", "review"])),
            Ok(Action::Note("api".into(), "waiting on review".into()))
        );
        assert!(Action::parse("note", &a(&["api", "bad\nline"])).is_err());
        assert!(Action::parse("note", &a(&["api", &"x".repeat(241)])).is_err());
        assert!(!Action::Note("api".into(), "ok".into()).needs_consent());
        assert_eq!(
            Action::parse("restart-cancel", &a(&["api"])),
            Ok(Action::RestartCancel("api".into()))
        );
        assert!(!Action::RestartCancel("api".into()).needs_consent());

        // New T3.1 Steward-gated actions
        for (name, action) in [
            ("restart", Action::Restart("api".into())),
            ("adopt", Action::Adopt("api".into())),
        ] {
            assert_eq!(Action::parse(name, &a(&["api"])), Ok(action.clone()));
            assert!(action.needs_consent());
            assert_eq!(action.consent_tier(), ConsentTier::StewardGated);
        }
        assert_eq!(
            Action::parse("send", &a(&["api", "run", "tests"])),
            Ok(Action::Send("api".into(), "run tests".into()))
        );
        assert!(Action::parse("send", &a(&["api", "ctrl\x03c"])).is_err());
        assert!(Action::parse("send", &a(&["api", &"a".repeat(1001)])).is_err());
        assert_eq!(
            Action::Send("api".into(), "hi".into()).consent_tier(),
            ConsentTier::StewardGated
        );
        assert_eq!(
            Action::parse(
                "new",
                &a(&["/work/proj", "--agent", "agy", "--name", "demo"])
            ),
            Ok(Action::New {
                dir: "/work/proj".into(),
                agent: Some(AgentKind::Agy),
                name: Some("demo".into()),
            })
        );
        assert!(Action::parse("new", &a(&["/work/proj", "--agent", "bogus"])).is_err());
        assert_eq!(
            Action::New {
                dir: "/work/proj".into(),
                agent: None,
                name: None,
            }
            .consent_tier(),
            ConsentTier::StewardGated
        );
    }

    // ------------------------------------------------------------ purge

    /// A daemon's hands on a throwaway state dir, with a trash of its own.
    struct World {
        dir: tempfile::TempDir,
        hands: Hands,
    }

    impl World {
        fn new() -> World {
            Self::in_mode(MossMode::Steward)
        }

        fn in_mode(mode: MossMode) -> World {
            let dir = tempfile::tempdir().unwrap();
            let state = dir.path().join("state");
            std::fs::create_dir_all(moss::home_dir(&state)).unwrap();
            let mut hands = Hands::new(&state, "/nonexistent/cc-moss");
            hands.mode_override = Some(mode);
            hands.trash = Some(super::super::archive::Disposal {
                trash: Trash::Folder(dir.path().join("Trash")),
                claude_dirs: vec![dir.path().join("claude")],
            });
            World { dir, hands }
        }

        fn registry(&self) -> Registry {
            Registry::open(&self.hands.state.join("registry.db")).unwrap()
        }

        /// A session that ended, with a transcript; archived when asked.
        fn session(&self, name: &str, archived: bool) -> String {
            use moss_core::event::{Context, Event, StartSource};
            let transcript = self.transcript(name);
            std::fs::write(&transcript, "{}\n").unwrap();
            let mut r = self.registry();
            let ctx = Context {
                pid: None,
                pid_start: None,
                tmux: None,
                launch_args: None,
                provider: None,
                now_ms: 1_000,
            };
            r.apply(
                &moss_core::event::Event::Start {
                    source: StartSource::Startup,
                    session_id: format!("{name}-0000-1111"),
                    cwd: "/work".into(),
                    title: Some(name.into()),
                    transcript_path: Some(transcript.to_string_lossy().into_owned()),
                },
                &ctx,
            )
            .unwrap();
            r.apply(
                &Event::End {
                    session_id: format!("{name}-0000-1111"),
                    reason: moss_core::event::EndReason::Closed("prompt_input_exit".into()),
                },
                &ctx,
            )
            .unwrap();
            let id = self.id(name).unwrap();
            if archived {
                r.archive(std::slice::from_ref(&id), "you", &|_| false, 2_000)
                    .unwrap();
            }
            id
        }

        /// Where Claude Code keeps it: `<claude>/projects/<folder>/<id>.jsonl`.
        fn transcript(&self, name: &str) -> PathBuf {
            let dir = self.dir.path().join("claude/projects/-work");
            std::fs::create_dir_all(&dir).unwrap();
            dir.join(format!("{name}-0000-1111.jsonl"))
        }

        fn id(&self, name: &str) -> Option<String> {
            self.registry()
                .slots()
                .unwrap()
                .into_iter()
                .find(|s| s.name.as_deref() == Some(name))
                .map(|s| s.slot_id)
        }

        /// Moss proposed `action` for `slots` with `yes`, and the user
        /// answered `said`; the id of their answer.
        fn asked(&self, action: &str, slots: &[&str], yes: &str, said: &str) -> String {
            let home = moss::home_dir(&self.hands.state);
            let now = now_ms();
            let mut q = Line::message(
                &format!("q{now}"),
                &rfc3339(now - 2_000),
                chat::FROM_MOSS,
                "Delete them?",
            );
            q.buttons = vec![yes.to_string(), "Keep them".into()];
            q.proposals = slots
                .iter()
                .map(|slot| chat::Proposal {
                    action: action.into(),
                    slot_id: slot.to_string(),
                    yes: vec![yes.to_string()],
                })
                .collect();
            chat::append(&home, &q).unwrap();
            let id = format!("y{now}");
            chat::append(
                &home,
                &Line::message(&id, &rfc3339(now - 1_000), chat::FROM_YOU, said),
            )
            .unwrap();
            id
        }

        fn act(
            &self,
            action: &str,
            args: &[&str],
            because: Option<&str>,
        ) -> (&'static str, String) {
            let mode = self.hands.resolve_mode();
            self.hands.carry_out(
                &Request {
                    schema: 1,
                    id: "r".into(),
                    at: rfc3339(now_ms()),
                    action: action.into(),
                    args: args.iter().map(|a| a.to_string()).collect(),
                    because: because.map(String::from),
                },
                mode,
            )
        }

        fn in_trash(&self, name: &str) -> bool {
            self.dir
                .path()
                .join("Trash")
                .join(format!("{name}-0000-1111.jsonl"))
                .exists()
        }
    }

    #[test]
    fn purge_needs_your_yes() {
        let w = World::new();
        let api = w.session("api", true);
        let yes = "Delete 1 archived session";
        // No go-ahead, a "no", a yes to something else: nothing goes.
        assert_eq!(w.act("purge", &["api"], None).0, "refused");
        let no = w.asked("purge", &[&api], "Delete api", "Keep them");
        assert_eq!(w.act("purge", &["api"], Some(&no)).0, "refused");
        let no = w.asked("purge-archived", &[&api], yes, "Keep them");
        assert_eq!(w.act("purge-archived", &[], Some(&no)).0, "refused");
        let other = w.asked("forget", &[&api], "Stop offering api", "Stop offering api");
        assert_eq!(w.act("purge", &["api"], Some(&other)).0, "refused");
        assert_eq!(w.act("purge-archived", &[], Some(&other)).0, "refused");
        assert!(w.id("api").is_some(), "its records stay");
        assert!(w.transcript("api").exists(), "its transcript stays");
        // The user's tap on cc-moss's yes: done, once.
        let yes_id = w.asked("purge-archived", &[&api], yes, yes);
        let (outcome, said) = w.act("purge-archived", &[], Some(&yes_id));
        assert_eq!(outcome, "done", "{said}");
        assert!(w.id("api").is_none());
    }

    #[test]
    fn purge_moves_transcripts_to_trash() {
        let w = World::new();
        let api = w.session("api", true);
        let yes = w.asked("purge", &[&api], "Delete api", "Delete api");
        let (outcome, said) = w.act("purge", &["api"], Some(&yes));
        assert_eq!(outcome, "done", "{said}");
        assert!(w.id("api").is_none(), "its records are gone");
        assert!(!w.transcript("api").exists());
        assert!(w.in_trash("api"), "the transcript is in the Trash");
        assert!(
            w.registry()
                .events(Some(0), 100)
                .unwrap()
                .iter()
                .all(|e| e.slot_id != api),
            "its events are gone too"
        );
        // Once only.
        assert_ne!(w.act("purge", &["api"], Some(&yes)).0, "done");
    }

    #[test]
    fn purge_touches_only_archived() {
        let w = World::new();
        let old = w.session("old", true);
        let live = w.session("live", false);
        // Even a yes that (somehow) names a session in the list deletes
        // only what is archived.
        let yes = "Delete 2 archived sessions";
        let id = w.asked("purge-archived", &[&old, &live], yes, yes);
        // Archived after Moss asked: the yes never covered it.
        let late = w.session("late", true);
        let (outcome, said) = w.act("purge-archived", &[], Some(&id));
        assert_eq!(outcome, "done", "{said}");
        assert!(w.id("old").is_none());
        assert!(w.in_trash("old"));
        for name in ["live", "late"] {
            assert!(w.id(name).is_some(), "{name} stays");
            assert!(w.transcript(name).exists(), "{name}'s transcript stays");
        }
        // Asked by name, a session in the list is not deleted either.
        let id = w.asked("purge", &[&live], "Delete live", "Delete live");
        assert_eq!(w.act("purge", &["live"], Some(&id)).0, "skipped");
        // Each layer on its own refuses a session that is not archived.
        let bin = super::super::archive::Disposal {
            trash: Trash::Folder(w.dir.path().join("Trash")),
            claude_dirs: vec![w.dir.path().join("claude")],
        };
        let done =
            super::super::archive::purge(&w.registry(), std::slice::from_ref(&live), &bin).unwrap();
        assert!(done.removed.is_empty() && done.trashed.is_empty());
        assert!(w.registry().purge(&[live.clone(), late.clone()]).unwrap() == [late.clone()]);
        assert!(w.id("live").is_some());
        assert!(w.transcript("live").exists());
    }

    #[test]
    fn host_mode_relaxes_steward_gated_but_still_gates_purge_and_writes_mode_in_audit() {
        // ConsentTier behavior across Steward vs Host mode (Q1 = A).
        for action in [
            Action::Restore("api".into()),
            Action::Forget("api".into()),
            Action::End("api".into()),
            Action::Archive("api".into()),
            Action::Restart("api".into()),
            Action::Adopt("api".into()),
            Action::Send("api".into(), "hi".into()),
            Action::New {
                dir: "/work".into(),
                agent: None,
                name: None,
            },
        ] {
            assert!(
                action.needs_consent_in(MossMode::Steward),
                "{action:?} must need consent in Steward"
            );
            assert!(
                !action.needs_consent_in(MossMode::Host),
                "{action:?} must NOT need consent in Host"
            );
        }
        for action in [Action::Purge("api".into()), Action::PurgeArchived] {
            assert!(action.needs_consent_in(MossMode::Steward));
            assert!(
                action.needs_consent_in(MossMode::Host),
                "{action:?} must STILL need consent in Host"
            );
        }

        // End-to-end Hands::tick in Host mode: `archive` runs without `--because`,
        // `purge` and `purge-archived` still refuse without `--because`, and every
        // audit.jsonl line records `"mode": "host"`.
        let mut w = World::in_mode(MossMode::Host);
        let api = w.session("api", false);
        let actions_dir = moss::home_dir(&w.hands.state).join("actions");
        std::fs::create_dir_all(&actions_dir).unwrap();

        // 1. StewardGated `archive` without `--because` succeeds in Host mode.
        std::fs::write(
            actions_dir.join("0000000000001-host01.json"),
            r#"{"schema":1,"id":"0000000000001-host01","at":"t","action":"archive","args":["api"]}"#,
        )
        .unwrap();
        w.hands.next = Instant::now();
        w.hands.tick(Instant::now(), true, &|_| {});
        let res1: Outcome = serde_json::from_str(
            &std::fs::read_to_string(actions_dir.join("0000000000001-host01.result.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(res1.outcome, "done", "{res1:?}");

        // 2. AlwaysGated `purge` without `--because` is STILL refused in Host mode!
        std::fs::write(
            actions_dir.join("0000000000002-host02.json"),
            r#"{"schema":1,"id":"0000000000002-host02","at":"t","action":"purge","args":["api"]}"#,
        )
        .unwrap();
        w.hands.next = Instant::now();
        w.hands.tick(Instant::now(), true, &|_| {});
        let res2: Outcome = serde_json::from_str(
            &std::fs::read_to_string(actions_dir.join("0000000000002-host02.result.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(res2.outcome, "refused", "{res2:?}");
        assert!(
            w.id("api").is_some(),
            "api must NOT be purged without consent"
        );

        // 3. AlwaysGated `purge-archived` without `--because` is STILL refused in Host mode!
        std::fs::write(
            actions_dir.join("0000000000003-host03.json"),
            r#"{"schema":1,"id":"0000000000003-host03","at":"t","action":"purge-archived","args":[]}"#,
        )
        .unwrap();
        w.hands.next = Instant::now();
        w.hands.tick(Instant::now(), true, &|_| {});
        let res3: Outcome = serde_json::from_str(
            &std::fs::read_to_string(actions_dir.join("0000000000003-host03.result.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(res3.outcome, "refused", "{res3:?}");

        // 4. With valid `--because`, `purge` succeeds in Host mode.
        let yes = w.asked("purge", &[&api], "Delete api", "Delete api");
        std::fs::write(
            actions_dir.join("0000000000004-host04.json"),
            serde_json::json!({
                "schema": 1,
                "id": "0000000000004-host04",
                "at": "t",
                "action": "purge",
                "args": ["api"],
                "because": yes,
            })
            .to_string(),
        )
        .unwrap();
        w.hands.next = Instant::now();
        w.hands.tick(Instant::now(), true, &|_| {});
        let res4: Outcome = serde_json::from_str(
            &std::fs::read_to_string(actions_dir.join("0000000000004-host04.result.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(res4.outcome, "done", "{res4:?}");
        assert!(w.id("api").is_none(), "api purged after explicit consent");

        // Every audit.jsonl line carries `"mode": "host"`.
        let audit_lines: Vec<serde_json::Value> =
            std::fs::read_to_string(audit_path(&w.hands.state))
                .unwrap()
                .lines()
                .map(|l| serde_json::from_str(l).unwrap())
                .collect();
        assert_eq!(audit_lines.len(), 4, "{audit_lines:?}");
        for line in &audit_lines {
            assert_eq!(line["mode"], "host", "missing mode in audit line: {line}");
        }
    }

    #[test]
    fn act_parses_delegation_flags_for_new_send_restore() {
        let a = |s: &[&str]| s.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let (action, meta) = Action::parse_with_delegation(
            "send",
            &a(&[
                "api",
                "run",
                "tests",
                "--origin-channel",
                "C0123456789",
                "--origin-thread",
                "1700000000.000100",
                "--summary",
                "Run API test suite",
            ]),
        )
        .unwrap();
        assert_eq!(action, Action::Send("api".into(), "run tests".into()));
        assert_eq!(meta.origin_channel.as_deref(), Some("C0123456789"));
        assert_eq!(meta.origin_thread.as_deref(), Some("1700000000.000100"));
        assert_eq!(meta.summary.as_deref(), Some("Run API test suite"));

        let (action, meta) = Action::parse_with_delegation(
            "new",
            &a(&[
                "/work/proj",
                "--agent",
                "claude",
                "--name",
                "demo",
                "--origin-channel=C0123456789",
                "--summary=Bootstrap project",
            ]),
        )
        .unwrap();
        assert_eq!(
            action,
            Action::New {
                dir: "/work/proj".into(),
                agent: Some(AgentKind::Claude),
                name: Some("demo".into()),
            }
        );
        assert_eq!(meta.origin_channel.as_deref(), Some("C0123456789"));
        assert_eq!(meta.origin_thread, None);
        assert_eq!(meta.summary.as_deref(), Some("Bootstrap project"));

        // Thread/summary without origin_channel is refused.
        assert!(Action::parse_with_delegation(
            "restore",
            &a(&["api", "--origin-thread", "1700000000.000100"]),
        )
        .is_err());

        // Unsupported action rejects delegation flags.
        assert!(Action::parse_with_delegation(
            "archive",
            &a(&["api", "--origin-channel", "C0123456789"]),
        )
        .is_err());
    }

    #[test]
    fn tainted_turn_blocks_steward_gated_and_sensitive_never_actions_until_step_up_approved() {
        let w = World::in_mode(MossMode::Host);
        let _api = w.session("api", false);
        step_up::record_turn_taint_for_plane(
            &w.hands.state,
            step_up::OWNER_MAIN_PLANE,
            &step_up::TurnTaint {
                turn_id: "turn-tainted-1".into(),
                plane: step_up::OWNER_MAIN_PLANE.into(),
                tainted_at_ms: now_ms(),
                sources: vec!["external_slack".into()],
            },
        )
        .unwrap();

        // ALL `ConsentTier::Never` actions (`setup-fix`, `find`, `inspect`,
        // `name`, `archive-idle`, `note`, `forget-gone`, `unarchive`,
        // `restart-cancel`, `sync-name`, `sync-names`) MUST require Step-Up
        // while tainted so registry metadata cannot be mutated without approval.
        for (action, args) in [
            ("setup-fix", vec![]),
            ("find", vec!["secret"]),
            ("inspect", vec!["api"]),
            ("name", vec!["api", "renamed"]),
            ("archive-idle", vec![]),
            ("note", vec!["api", "tainted note"]),
            ("forget-gone", vec!["api"]),
            ("unarchive", vec!["api"]),
            ("restart-cancel", vec!["api"]),
            ("sync-name", vec!["api"]),
            ("sync-names", vec![]),
        ] {
            let (outcome, msg) = w.act(action, &args, None);
            assert_eq!(outcome, "refused", "{action} must be refused: {msg}");
            assert!(
                msg.contains("step-up approval required"),
                "{action} must require step-up when tainted: {msg}"
            );
        }

        // Blocked while tainted even in Host mode, creating a pending Step-Up request.
        let (outcome, msg) = w.act("archive", &["api"], None);
        assert_eq!(outcome, "refused", "{msg}");
        assert!(msg.contains("step-up approval required"), "{msg}");

        let pending = StepUpStore::list_pending(&w.hands.state, now_ms()).unwrap();
        let req = pending
            .iter()
            .find(|r| r.action_summary == "moss act archive api")
            .expect("pending step-up for archive");
        assert_eq!(req.action_kind, StepUpActionKind::MossAct);

        // Once Owner approves, the exact same action succeeds and consumes the approval.
        StepUpStore::approve_verified(
            &w.hands.state,
            &req.id,
            Some(&req.digest_prefix()),
            "U0123456789",
            "U0123456789",
            now_ms(),
        )
        .unwrap();
        let (outcome2, msg2) = w.act("archive", &["api"], None);
        assert_eq!(outcome2, "done", "{msg2}");
    }

    #[test]
    fn ephemeral_session_grant_authorizes_steward_gated_act_and_consumes_single_use() {
        let w = World::in_mode(MossMode::Steward);
        let api = w.session("api", false);

        // Without `--because` or an ephemeral grant, Steward mode refuses `archive`.
        let (denied, msg) = w.act("archive", &["api"], None);
        assert_eq!(denied, "refused", "{msg}");

        // Grant single-use `ExternalAction("moss_act:archive")` to `api`.
        GrantStore::grant_capability(
            &w.hands.state,
            &api,
            GrantCapability::ExternalAction {
                action: "moss_act:archive".into(),
            },
            "U0OWNER1234",
            600,
            true,
            Some("allow one archive"),
            now_ms(),
        )
        .unwrap();

        let (ok, ok_msg) = w.act("archive", &["api"], None);
        assert_eq!(ok, "done", "{ok_msg}");

        // Unarchive so we can test replay: the single-use grant was atomically consumed!
        let (unarch, unarch_msg) = w.act("unarchive", &["api"], None);
        assert_eq!(unarch, "done", "{unarch_msg}");
        let (replay, replay_msg) = w.act("archive", &["api"], None);
        assert_eq!(
            replay, "refused",
            "single-use grant must not replay: {replay_msg}"
        );

        // Even with an ephemeral grant, `AlwaysGated` `purge` MUST NEVER bypass `--because`.
        let archived = w.session("old-arch", true);
        GrantStore::grant_capability(
            &w.hands.state,
            &archived,
            GrantCapability::ExternalAction {
                action: "moss_act:purge".into(),
            },
            "U0OWNER1234",
            600,
            false,
            None,
            now_ms(),
        )
        .unwrap();
        let (purge_res, purge_msg) = w.act("purge", &["old-arch"], None);
        assert_eq!(
            purge_res, "refused",
            "AlwaysGated purge must still require explicit consent: {purge_msg}"
        );
    }

    #[test]
    fn host_mode_moss_act_team_full_lifecycle() {
        let w = World::in_mode(MossMode::Host);
        let seed_live = |name: &str| -> String {
            use moss_core::event::{Context, Event, StartSource};
            let mut r = w.registry();
            let ctx = Context {
                pid: None,
                pid_start: None,
                tmux: None,
                launch_args: None,
                provider: None,
                now_ms: now_ms(),
            };
            r.apply(
                &Event::Start {
                    source: StartSource::Startup,
                    session_id: format!("{name}-live-0001"),
                    cwd: "/work/acme-api".into(),
                    title: Some(name.into()),
                    transcript_path: None,
                },
                &ctx,
            )
            .unwrap();
            w.id(name).unwrap()
        };
        let lead_id = seed_live("alpha-lead");
        let worker_id = seed_live("alpha-worker");
        let peer_id = seed_live("beta-peer");

        // 1. Enroll leader under moss.
        let (out, msg) = w.act(
            "team-enroll",
            &[
                "alpha-lead",
                "--parent",
                "moss",
                "--role",
                "leader",
                "--group",
                "acme-api",
            ],
            None,
        );
        assert_eq!(out, "done", "team-enroll leader failed: {msg}");

        // 2. Enroll worker under alpha-lead.
        let (out, msg) = w.act(
            "team-enroll",
            &[
                "alpha-worker",
                "--parent",
                "alpha-lead",
                "--role",
                "worker",
                "--group",
                "acme-api",
            ],
            None,
        );
        assert_eq!(out, "done", "team-enroll worker failed: {msg}");

        // 3. Enroll peer under moss.
        let (out, msg) = w.act(
            "team-enroll",
            &[
                "beta-peer",
                "--parent",
                "moss",
                "--role",
                "leader",
                "--group",
                "acme-web",
            ],
            None,
        );
        assert_eq!(out, "done", "team-enroll peer failed: {msg}");

        // 4. Reparent worker to beta-peer, update role and group (including flag forms!).
        let (out, msg) = w.act(
            "team-parent",
            &["alpha-worker", "--parent", "beta-peer"],
            None,
        );
        assert_eq!(out, "done", "team-parent failed: {msg}");
        let (out, msg) = w.act("team-role", &["alpha-worker", "--role", "reviewer"], None);
        assert_eq!(out, "done", "team-role failed: {msg}");
        let (out, msg) = w.act("team-group", &["alpha-worker", "--group", "acme-web"], None);
        assert_eq!(out, "done", "team-group failed: {msg}");

        let member = w.registry().team_member(&worker_id).unwrap().unwrap();
        assert_eq!(member.parent_slot_id.as_deref(), Some(peer_id.as_str()));
        assert_eq!(member.org_role.as_deref(), Some("reviewer"));
        assert_eq!(member.team_group.as_deref(), Some("acme-web"));

        // 5. Link and unlink alpha-lead <-> beta-peer.
        let (out, msg) = w.act(
            "team-link",
            &["alpha-lead", "beta-peer", "--note", "sync"],
            None,
        );
        assert_eq!(out, "done", "team-link failed: {msg}");
        assert_eq!(w.registry().team_links().unwrap().len(), 1);
        let (out, msg) = w.act("team-unlink", &["alpha-lead", "beta-peer"], None);
        assert_eq!(out, "done", "team-unlink failed: {msg}");
        assert_eq!(w.registry().team_links().unwrap().len(), 0);

        // 6. Unenroll worker.
        let (out, msg) = w.act("team-unenroll", &["alpha-worker"], None);
        assert_eq!(out, "done", "team-unenroll failed: {msg}");
        assert!(
            !w.registry()
                .team_member(&worker_id)
                .unwrap()
                .unwrap()
                .enrolled
        );
        assert!(
            w.registry()
                .team_member(&lead_id)
                .unwrap()
                .unwrap()
                .enrolled
        );
    }

    #[test]
    fn steward_mode_team_act_requires_consent_rejects_moss_peer_and_preserves_send_flags() {
        let w = World::in_mode(MossMode::Steward);
        let seed_live = |name: &str| -> String {
            use moss_core::event::{Context, Event, StartSource};
            let mut r = w.registry();
            let ctx = Context {
                pid: None,
                pid_start: None,
                tmux: None,
                launch_args: None,
                provider: None,
                now_ms: now_ms(),
            };
            r.apply(
                &Event::Start {
                    source: StartSource::Startup,
                    session_id: format!("{name}-st-0001"),
                    cwd: "/work/acme-api".into(),
                    title: Some(name.into()),
                    transcript_path: None,
                },
                &ctx,
            )
            .unwrap();
            w.id(name).unwrap()
        };
        let a_id = seed_live("alpha");
        let _b_id = seed_live("beta");

        // 1. Steward mode refuses `team-enroll` without `--because`.
        let (denied, _) = w.act("team-enroll", &["alpha", "--role", "leader"], None);
        assert_eq!(denied, "refused");

        // 2. With valid `--because` matching the proposal, `team-enroll` succeeds once and cannot replay.
        let yes = moss_core::moss::markers::yes_label("team-enroll", &["alpha".into()], false);
        let because_id = w.asked("team-enroll", &[&a_id], &yes, &yes);
        let (ok, msg) = w.act(
            "team-enroll",
            &["alpha", "--role", "leader"],
            Some(&because_id),
        );
        assert_eq!(ok, "done", "{msg}");
        let (replay, _) = w.act(
            "team-enroll",
            &["alpha", "--role", "worker"],
            Some(&because_id),
        );
        assert_eq!(replay, "refused", "used Steward consent must not replay");

        // 3. `team-link` and `team-unlink` refuse Moss as secondary target in `check()`.
        let mut moss_s = slot("m", "Moss", Some("moss"));
        moss_s.status = Status::Running;
        let mut a_s = slot("a", "alpha", None);
        a_s.status = Status::Running;
        let slots = vec![moss_s, a_s];
        assert!(matches!(
            check(
                &Action::TeamLink {
                    session_a: "alpha".into(),
                    session_b: "Moss".into(),
                    note: None,
                },
                &slots,
                &as_recorded,
                &|_| false,
            ),
            Check::Refuse(_)
        ));
        assert!(matches!(
            check(
                &Action::TeamUnlink("alpha".into(), "Moss".into()),
                &slots,
                &as_recorded,
                &|_| false,
            ),
            Check::Refuse(_)
        ));

        // 4. `extract_control_flags` never hijacks `--role` / `--parent` / `--note` inside `send`.
        let (clean, bec, wait) = extract_control_flags(
            "send",
            vec![
                "alpha".into(),
                "fix".into(),
                "--role".into(),
                "bug".into(),
                "--note".into(),
                "urgent".into(),
                "--because".into(),
                "y1".into(),
                "--wait".into(),
            ],
            None,
            false,
        )
        .unwrap();
        assert_eq!(bec.as_deref(), Some("y1"));
        assert!(wait);
        assert_eq!(
            Action::parse("send", &clean),
            Ok(Action::Send(
                "alpha".into(),
                "fix --role bug --note urgent".into()
            ))
        );
    }

    #[test]
    fn name_action_runs_directly_in_host_mode_and_gates_rename_only_in_steward_mode() {
        let named_slot = slot("slot-named", "api", None);
        let mut unnamed_slot = slot("slot-unnamed", "", None);
        unnamed_slot.name = None;
        let rename_action = Action::Name("api".into(), "api-clean".into());

        // Steward: unnamed assignment is free, renaming an already-named session is gated.
        assert!(!action_needs_consent_for_slot(
            &rename_action,
            MossMode::Steward,
            &unnamed_slot
        ));
        assert!(action_needs_consent_for_slot(
            &rename_action,
            MossMode::Steward,
            &named_slot
        ));

        // Host: both unnamed and already-named `name` run directly without `--because`.
        assert!(!action_needs_consent_for_slot(
            &rename_action,
            MossMode::Host,
            &unnamed_slot
        ));
        assert!(!action_needs_consent_for_slot(
            &rename_action,
            MossMode::Host,
            &named_slot
        ));

        // Destructive actions stay gated even in Host mode.
        assert!(action_needs_consent_for_slot(
            &Action::Purge("api".into()),
            MossMode::Host,
            &named_slot
        ));

        // End-to-end Hands::tick check: Steward refuses already-named rename without consent,
        // while Host bypasses the consent gate (and still refuses targeting Moss).
        let register_running =
            |w: &World, sid: &str, name: Option<&str>, is_moss: bool| -> String {
                use moss_core::event::{Context, Event, StartSource};
                let cwd = w.dir.path().join("proj");
                std::fs::create_dir_all(&cwd).unwrap();
                let mut r = w.registry();
                let ctx = Context {
                    pid: None,
                    pid_start: None,
                    tmux: None,
                    launch_args: None,
                    provider: None,
                    now_ms: now_ms(),
                };
                r.apply(
                    &Event::Start {
                        source: StartSource::Startup,
                        session_id: sid.into(),
                        cwd: cwd.to_string_lossy().into_owned(),
                        title: name.map(str::to_string),
                        transcript_path: None,
                    },
                    &ctx,
                )
                .unwrap();
                let slot_id = r
                    .slots()
                    .unwrap()
                    .into_iter()
                    .find(|s| s.session_id == sid)
                    .map(|s| s.slot_id)
                    .unwrap();
                if is_moss {
                    r.set_role(&slot_id, moss::ROLE).unwrap();
                }
                slot_id
            };

        let steward_world = World::in_mode(MossMode::Steward);
        register_running(&steward_world, "sid-s-named", Some("api"), false);
        let unnamed_slot_id = register_running(&steward_world, "sid-s-unnamed", None, false);
        let (steward_named_outcome, steward_named_msg) =
            steward_world.act("name", &["api", "api-clean"], None);
        assert_eq!(steward_named_outcome, "refused", "{steward_named_msg}");
        let (steward_unnamed_outcome, steward_unnamed_msg) =
            steward_world.act("name", &[&unnamed_slot_id, "proj"], None);
        assert_ne!(
            steward_unnamed_outcome, "refused",
            "unnamed session in Steward mode must pass consent gate (got: {steward_unnamed_msg})"
        );

        let host_world = World::in_mode(MossMode::Host);
        register_running(&host_world, "sid-h-named", Some("api"), false);
        register_running(&host_world, "sid-h-moss", Some("moss"), true);
        let (host_named_outcome, host_named_msg) =
            host_world.act("name", &["api", "api-clean"], None);
        assert_ne!(
            host_named_outcome, "refused",
            "already-named session in Host mode must pass consent gate (got: {host_named_msg})"
        );
        let (host_moss_outcome, host_moss_msg) = host_world.act("name", &["moss", "renamed"], None);
        assert_eq!(
            host_moss_outcome, "refused",
            "Host mode must still refuse targeting Moss: {host_moss_msg}"
        );
    }

    #[test]
    fn claude_md_and_agents_md_list_identical_moss_act_actions() {
        let bootstrap = include_str!("../../templates/moss/BOOTSTRAP.md.tmpl");
        let sessions = include_str!("../../templates/moss/skills/moss-sessions/SKILL.md");
        let team_gov =
            include_str!("../../templates/moss/skills/moss-sessions/references/team-governance.md");
        let doctor = include_str!("../../templates/moss/skills/moss-doctor/SKILL.md");
        let combined_skills = format!("{sessions}\n{team_gov}\n{doctor}");

        // Single-source bootstrap points to on-demand skills instead of duplicating full tables.
        for skill in [
            "moss-sessions",
            "moss-doctor",
            "moss-brain",
            "moss-profile",
            "moss-voice",
            "moss-evolve",
            "moss-slack-chat",
        ] {
            assert!(
                bootstrap.contains(skill),
                "BOOTSTRAP.md.tmpl missing pointer to {skill}"
            );
        }

        let canonical_actions = [
            "inspect",
            "unarchive",
            "note",
            "restart-cancel",
            "sync-names",
            "sync-name",
            "name",
            "forget-gone",
            "archive-idle",
            "setup-fix",
            "restore",
            "forget",
            "end",
            "archive",
            "restart",
            "adopt",
            "send",
            "new",
            "team-enroll",
            "team-unenroll",
            "team-parent",
            "team-role",
            "team-group",
            "team-link",
            "team-unlink",
            "team-handoff",
            "purge",
            "purge-archived",
        ];
        for action in canonical_actions {
            let needle = format!("`{action}`");
            assert!(
                combined_skills.contains(&needle),
                "moss-sessions/moss-doctor SSOT missing moss act action {needle}"
            );
        }
        assert!(
            team_gov.contains("Organization Chart Governance (`moss-team`)"),
            "moss-sessions/references/team-governance.md missing moss-team governance heading"
        );
    }

    #[test]
    fn parse_and_gate_team_handoff_action() {
        let args: Vec<String> = [
            "alpha-lead",
            "alpha-lead2",
            "--agent",
            "agy",
            "--prompt-file",
            "/tmp/handoff.md",
            "--force-archive-old",
            "--bypass",
            "--no-copy-peers",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        let parsed = Action::parse("team-handoff", &args).unwrap();
        assert_eq!(parsed.consent_tier(), ConsentTier::StewardGated);
        assert!(parsed.needs_consent_in(MossMode::Steward));
        assert!(!parsed.needs_consent_in(MossMode::Host));
        assert_eq!(parsed.session(), Some("alpha-lead"));
        assert!(moss_core::moss::markers::CONSENT_ACTIONS.contains(&"team-handoff"));

        // Conflicting `--safe` + `--bypass` or `--prompt` + `--prompt-file` are rejected.
        assert!(Action::parse(
            "team-handoff",
            &["a".into(), "b".into(), "--safe".into(), "--bypass".into()]
        )
        .is_err());
        assert!(Action::parse(
            "team-handoff",
            &[
                "a".into(),
                "b".into(),
                "--prompt".into(),
                "hi".into(),
                "--prompt-file".into(),
                "/tmp/x".into(),
            ]
        )
        .is_err());
    }

    #[test]
    fn hands_background_offload_runs_off_main_loop_and_preserves_ordering() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        let actions = moss::home_dir(&state).join("actions");
        std::fs::create_dir_all(&actions).unwrap();

        for id in ["0000000000001-bg01", "0000000000002-bg02"] {
            std::fs::write(
                actions.join(format!("{id}.json")),
                format!(
                    r#"{{"schema":1,"id":"{id}","at":"t","action":"forget","args":["nobody"]}}"#
                ),
            )
            .unwrap();
        }

        let mut hands = Hands::new_background(&state, "/nonexistent/cc-moss");
        hands.mode_override = Some(MossMode::Host);
        let logs = std::cell::RefCell::new(Vec::<String>::new());
        let log_fn = |line: &str| logs.borrow_mut().push(line.to_string());

        // First tick claims ONLY the first request and returns promptly.
        let t0 = Instant::now();
        hands.tick(t0, true, &log_fn);
        assert!(!actions.join("0000000000001-bg01.json").exists());
        assert!(actions.join("0000000000002-bg02.json").exists());

        // Wait until the first worker finishes, then tick again to reap + dispatch the second.
        let deadline = Instant::now() + Duration::from_secs(5);
        while !actions.join("0000000000001-bg01.result.json").exists() {
            assert!(
                Instant::now() < deadline,
                "first background action timed out"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        // Reap #1 and dispatch #2.
        hands.next = Instant::now();
        let mut ticks = 0;
        while !actions.join("0000000000002-bg02.result.json").exists() {
            assert!(
                Instant::now() < deadline,
                "second background action timed out"
            );
            hands.next = Instant::now();
            hands.tick(Instant::now(), true, &log_fn);
            ticks += 1;
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(ticks >= 1);
        hands.shutdown(&log_fn);
        assert!(
            logs.borrow().len() >= 2,
            "expected both actions logged: {:?}",
            logs.borrow()
        );
    }

    #[test]
    fn record_delegation_auto_inherits_active_slack_target() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        let home = moss::home_dir(&state);
        std::fs::create_dir_all(&home).unwrap();
        let hands = Hands::new(&state, "/nonexistent/cc-moss");

        // Without active-slack-target and without explicit origin_channel -> returns None.
        assert!(hands
            .record_delegation(
                "slot-01",
                Some("worker-a".into()),
                None,
                "send",
                &DelegationMeta::default(),
            )
            .is_none());

        // Write active-slack-target.json -> record_delegation inherits channel + thread automatically.
        moss_core::moss::progress::write_active_target(
            &home,
            &moss_core::moss::progress::ActiveSlackTarget {
                schema: moss_core::moss::progress::PROGRESS_SCHEMA,
                msg_id: "m-auto-1".into(),
                channel_id: "D0OWNER01".into(),
                thread_ts: "1733000111.000200".into(),
                updated_at_ms: now_ms(),
            },
        )
        .unwrap();

        let del_id = hands
            .record_delegation(
                "slot-01",
                Some("worker-a".into()),
                Some("%7".into()),
                "send",
                &DelegationMeta::default(),
            )
            .expect("should auto-inherit active Slack target");
        let tasks = DelegationRegistry::list_all(&state).unwrap();
        let saved = tasks.iter().find(|t| t.id == del_id).unwrap();
        assert_eq!(saved.origin_channel, "D0OWNER01");
        assert_eq!(saved.origin_thread_ts.as_deref(), Some("1733000111.000200"));
    }

    #[test]
    fn d1_enrolled_local_taint_exempts_inspect_find_send_while_blocking_destructive_and_external() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        let home = moss::home_dir(&state);
        std::fs::create_dir_all(&home).unwrap();
        let mut registry = Registry::open(&state.join("registry.db")).unwrap();
        let now = now_ms();
        registry
            .apply(
                &moss_core::event::Event::Start {
                    source: moss_core::event::StartSource::Startup,
                    session_id: "sess-enrolled-1".into(),
                    cwd: "/work/enrolled-1".into(),
                    title: Some("worker-a".into()),
                    transcript_path: None,
                },
                &moss_core::event::Context {
                    now_ms: now,
                    pid: Some(std::process::id()),
                    pid_start: None,
                    tmux: None,
                    launch_args: None,
                    provider: None,
                },
            )
            .unwrap();
        let enrolled_id = registry.slots().unwrap()[0].slot_id.clone();
        registry
            .team_enroll(
                &enrolled_id,
                Some("moss"),
                Some("worker"),
                Some("core"),
                now,
            )
            .unwrap();
        let hands = Hands::new(&state, "/nonexistent/cc-moss");

        let mk_req = |action: &str, args: Vec<&str>| Request {
            schema: 1,
            id: "req-d1".into(),
            at: rfc3339(now),
            action: action.into(),
            args: args.into_iter().map(String::from).collect(),
            because: None,
        };

        let inspect_act = Action::Inspect {
            session: "worker-a".into(),
            lines: 20,
        };
        let find_act = Action::Find("panic".into());
        let send_act = Action::Send("worker-a".into(), "status?".into());
        let end_act = Action::End("worker-a".into());
        let purge_act = Action::Purge("worker-a".into());

        // 1. External Slack taint MUST STILL block Inspect, Find, Send, End, and Purge.
        step_up::record_turn_taint_for_plane(
            &state,
            step_up::OWNER_MAIN_PLANE,
            &step_up::TurnTaint {
                turn_id: "turn-ext".into(),
                plane: step_up::OWNER_MAIN_PLANE.into(),
                tainted_at_ms: now,
                sources: vec!["slack:C0TEAM001".into()],
            },
        )
        .unwrap();
        assert!(hands
            .check_step_up(
                &mk_req("inspect", vec!["worker-a"]),
                &inspect_act,
                &DelegationMeta::default()
            )
            .is_err());
        assert!(hands
            .check_step_up(
                &mk_req("find", vec!["panic"]),
                &find_act,
                &DelegationMeta::default()
            )
            .is_err());
        assert!(hands
            .check_step_up(
                &mk_req("send", vec!["worker-a", "status?"]),
                &send_act,
                &DelegationMeta::default()
            )
            .is_err());

        // 2. Purely enrolled local delegation/session taint EXEMPTs Inspect, Find, and Send,
        //    while STILL strictly Step-Up gating destructive End and Purge!
        step_up::record_turn_taint_for_plane(
            &state,
            step_up::OWNER_MAIN_PLANE,
            &step_up::TurnTaint {
                turn_id: "turn-enrolled".into(),
                plane: step_up::OWNER_MAIN_PLANE.into(),
                tainted_at_ms: now,
                sources: vec![
                    format!("enrolled_delegation:del-1:{enrolled_id}"),
                    format!("enrolled_session:{enrolled_id}"),
                ],
            },
        )
        .unwrap();
        assert!(hands
            .check_step_up(
                &mk_req("inspect", vec!["worker-a"]),
                &inspect_act,
                &DelegationMeta::default()
            )
            .is_ok());
        assert!(hands
            .check_step_up(
                &mk_req("find", vec!["panic"]),
                &find_act,
                &DelegationMeta::default()
            )
            .is_ok());
        assert!(hands
            .check_step_up(
                &mk_req("send", vec!["worker-a", "status?"]),
                &send_act,
                &DelegationMeta::default()
            )
            .is_ok());
        assert!(hands
            .check_step_up(
                &mk_req("end", vec!["worker-a"]),
                &end_act,
                &DelegationMeta::default()
            )
            .is_err());
        assert!(hands
            .check_step_up(
                &mk_req("purge", vec!["worker-a"]),
                &purge_act,
                &DelegationMeta::default()
            )
            .is_err());

        // 3. Mixed taint (enrolled local + external Slack) MUST remain fail-closed for Inspect & Send!
        step_up::record_turn_taint_for_plane(
            &state,
            step_up::OWNER_MAIN_PLANE,
            &step_up::TurnTaint {
                turn_id: "turn-mixed".into(),
                plane: step_up::OWNER_MAIN_PLANE.into(),
                tainted_at_ms: now,
                sources: vec![
                    "enrolled_session:slot-enrolled-1".into(),
                    "slack:C0TEAM001".into(),
                ],
            },
        )
        .unwrap();
        assert!(hands
            .check_step_up(
                &mk_req("inspect", vec!["worker-a"]),
                &inspect_act,
                &DelegationMeta::default()
            )
            .is_err());
        assert!(hands
            .check_step_up(
                &mk_req("send", vec!["worker-a", "status?"]),
                &send_act,
                &DelegationMeta::default()
            )
            .is_err());

        // 4. Unenrolled local session taint MUST NOT be exempted!
        step_up::record_turn_taint_for_plane(
            &state,
            step_up::OWNER_MAIN_PLANE,
            &step_up::TurnTaint {
                turn_id: "turn-unenrolled".into(),
                plane: step_up::OWNER_MAIN_PLANE.into(),
                tainted_at_ms: now,
                sources: vec!["enrolled_session:slot-unmanaged".into()],
            },
        )
        .unwrap();
        assert!(hands
            .check_step_up(
                &mk_req("inspect", vec!["worker-a"]),
                &inspect_act,
                &DelegationMeta::default()
            )
            .is_err());
    }
}
