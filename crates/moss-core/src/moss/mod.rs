//! Moss: the resident Claude Code session the daemon keeps alive. Where it
//! lives, what it is called, and what the daemon records about it. Starting
//! it (tmux) is the binary's job; the rules are here.

pub mod account;
pub mod act;
pub mod chat;
pub mod digest;
pub mod dir;
pub mod dream;
pub mod evolution;
pub mod feedback;
pub mod grants;
pub mod guard;
pub mod home;
pub mod inbox;
pub mod inspect;
pub mod keeper;
pub mod markers;
pub mod orchestrator;
pub mod progress;
pub mod reply;
pub mod slash;
pub mod tcc;
pub mod topic_share;

use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The tmux server Moss has to itself (`tmux -L`). A protocol literal.
pub const SOCKET: &str = "cc-moss-moss";

/// Its tmux session's name on that server, when it is started. Moss is
/// recognised by [`ROLE_OPTION`], not by this name: a session renamed by
/// hand is still Moss.
pub const SESSION: &str = "moss";

/// The tmux user option set on Moss's session, to [`ROLE`].
pub const ROLE_OPTION: &str = "@cc-moss-role";

/// Set for Moss's Claude Code to the session id the daemon started it
/// with: only the session with that id is recorded as Moss, whatever else
/// inherits [`ROLE_ENV`].
pub const SESSION_ENV: &str = "CC_MOSS_MOSS_SESSION";

/// The registry role of Moss's sessions, and `ls --json`'s `role`.
pub const ROLE: &str = "moss";

/// Set for Moss's agent (and so for its hooks) to [`ROLE`].
pub const ROLE_ENV: &str = "CC_MOSS_ROLE";

/// Set for Moss's agent (and so for its hooks) to its backend (`claude` or `agy`).
pub const BACKEND_ENV: &str = "CC_MOSS_MOSS_BACKEND";

/// `<state>/moss/`.
pub fn home_dir(state: &Path) -> PathBuf {
    state.join("moss")
}

/// `<state>/daemon/moss.json`: outside Moss's home, which Moss may write.
pub fn status_path(state: &Path) -> PathBuf {
    crate::daemon::Paths::new(state).dir.join("moss.json")
}

/// What the daemon says about the Moss it looks after.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stored {
    pub schema: u32,
    /// When this Moss was started, Unix milliseconds.
    pub started_ms: i64,
    /// Restarts after it died, since it was switched on.
    pub restarts: u32,
    /// The session id it was started with (Claude), or empty until registered (AGY).
    pub session_id: String,
    /// Which assistant backend runs this Moss (`claude` by default for older files).
    #[serde(default)]
    pub backend: crate::agent::AgentKind,
    /// Permission mode this Moss was started in (`steward` by default for older files).
    #[serde(default)]
    pub mode: crate::config::MossMode,
}

pub fn read(path: &Path) -> Option<Stored> {
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

/// Replace the file in one step.
pub fn write(path: &Path, stored: &Stored) -> io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let tmp = path.with_extension(format!("json.{}.tmp", std::process::id()));
    let text = serde_json::to_string_pretty(stored).map_err(io::Error::other)?;
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .mode(0o600)
        .open(&tmp)?;
    file.write_all(text.as_bytes())?;
    file.write_all(b"\n")?;
    drop(file);
    std::fs::rename(&tmp, path)
}

/// `<state>/daemon/moss-error.txt`: why the last start failed, until one
/// succeeds or Moss is stopped.
pub fn error_path(state: &Path) -> PathBuf {
    crate::daemon::Paths::new(state).dir.join("moss-error.txt")
}

pub fn write_error(state: &Path, message: &str) -> io::Result<()> {
    let text: String = message
        .lines()
        .next()
        .unwrap_or("")
        .chars()
        .take(300)
        .collect();
    crate::moss::home::write_if_changed(&error_path(state), &format!("{text}\n")).map(|_| ())
}

pub fn read_error(state: &Path) -> Option<String> {
    std::fs::read_to_string(error_path(state))
        .ok()
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
}

/// `<state>/daemon/moss-blocked.json`: there while Moss's Claude Code waits
/// on a choice it can't get past by itself ([`reply::blocking_dialog`]),
/// written by the daemon after a few seconds of it.
pub fn blocked_path(state: &Path) -> PathBuf {
    crate::daemon::Paths::new(state)
        .dir
        .join("moss-blocked.json")
}

/// What Moss is stuck on: `moss status --json`'s `blocked`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Blocked {
    /// [`reply::Dialog::as_str`].
    pub kind: String,
    /// Since when, RFC 3339.
    pub since: String,
}

pub fn read_blocked(state: &Path) -> Option<Blocked> {
    serde_json::from_str(&std::fs::read_to_string(blocked_path(state)).ok()?).ok()
}

pub fn write_blocked(state: &Path, blocked: &Blocked) -> io::Result<()> {
    let text = serde_json::to_string(blocked).map_err(io::Error::other)?;
    crate::moss::home::write_if_changed(&blocked_path(state), &format!("{text}\n")).map(|_| ())
}

/// `<state>/daemon/moss-account.txt`: the account kind as the daemon (and
/// so Moss) sees it.
pub fn account_path(state: &Path) -> PathBuf {
    crate::daemon::Paths::new(state)
        .dir
        .join("moss-account.txt")
}

pub fn clear_error(state: &Path) {
    let _ = remove(&error_path(state));
}

pub fn remove(path: &Path) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Live `moss-kube` operational snapshot attached to `moss status --json` when
/// Moss runs in Host mode. Keeps the macOS Host status card self-contained in
/// a single CLI call without HTTP auth or reading `chat.jsonl`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KubeSnapshot {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot_avatar_path: Option<String>,
    #[serde(default)]
    pub slack_enabled: bool,
    #[serde(default)]
    pub slack_connected: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slack_workspace: Option<String>,
    #[serde(default)]
    pub slack_file_scopes_ready: bool,
    #[serde(default)]
    pub slack_keychain_locked: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slack_error: Option<String>,
    #[serde(default)]
    pub todos_doing: usize,
    #[serde(default)]
    pub todos_open: usize,
    #[serde(default)]
    pub pending_approvals: usize,
    #[serde(default)]
    pub warm_workers: usize,
    #[serde(default)]
    pub warm_worker_max_mins: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub patrol_last_at: Option<String>,
    #[serde(default)]
    pub patrol_quiet_hours: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub patrol_quiet_window: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub patrol_quota_state: Option<String>,
    #[serde(default)]
    pub tracked_sessions: usize,
    #[serde(default)]
    pub nudged_count: u64,
    #[serde(default)]
    pub archived_count: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hourly_activity: Vec<u32>,
    #[serde(default)]
    pub has_memory_file: bool,
    #[serde(default)]
    pub memory_pct: u32,
    #[serde(default)]
    pub indexed_docs: usize,
    #[serde(default)]
    pub journal_entries: usize,
}

/// `moss status --json` (schema 1). A contract: the app decodes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Report {
    pub schema: u32,
    pub enabled: bool,
    pub running: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub since: Option<String>,
    pub restarts: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    /// Whether the cc-moss daemon that starts Moss runs.
    pub daemon_running: bool,
    /// Why the last start failed, while Moss is on and not running.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    /// What it is doing: [`activity`].
    pub activity: &'static str,
    /// What it is stuck on, while `activity` is `blocked`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blocked: Option<Blocked>,
    /// Your messages waiting in its inbox.
    pub queued: usize,
    /// Text cc-moss could not clear is stuck in Moss's input: nothing more
    /// goes in until someone clears it in its terminal.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub input_busy: bool,
    /// The kind of Claude Code account Moss runs on: `subscription`, `api`,
    /// `cloud` or `unknown` ([`account`]).
    pub account: String,
    /// When its last reply came in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_reply_at: Option<String>,
    /// Moss's folder (its memory, skills and settings), for "Show in Finder".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub home: Option<String>,
    /// Which assistant backend runs (or is configured for) Moss.
    pub backend: crate::agent::AgentKind,
    /// Current Moss permission mode (`steward` or `host`).
    pub mode: crate::config::MossMode,
    /// Whether macOS TCC allows enumerating `~/Documents` (`None` when absent or not applicable).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tcc_documents_access: Option<bool>,
    /// Whether `[web] enabled` is set in config (`None` when omitted by older reports).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub web_enabled: Option<bool>,
    /// Live `moss-kube` telemetry when Moss is in Host mode (`None` in Steward mode).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kube: Option<KubeSnapshot>,
    /// `since` in Unix milliseconds.
    #[serde(skip)]
    pub since_ms: Option<i64>,
}

/// What Moss is doing, for `moss status --json`: `off` (switched off),
/// `offline` (on, but it or the daemon is not running), `blocked` (Claude
/// Code waits on a choice before it can be talked to), `waiting` (stopped
/// at a confirm prompt in a turn), `thinking` (in a turn), else `idle`.
pub fn activity(
    enabled: bool,
    running: bool,
    daemon_running: bool,
    blocked: bool,
    waiting: bool,
    turn_open: Option<bool>,
) -> &'static str {
    match () {
        _ if !enabled => "off",
        _ if !running || !daemon_running => "offline",
        _ if blocked => "blocked",
        _ if waiting => "waiting",
        _ if turn_open == Some(true) => "thinking",
        _ => "idle",
    }
}

impl Report {
    /// From the switch, whether it runs and what the daemon recorded.
    pub fn new(
        enabled: bool,
        running: bool,
        stored: Option<&Stored>,
        daemon_running: bool,
        last_error: Option<String>,
    ) -> Report {
        let stored = stored.filter(|_| running);
        Report {
            daemon_running,
            last_error: last_error.filter(|_| enabled && !running),
            schema: 1,
            enabled,
            running,
            since: stored.map(|s| crate::slot::rfc3339(s.started_ms)),
            restarts: stored.map_or(0, |s| s.restarts),
            session_id: stored
                .map(|s| s.session_id.clone())
                .filter(|s| !s.is_empty()),
            since_ms: stored.map(|s| s.started_ms),
            activity: activity(enabled, running, daemon_running, false, false, None),
            blocked: None,
            queued: 0,
            input_busy: false,
            account: "unknown".into(),
            last_reply_at: None,
            home: None,
            backend: stored.map_or(crate::agent::AgentKind::Claude, |s| s.backend),
            mode: stored.map_or(crate::config::MossMode::Steward, |s| s.mode),
            tcc_documents_access: None,
            web_enabled: None,
            kube: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_round_trips_and_reports() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("moss.json");
        assert_eq!(read(&path), None);
        let s = Stored {
            schema: 1,
            started_ms: 1_000,
            restarts: 2,
            session_id: "abc".into(),
            backend: crate::agent::AgentKind::Claude,
            mode: crate::config::MossMode::Steward,
        };
        write(&path, &s).unwrap();
        assert_eq!(read(&path), Some(s.clone()));
        // Backwards compatibility: older moss.json without `backend`/`mode` defaults to Claude/Steward.
        let legacy = r#"{"schema":1,"started_ms":1000,"restarts":2,"session_id":"abc"}"#;
        std::fs::write(&path, legacy).unwrap();
        assert_eq!(read(&path), Some(s.clone()));
        let r = Report::new(true, true, Some(&s), true, Some("old".into()));
        assert_eq!(
            serde_json::to_value(&r).unwrap(),
            serde_json::json!({"schema":1,"enabled":true,"running":true,
                "since":"1970-01-01T00:00:01Z","restarts":2,"session_id":"abc",
                "daemon_running":true,"activity":"idle","queued":0,"account":"unknown",
                "backend":"claude","mode":"steward"})
        );
        let down = Report::new(false, false, Some(&s), false, Some("old".into()));
        assert_eq!(
            serde_json::to_value(&down).unwrap(),
            serde_json::json!({"schema":1,"enabled":false,"running":false,"restarts":0,
                "daemon_running":false,"activity":"off","queued":0,"account":"unknown",
                "backend":"claude","mode":"steward"})
        );
        let agy_stored = Stored {
            schema: 1,
            started_ms: 2_000,
            restarts: 0,
            session_id: String::new(),
            backend: crate::agent::AgentKind::Agy,
            mode: crate::config::MossMode::Host,
        };
        let mut agy_report = Report::new(true, true, Some(&agy_stored), true, None);
        agy_report.tcc_documents_access = Some(false);
        let agy_json = serde_json::to_value(&agy_report).unwrap();
        assert_eq!(agy_json["backend"], "agy");
        assert_eq!(agy_json["mode"], "host");
        assert_eq!(agy_json["tcc_documents_access"], false);
        assert!(agy_json.get("session_id").is_none());
        let failing = Report::new(true, false, None, true, Some("no claude".into()));
        assert_eq!(
            serde_json::to_value(&failing).unwrap()["last_error"],
            "no claude"
        );
        remove(&path).unwrap();
        remove(&path).unwrap();
    }

    #[test]
    fn activity_reads_switch_process_and_turn() {
        assert_eq!(activity(false, true, true, true, true, Some(true)), "off");
        assert_eq!(activity(true, false, true, true, false, None), "offline");
        assert_eq!(activity(true, true, false, false, false, None), "offline");
        assert_eq!(activity(true, true, true, true, false, None), "blocked");
        assert_eq!(
            activity(true, true, true, false, true, Some(true)),
            "waiting"
        );
        assert_eq!(
            activity(true, true, true, false, false, Some(true)),
            "thinking"
        );
        assert_eq!(
            activity(true, true, true, false, false, Some(false)),
            "idle"
        );
        assert_eq!(activity(true, true, true, false, false, None), "idle");
    }

    #[test]
    fn start_errors_are_kept_until_cleared() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("daemon")).unwrap();
        assert_eq!(read_error(dir.path()), None);
        write_error(dir.path(), "claude is not on the PATH\nmore").unwrap();
        assert_eq!(
            read_error(dir.path()).as_deref(),
            Some("claude is not on the PATH")
        );
        clear_error(dir.path());
        assert_eq!(read_error(dir.path()), None);
    }

    #[test]
    fn files_live_under_state() {
        let s = Path::new("/s");
        assert_eq!(home_dir(s), PathBuf::from("/s/moss"));
        assert_eq!(status_path(s), PathBuf::from("/s/daemon/moss.json"));
        assert_eq!(
            blocked_path(s),
            PathBuf::from("/s/daemon/moss-blocked.json")
        );
    }

    #[test]
    fn kube_snapshot_serializes_when_present_and_omits_in_steward() {
        let steward = Report::new(true, true, None, true, None);
        let sv = serde_json::to_value(&steward).unwrap();
        assert!(
            sv.get("kube").is_none(),
            "steward report omits kube snapshot"
        );

        let mut host = steward;
        host.mode = crate::config::MossMode::Host;
        host.kube = Some(KubeSnapshot {
            bot_name: Some("Moss".into()),
            slack_enabled: true,
            slack_connected: true,
            slack_workspace: Some("Acme".into()),
            slack_file_scopes_ready: true,
            todos_doing: 2,
            todos_open: 5,
            pending_approvals: 1,
            warm_workers: 1,
            warm_worker_max_mins: 15,
            memory_pct: 42,
            indexed_docs: 9,
            ..Default::default()
        });
        let hv = serde_json::to_value(&host).unwrap();
        assert_eq!(hv["kube"]["slack_workspace"], "Acme");
        assert_eq!(hv["kube"]["todos_doing"], 2);
        assert_eq!(hv["kube"]["pending_approvals"], 1);
    }
}
