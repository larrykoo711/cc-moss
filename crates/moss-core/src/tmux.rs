//! tmux adapter. All commands go through a [`Runner`] so they can be tested
//! without a tmux server.

use std::collections::HashMap;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use anyhow::{bail, Context as _, Result};

use crate::command::output_with_timeout;
use crate::event::TmuxLoc;

const TMUX_TIMEOUT: Duration = Duration::from_millis(500);

/// 只有 tmux 明确确认同名冲突时允许换号；未知结果不能再创建。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NewSessionFailure {
    DuplicateName,
    Unconfirmed,
}

impl std::fmt::Display for NewSessionFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::DuplicateName => "tmux new-session: duplicate session name",
            Self::Unconfirmed => {
                "tmux new-session result is unconfirmed; do not start another session"
            }
        })
    }
}
impl std::error::Error for NewSessionFailure {}

/// `tmux -u`, for every tmux cc-moss reads. Outside tmux and without a UTF-8
/// locale (the daemon, the menu bar app) tmux otherwise prints each non-ASCII
/// letter of a name or format as `_`. Interactive attaching keeps plain tmux.
fn command() -> Command {
    let mut cmd = Command::new("tmux");
    cmd.arg("-u");
    cmd
}

/// Bindings for isolated daemon servers: anyone attaching can only detach
/// (`prefix d`), never open windows or split panes.
const KEYS_DETACH_ONLY: &[&str] = &[
    "unbind-key",
    "-a",
    "-T",
    "prefix",
    ";",
    "unbind-key",
    "-a",
    "-T",
    "root",
    ";",
    "bind-key",
    "-T",
    "prefix",
    "d",
    "detach-client",
];

pub trait Runner {
    /// Run `tmux <args>` and return stdout.
    fn run(&self, args: &[String]) -> Result<String>;
}

/// The tmux user option holding a session's own name as people gave it
/// (spaces, Chinese and all), for terminal tab titles.
pub const NAME_OPTION: &str = "@cc-moss-name";

/// The tmux session option a tool sets on the sessions it manages, so other
/// tools leave them alone (the `ta` session tool only goes to such a session,
/// never renames or closes it). Protocol literal shared with tmux-haha
/// (its README, "Living with other tools").
pub const MANAGED_OPTION: &str = "@managed-by";

/// Our name in [`MANAGED_OPTION`].
pub const MANAGER: &str = "cc-moss";

/// The terminal title: the session's own name, else tmux's.
pub const TITLE_FORMAT: &str = "#{?#{@cc-moss-name},#{@cc-moss-name},#{session_name}}";

/// Which tmux server to talk to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Socket {
    Default,
    /// `tmux -L <name>`
    Name(String),
    /// `tmux -S <path>`
    Path(String),
    /// `tmux -L <name> -f /dev/null`
    Isolated(String),
}

impl Socket {
    /// A configured value: paths contain `/`, anything else is a name.
    pub fn from_config(value: Option<&str>) -> Self {
        match value {
            None | Some("") => Socket::Default,
            Some(v) if v.contains('/') => Socket::Path(v.to_string()),
            Some(v) => Socket::Name(v.to_string()),
        }
    }

    pub fn args(&self) -> Vec<String> {
        match self {
            Socket::Default => vec![],
            Socket::Name(n) => vec!["-L".into(), n.clone()],
            Socket::Path(p) => vec!["-S".into(), p.clone()],
            Socket::Isolated(n) => vec!["-L".into(), n.clone(), "-f".into(), "/dev/null".into()],
        }
    }
}

/// Options for [`Tmux::capture_pane`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CaptureOptions {
    pub escape_sequences: bool,
    pub start_line: Option<i64>,
}

/// Strict server/session/window/pane topology for in-place restart checks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaneTopology {
    pub pane_id: String,
    pub session_id: String,
    pub window_id: String,
    pub server_pid: u32,
    pub root_pid: Option<u32>,
    pub dead: bool,
}

impl PaneTopology {
    pub fn parse(text: &str, expected_pane: &str) -> Option<Self> {
        if text.lines().count() != 1 {
            return None;
        }
        let fields: Vec<_> = text.trim_end_matches('\n').split('|').collect();
        if fields.len() != 6 || fields[0] != expected_pane {
            return None;
        }
        let identifier = |value: &str, prefix: char| {
            value.strip_prefix(prefix).is_some_and(|digits| {
                !digits.is_empty() && digits.bytes().all(|c| c.is_ascii_digit())
            })
        };
        if !identifier(fields[0], '%') || !identifier(fields[1], '$') || !identifier(fields[2], '@')
        {
            return None;
        }
        let dead = match fields[5] {
            "0" => false,
            "1" => true,
            _ => return None,
        };
        let root_pid = if fields[4].is_empty() && dead {
            None
        } else {
            Some(fields[4].parse::<u32>().ok().filter(|pid| *pid > 0)?)
        };
        let server_pid = fields[3].parse::<u32>().ok().filter(|pid| *pid > 0)?;
        Some(Self {
            pane_id: fields[0].into(),
            session_id: fields[1].into(),
            window_id: fields[2].into(),
            server_pid,
            root_pid,
            dead,
        })
    }
}

/// Nine-field liveness and exit-status probe for a tmux pane.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaneProbe {
    pub pane_id: String,
    pub dead: bool,
    pub dead_status: String,
    pub dead_signal: String,
    pub session_id: String,
    pub session_created_secs: Option<i64>,
    pub server_start_secs: Option<i64>,
    pub pane_pid: Option<u32>,
    pub pane_current_command: String,
}

/// Parameters for starting an isolated daemon or worker tmux session atomically.
#[derive(Debug, Clone)]
pub struct IsolatedSessionSpec<'a> {
    pub session_name: &'a str,
    pub cwd: &'a str,
    pub columns: u32,
    pub rows: u32,
    pub env: &'a [String],
    pub argv: &'a [&'a str],
    pub role_option: &'a str,
    pub role_value: &'a str,
    pub display_name: Option<&'a str>,
    pub lock_keys: bool,
}

/// Outcome of [`Tmux::new_isolated_session`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IsolatedStart {
    Started,
    DuplicateSession,
}

/// Parse `tmux -V` output (e.g. `tmux 3.5a\n`) into `(major, minor)`.
pub fn parse_version(text: &str) -> Option<(u32, u32)> {
    let mut tokens = text.split_whitespace();
    if tokens.next()? != "tmux" {
        return None;
    }
    let version = tokens.next()?;
    let (major_raw, minor_raw) = version.split_once('.')?;
    let major: u32 = major_raw.parse().ok()?;
    let minor_digits: String = minor_raw.chars().take_while(char::is_ascii_digit).collect();
    if minor_digits.is_empty() {
        return None;
    }
    let minor: u32 = minor_digits.parse().ok()?;
    Some((major, minor))
}

/// Query the installed `tmux` version via `tmux -V`.
pub fn version() -> Option<(u32, u32)> {
    let mut cmd = Command::new("tmux");
    cmd.arg("-V");
    let out = output_with_timeout(&mut cmd, Duration::from_secs(3))?;
    if !out.status.success() {
        return None;
    }
    parse_version(&String::from_utf8_lossy(&out.stdout))
}

/// Ask an active client on `socket` to switch to `target` without `-u`.
/// Returns `Ok(true)` if the switch succeeded, `Ok(false)` if tmux exited
/// non-zero (e.g. stale `$TMUX`), or `Err` if `tmux` could not be spawned.
pub fn switch_client(socket: &Socket, target: &str) -> Result<bool> {
    let status = Command::new("tmux")
        .args(socket.args())
        .args(["switch-client", "-t", target])
        .status()
        .context("tmux switch-client")?;
    Ok(status.success())
}

/// Build an interactive `tmux attach-session` command with `TMUX` and
/// `TMUX_PANE` stripped so nested attaching does not fail. Isolated sockets
/// keep `-u`; user sockets keep plain `tmux`.
pub fn attach_command(socket: &Socket, target: &str) -> Command {
    let mut cmd = match socket {
        Socket::Isolated(_) => command(),
        Socket::Default | Socket::Name(_) | Socket::Path(_) => Command::new("tmux"),
    };
    cmd.env_remove("TMUX")
        .env_remove("TMUX_PANE")
        .args(socket.args())
        .args(["attach-session", "-t", target]);
    cmd
}

/// Whether an error from tmux plainly means the target session or server is
/// already gone (as opposed to permission denied, timeout, or another error).
pub fn is_session_already_gone(err: &anyhow::Error) -> bool {
    let msg = format!("{err:#}").to_ascii_lowercase();
    msg.contains("can't find session")
        || msg.contains("cannot find session")
        || msg.contains("no server running")
        || msg.contains("no such file or directory")
}

fn is_no_server_error(err: &anyhow::Error) -> bool {
    let msg = format!("{err:#}").to_ascii_lowercase();
    msg.contains("no server running") || msg.contains("no such file")
}

/// Parse newline-separated pane leader PIDs, discarding invalid values,
/// PIDs `<= 1`, this process's own PID, and duplicates.
pub fn parse_pane_pids(stdout: &str) -> Vec<i32> {
    let self_pid = std::process::id() as i32;
    let mut pids = Vec::new();
    for line in stdout.lines() {
        if let Ok(pid) = line.trim().parse::<i32>() {
            if pid > 1 && pid != self_pid && !pids.contains(&pid) {
                pids.push(pid);
            }
        }
    }
    pids
}

/// Parse `<role>|<pid>` lines from `list-panes -a`, keeping only panes whose
/// role equals `expected_role`.
pub fn parse_role_pane_pids(stdout: &str, expected_role: &str) -> Vec<i32> {
    let filtered: String = stdout
        .lines()
        .filter_map(|line| {
            let (role, pid) = line.split_once('|')?;
            (role.trim() == expected_role).then_some(pid)
        })
        .collect::<Vec<_>>()
        .join("\n");
    parse_pane_pids(&filtered)
}

pub struct ProcessRunner {
    pub socket: Socket,
    pub timeout: Duration,
}

impl Runner for ProcessRunner {
    fn run(&self, args: &[String]) -> Result<String> {
        let mut all = self.socket.args();
        all.extend_from_slice(args);
        let Some(out) = output_with_timeout(command().args(&all), self.timeout) else {
            if args.first().is_some_and(|arg| arg == "new-session") {
                return Err(NewSessionFailure::Unconfirmed.into());
            }
            bail!(
                "tmux {} did not finish",
                args.first().map_or("", |s| s.as_str())
            );
        };
        if !out.status.success() {
            let what = args.first().map_or("", |s| s.as_str());
            let why = String::from_utf8_lossy(&out.stderr);
            let why = why.trim();
            if what == "new-session"
                && args
                    .windows(2)
                    .any(|pair| pair[0] == "-s" && why == format!("duplicate session: {}", pair[1]))
            {
                return Err(NewSessionFailure::DuplicateName.into());
            }
            if why.is_empty() {
                bail!("tmux {what} failed");
            }
            bail!("tmux {what} failed: {why}");
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }
}

pub struct Tmux<R: Runner> {
    runner: R,
}

impl Tmux<ProcessRunner> {
    /// For hooks: give up quickly rather than delay Claude Code.
    pub fn with_socket(socket: Socket) -> Self {
        Self::with_timeout(socket, TMUX_TIMEOUT)
    }

    /// For commands a person waits on, where giving up early is worse
    /// (a slow `new-session` that still succeeds must not count as failed).
    pub fn with_timeout(socket: Socket, timeout: Duration) -> Self {
        Tmux::new(ProcessRunner { socket, timeout })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    Readable,
    Denied,
    NoServer,
}

/// Fails with an actionable message when the tmux server cannot read `dir`
/// (macOS privacy). Never restarts the server: that would end every session.
pub fn ensure_access<R: Runner>(tmux: &Tmux<R>, dir: &str) -> Result<()> {
    if cfg!(target_os = "macos") && tmux.probe_access(dir) == Access::Denied {
        bail!(
            "the tmux server cannot read {dir} (macOS privacy settings). \
             Restart tmux to fix it: `tmux kill-server` (this ends all tmux sessions)"
        );
    }
    Ok(())
}

/// One row of `tmux list-sessions`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionInfo {
    pub id: String,
    pub name: String,
    pub activity_ms: i64,
    pub attached: bool,
    /// The session's start directory.
    pub path: String,
}

/// Where a new session's only pane runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pane {
    /// The pane's process: the program itself, since argv is exec'd directly.
    pub pid: u32,
    pub session_id: String,
    pub pane_id: String,
    /// What the pane was started with (tmux's own rendering of argv).
    pub start_command: String,
}

/// Field separator in `-F` formats. Printable on purpose: tmux 3.5 replaces
/// control characters such as tabs in format output with `_`, and non-ASCII
/// may be mangled without a UTF-8 locale.
const SEP: &str = "|:|";

const PANE_FORMAT: &str = "#{pane_pid}|:|#{session_id}|:|#{pane_id}|:|#{pane_start_command}";

fn parse_pane(out: &str) -> Option<Pane> {
    let mut f = out.lines().next()?.splitn(4, SEP);
    Some(Pane {
        pid: f.next()?.parse().ok()?,
        session_id: f.next()?.to_string(),
        pane_id: f.next()?.to_string(),
        start_command: f.next().unwrap_or_default().to_string(),
    })
}

/// tmux expands `#` formats in `-c` and treats a trailing `;` in any argument
/// as a command separator; neither must change what reaches the program.
fn escape_cwd(cwd: &str) -> String {
    escape_semicolon(&cwd.replace('#', "##"))
}

fn escape_semicolon(arg: &str) -> String {
    match arg.strip_suffix(';') {
        Some(head) => format!("{head}\\;"),
        None => arg.to_string(),
    }
}

impl<R: Runner> Tmux<R> {
    pub fn new(runner: R) -> Self {
        Tmux { runner }
    }

    pub fn runner(&self) -> &R {
        &self.runner
    }

    fn run(&self, args: &[&str]) -> Result<String> {
        self.runner
            .run(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }

    /// A detached session with one window running `argv` directly (no shell),
    /// so the session ends when the program exits (R9). Returns its pane.
    pub fn new_session(&self, name: &str, cwd: &str, argv: &[&str]) -> Result<Pane> {
        let cwd = escape_cwd(cwd);
        let argv: Vec<String> = argv.iter().map(|a| escape_semicolon(a)).collect();
        let mut args = vec![
            "new-session",
            "-d",
            "-P",
            "-F",
            PANE_FORMAT,
            "-s",
            name,
            "-c",
            &cwd,
        ];
        args.extend(argv.iter().map(String::as_str));
        let out = self.run(&args)?;
        parse_pane(&out).ok_or_else(|| NewSessionFailure::Unconfirmed.into())
    }

    /// Whether the running server can read `dir`. A long-running tmux server
    /// on macOS can lose access to protected folders (Documents, Desktop…)
    /// that a fresh terminal still has; sessions it starts there then land in
    /// the wrong directory. No server means a new one will be started by us,
    /// with our own access.
    pub fn probe_access(&self, dir: &str) -> Access {
        if self.run(&["list-sessions", "-F", "#{session_id}"]).is_err() {
            return Access::NoServer;
        }
        let q = format!("'{}'", dir.replace('\'', r"'\''"));
        match self.run(&["run-shell", &format!("test -r {q} && test -x {q}")]) {
            Ok(_) => Access::Readable,
            Err(_) => Access::Denied,
        }
    }

    /// The server's socket path.
    pub fn socket_path(&self) -> Option<String> {
        self.run(&["display-message", "-p", "#{socket_path}"])
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    }

    /// 同时核对 socket 与 server PID；不因仅存在 TMUX 就切换另一服务器。
    pub fn matches_client(&self, client: &str) -> bool {
        let mut parts = client.split(',');
        let Some(socket) = parts.next().filter(|value| !value.is_empty()) else {
            return false;
        };
        let Some(pid) = parts.next().and_then(|value| value.parse::<u32>().ok()) else {
            return false;
        };
        let Ok(server) = self.run(&["display-message", "-p", "#{socket_path}|:|#{pid}"]) else {
            return false;
        };
        server
            .trim()
            .split_once(SEP)
            .is_some_and(|(path, process)| {
                path == socket && process.parse::<u32>().ok() == Some(pid)
            })
    }

    /// The first pane of session `name`, if that session exists.
    pub fn pane_of(&self, name: &str) -> Option<Pane> {
        let target = format!("={name}");
        self.run(&["list-panes", "-t", &target, "-F", PANE_FORMAT])
            .ok()
            .and_then(|out| parse_pane(&out))
    }

    /// If session `name` exists with **exactly one** pane and that pane is dead
    /// (`pane_dead == 1`), returns `Some((session_id, pane_id))` so `restore`
    /// can reclaim it in place instead of spawning a `-2` duplicate session.
    /// Multi-pane or live sessions return `None`.
    pub fn single_dead_pane_of(&self, name: &str) -> Option<(String, String)> {
        let target = format!("={name}");
        let out = self
            .run(&[
                "list-panes",
                "-s",
                "-t",
                &target,
                "-F",
                "#{session_id}|:|#{pane_id}|:|#{pane_dead}",
            ])
            .ok()?;
        let lines: Vec<&str> = out.lines().filter(|l| !l.trim().is_empty()).collect();
        if lines.len() != 1 {
            return None;
        }
        let mut parts = lines[0].splitn(3, SEP);
        let session_id = parts.next()?.trim();
        let pane_id = parts.next()?.trim();
        let dead = parts.next()?.trim();
        if dead != "1" || session_id.is_empty() || pane_id.is_empty() {
            return None;
        }
        Some((session_id.to_string(), pane_id.to_string()))
    }

    /// Each session's display name ([`NAME_OPTION`]) by session id, empty
    /// where none is set; `None` when tmux did not answer.
    pub fn display_names(&self) -> Option<std::collections::HashMap<String, String>> {
        self.session_option(NAME_OPTION)
    }

    /// Who manages each session ([`MANAGED_OPTION`]) by session id, empty
    /// where nobody says; `None` when tmux did not answer.
    pub fn managers(&self) -> Option<std::collections::HashMap<String, String>> {
        self.session_option(MANAGED_OPTION)
    }

    /// Both [`NAME_OPTION`] and [`MANAGED_OPTION`] of every session, by
    /// session id, in one tmux call; `None` when tmux did not answer.
    pub fn session_marks(&self) -> Option<std::collections::HashMap<String, (String, String)>> {
        let format = format!("#{{session_id}}{SEP}#{{{NAME_OPTION}}}{SEP}#{{{MANAGED_OPTION}}}");
        let out = self.run(&["list-sessions", "-F", &format]).ok()?;
        Some(
            out.lines()
                .filter_map(|l| {
                    let mut f = l.splitn(3, SEP);
                    Some((
                        f.next()?.to_string(),
                        (f.next()?.to_string(), f.next()?.to_string()),
                    ))
                })
                .collect(),
        )
    }

    /// One user option of every session, by session id, in one tmux call.
    fn session_option(&self, option: &str) -> Option<std::collections::HashMap<String, String>> {
        let format = format!("#{{session_id}}{SEP}#{{{option}}}");
        let out = self.run(&["list-sessions", "-F", &format]).ok()?;
        Some(
            out.lines()
                .filter_map(|l| l.split_once(SEP))
                .map(|(id, value)| (id.to_string(), value.to_string()))
                .collect(),
        )
    }

    /// Say on session `$N` itself (never globally) that cc-moss manages it.
    pub fn mark_managed(&self, session_id: &str) -> Result<()> {
        self.run(&["set-option", "-t", session_id, MANAGED_OPTION, MANAGER])
            .map(drop)
    }

    /// Clear [`MANAGED_OPTION`] on session `$N` itself (never globally).
    pub fn unmark_managed(&self, session_id: &str) -> Result<()> {
        self.run(&["set-option", "-u", "-t", session_id, MANAGED_OPTION])
            .map(drop)
    }

    /// Give session `session_id` (`$N`) its own display name, for terminal
    /// titles ([`NAME_OPTION`]).
    pub fn set_display_name(&self, session_id: &str, name: &str) -> Result<()> {
        let name = escape_semicolon(name);
        self.run(&["set-option", "-t", session_id, NAME_OPTION, &name])
            .map(drop)
    }

    /// Clear [`NAME_OPTION`] on session `$N` itself (never globally).
    pub fn unset_display_name(&self, session_id: &str) -> Result<()> {
        self.run(&["set-option", "-u", "-t", session_id, NAME_OPTION])
            .map(drop)
    }

    /// Rename by session id (`$N`), never by name, so we cannot hit another session.
    pub fn rename_session(&self, session_id: &str, new_name: &str) -> Result<()> {
        let new_name = escape_semicolon(new_name);
        self.run(&["rename-session", "-t", session_id, "--", &new_name])
            .map(drop)
    }

    /// Names of all sessions; empty when no server is running.
    pub fn session_names(&self) -> Result<Vec<String>> {
        let out = match self.run(&["list-sessions", "-F", "#{session_name}"]) {
            Ok(out) => out,
            Err(_) => return Ok(Vec::new()),
        };
        Ok(out
            .lines()
            .filter(|l| !l.is_empty())
            .map(String::from)
            .collect())
    }

    /// `(session id, session name)` for every session; empty when no server runs.
    pub fn sessions(&self) -> Vec<(String, String)> {
        self.run(&["list-sessions", "-F", "#{session_id}|:|#{session_name}"])
            .map(|out| {
                out.lines()
                    .filter_map(|l| l.split_once(SEP))
                    .map(|(id, name)| (id.to_string(), name.to_string()))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// `(pane pid, session id, session name, pane id)` for every pane.
    pub fn panes(&self) -> Vec<(u32, String, String, String)> {
        self.panes_checked().unwrap_or_default()
    }

    /// Like [`Tmux::panes`], distinguishing a tmux error (`None`) from a server
    /// with no panes (`Some(vec![])`), so callers do not treat a failed query as
    /// proof that no session belongs to them.
    pub fn panes_checked(&self) -> Option<Vec<(u32, String, String, String)>> {
        let fmt = "#{pane_pid}|:|#{session_id}|:|#{session_name}|:|#{pane_id}";
        let out = self.run(&["list-panes", "-a", "-F", fmt]).ok()?;
        Some(
            out.lines()
                .filter_map(|l| {
                    let mut f = l.splitn(4, SEP);
                    Some((
                        f.next()?.parse().ok()?,
                        f.next()?.to_string(),
                        f.next()?.to_string(),
                        f.next()?.to_string(),
                    ))
                })
                .collect(),
        )
    }

    /// Every session with its last activity; empty when no server runs.
    pub fn session_infos(&self) -> Vec<SessionInfo> {
        self.session_infos_checked().unwrap_or_default()
    }

    /// Like [`Tmux::session_infos`], returning `Ok(vec![])` only when no
    /// server/socket exists and propagating timeouts or permission errors.
    pub fn session_infos_checked(&self) -> Result<Vec<SessionInfo>> {
        let fmt = "#{session_id}|:|#{session_name}|:|#{session_activity}|:|#{session_attached}|:|#{session_path}";
        let out = match self.run(&["list-sessions", "-F", fmt]) {
            Ok(out) => out,
            Err(err) if is_no_server_error(&err) => return Ok(Vec::new()),
            Err(err) => return Err(err),
        };
        Ok(out
            .lines()
            .filter_map(|l| {
                let mut f = l.splitn(5, SEP);
                Some(SessionInfo {
                    id: f.next()?.to_string(),
                    name: f.next()?.to_string(),
                    activity_ms: f.next()?.parse::<i64>().ok()? * 1000,
                    attached: f.next()? != "0",
                    path: f.next().unwrap_or_default().to_string(),
                })
            })
            .collect())
    }

    /// Map of `session_id -> session_name`. Returns `Some(empty)` when no
    /// server or socket exists, and `None` on timeouts or unexpected errors.
    pub fn sessions_checked(&self) -> Option<HashMap<String, String>> {
        match self.run(&["list-sessions", "-F", "#{session_id}|:|#{session_name}"]) {
            Ok(out) => Some(
                out.lines()
                    .filter_map(|l| l.split_once(SEP))
                    .map(|(id, name)| (id.to_string(), name.to_string()))
                    .collect(),
            ),
            Err(err) if is_no_server_error(&err) => Some(HashMap::new()),
            Err(_) => None,
        }
    }

    /// End session `$N` (its programs get SIGHUP).
    pub fn kill_session(&self, session_id: &str) -> Result<()> {
        self.run(&["kill-session", "-t", session_id]).map(drop)
    }

    /// The current name of session `$N`.
    pub fn session_name(&self, session_id: &str) -> Option<String> {
        self.run(&["display-message", "-p", "-t", session_id, "#{session_name}"])
            .ok()
            .map(|s| s.trim_end().to_string())
            .filter(|s| !s.is_empty())
    }

    /// Pane `%N`'s process and whether it is dead (`remain-on-exit`);
    /// `None` when there is no such pane.
    pub fn pane_process(&self, pane_id: &str) -> Option<(u32, bool)> {
        let out = self
            .run(&[
                "display-message",
                "-p",
                "-t",
                pane_id,
                "#{pane_id}|:|#{pane_pid}|:|#{pane_dead}",
            ])
            .ok()?;
        let mut f = out.trim_end().splitn(3, SEP);
        // display-message falls back to the current pane for a gone target.
        if f.next()? != pane_id {
            return None;
        }
        Some((f.next()?.parse().ok()?, f.next()? == "1"))
    }

    /// A pane option as set on the pane itself; `None` when it isn't.
    pub fn pane_option(&self, pane_id: &str, name: &str) -> Option<String> {
        self.run(&["show-options", "-p", "-q", "-v", "-t", pane_id, name])
            .ok()
            .map(|s| s.trim_end().to_string())
            .filter(|s| !s.is_empty())
    }

    /// Set a pane option on the pane only (never globally), or unset it.
    pub fn set_pane_option(&self, pane_id: &str, name: &str, value: Option<&str>) -> Result<()> {
        match value {
            Some(v) => self.run(&["set-option", "-p", "-t", pane_id, name, v]),
            None => self.run(&["set-option", "-p", "-u", "-t", pane_id, name]),
        }
        .map(drop)
    }

    /// Run `argv` in pane `%N` again, in `cwd`: same pane, window and
    /// session. The pane's program must have exited (`remain-on-exit`).
    /// With `kill`, whatever is left in the pane is ended first (`-k`).
    pub fn respawn_pane(&self, pane_id: &str, cwd: &str, argv: &[&str], kill: bool) -> Result<()> {
        let cwd = escape_cwd(cwd);
        let argv: Vec<String> = argv.iter().map(|a| escape_semicolon(a)).collect();
        let mut args = vec!["respawn-pane", "-t", pane_id, "-c", &cwd];
        if kill {
            args.push("-k");
        }
        args.extend(argv.iter().map(String::as_str));
        self.run(&args).map(drop)
    }

    /// Type `text` into pane `%N` as it is, then Enter.
    pub fn type_line(&self, pane_id: &str, text: &str) -> Result<()> {
        self.send_literal(pane_id, text)?;
        self.send_key(pane_id, "Enter")
    }

    /// Capture text from `target` pane with optional ANSI escapes and history start line.
    pub fn capture_pane(&self, target: &str, opts: CaptureOptions) -> Result<String> {
        let mut args = vec!["capture-pane", "-p", "-J"];
        if opts.escape_sequences {
            args.push("-e");
        }
        let start = opts.start_line.map(|line| line.to_string());
        if let Some(ref s) = start {
            args.push("-S");
            args.push(s.as_str());
        }
        args.push("-t");
        args.push(target);
        self.run(&args)
    }

    /// Send literal text (no key-name interpretation) into `target`.
    pub fn send_literal(&self, target: &str, text: &str) -> Result<()> {
        let text = escape_semicolon(text);
        self.run(&["send-keys", "-t", target, "-l", "--", &text])
            .map(drop)
    }

    /// Send a named key (e.g. `"Enter"`, `"Escape"`) into `target`.
    pub fn send_key(&self, target: &str, key: &str) -> Result<()> {
        self.run(&["send-keys", "-t", target, key]).map(drop)
    }

    /// Load `file` into tmux paste buffer `buffer`.
    pub fn load_buffer(&self, buffer: &str, file: &Path) -> Result<()> {
        let path = file.to_string_lossy();
        self.run(&["load-buffer", "-b", buffer, "--", path.as_ref()])
            .map(drop)
    }

    /// Paste tmux buffer `buffer` into `target` with bracketed paste (`-p`),
    /// delete it on success (`-d`), and preserve LF line endings (`-r`) so
    /// multi-line pastes are not converted to CR (`\r`) and prematurely
    /// submitted by TUIs such as Antigravity CLI.
    pub fn paste_buffer(&self, target: &str, buffer: &str) -> Result<()> {
        self.run(&["paste-buffer", "-p", "-d", "-r", "-b", buffer, "-t", target])
            .map(drop)
    }

    /// Delete tmux buffer `buffer`.
    pub fn delete_buffer(&self, buffer: &str) -> Result<()> {
        self.run(&["delete-buffer", "-b", buffer]).map(drop)
    }

    /// Bracketed-paste `text` into `target` through a private `0o600`
    /// `O_NOFOLLOW` scratch file, removing the scratch file immediately and
    /// deleting the tmux buffer if pasting fails.
    pub fn paste_text(
        &self,
        target: &str,
        buffer: &str,
        scratch_file: &Path,
        text: &str,
    ) -> Result<()> {
        if !scratch_file.is_absolute() {
            bail!("{}", crate::store_dir::NOT_ABSOLUTE);
        }
        let parent = scratch_file
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .ok_or_else(|| anyhow::anyhow!(crate::store_dir::NOT_ABSOLUTE))?;
        if is_shared_temp_dir(parent) {
            bail!(
                "refusing to write private scratch file directly inside shared directory {}",
                parent.display()
            );
        }
        crate::store_dir::ensure_private_dir(parent)?;

        struct ScratchGuard<'a>(&'a Path);
        impl Drop for ScratchGuard<'_> {
            fn drop(&mut self) {
                let _ = std::fs::remove_file(self.0);
            }
        }

        let _ = std::fs::remove_file(scratch_file);
        let file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(scratch_file)
            .with_context(|| format!("buffer file {}", scratch_file.display()))?;
        let guard = ScratchGuard(scratch_file);
        {
            let mut f = file;
            f.write_all(text.as_bytes())?;
        }
        let loaded = self.load_buffer(buffer, scratch_file);
        drop(guard);
        loaded?;
        let pasted = self.paste_buffer(target, buffer);
        if pasted.is_err() {
            let _ = self.delete_buffer(buffer);
        }
        pasted
    }

    /// Collect leader PIDs of all panes in session `target`.
    pub fn pane_pids(&self, target: &str) -> Vec<i32> {
        self.run(&["list-panes", "-s", "-t", target, "-F", "#{pane_pid}"])
            .map(|out| parse_pane_pids(&out))
            .unwrap_or_default()
    }

    /// Collect leader PIDs of all panes marked with `role_option == expected_role`.
    pub fn role_pane_pids(&self, role_option: &str, expected_role: &str) -> Vec<i32> {
        let format = format!("#{{{role_option}}}|#{{pane_pid}}");
        self.run(&["list-panes", "-a", "-F", &format])
            .map(|out| parse_role_pane_pids(&out, expected_role))
            .unwrap_or_default()
    }

    /// Whether session `target` exists on this tmux server.
    pub fn has_session(&self, target: &str) -> bool {
        self.run(&["has-session", "-t", target]).is_ok()
    }

    /// Leave only `prefix d` (`detach-client`) bound on an isolated server.
    pub fn lock_detach_only(&self) -> Result<()> {
        self.run(KEYS_DETACH_ONLY).map(drop)
    }

    /// Raw output of `list-panes -a -F <format>` for server-wide classification.
    pub fn list_all_panes(&self, format: &str) -> Result<String> {
        self.run(&["list-panes", "-a", "-F", format])
    }

    /// Unset session option `name` on `target` (`set-option -u -t <target> <name>`).
    pub fn unset_session_option(&self, target: &str, name: &str) -> Result<()> {
        self.run(&["set-option", "-u", "-t", target, name])
            .map(drop)
    }

    /// Start an isolated daemon or worker session and apply its pane/session/window
    /// options atomically in one tmux command chain.
    pub fn new_isolated_session(&self, spec: &IsolatedSessionSpec<'_>) -> Result<IsolatedStart> {
        let cwd = escape_cwd(spec.cwd);
        let env: Vec<String> = spec.env.iter().map(|e| escape_semicolon(e)).collect();
        let argv: Vec<String> = spec.argv.iter().map(|a| escape_semicolon(a)).collect();
        let columns = spec.columns.to_string();
        let rows = spec.rows.to_string();
        let target = format!("={}:", spec.session_name);

        let mut args: Vec<&str> = vec![
            "new-session",
            "-d",
            "-x",
            &columns,
            "-y",
            &rows,
            "-s",
            spec.session_name,
            "-c",
            &cwd,
        ];
        for e in &env {
            args.extend(["-e", e.as_str()]);
        }
        args.extend(argv.iter().map(String::as_str));
        args.extend([
            ";",
            "set-option",
            "-p",
            "-t",
            &target,
            spec.role_option,
            spec.role_value,
            ";",
            "set-option",
            "-t",
            &target,
            "destroy-unattached",
            "off",
            ";",
            "set-option",
            "-w",
            "-t",
            &target,
            "remain-on-exit",
            "off",
            ";",
            "set-option",
            "-w",
            "-t",
            &target,
            "window-size",
            "manual",
        ]);
        let escaped_display_name = spec.display_name.map(escape_semicolon);
        if let Some(ref display_name) = escaped_display_name {
            args.extend([
                ";",
                "set-option",
                "-t",
                &target,
                NAME_OPTION,
                display_name.as_str(),
                ";",
                "set-option",
                "-g",
                "set-titles",
                "on",
                ";",
                "set-option",
                "-g",
                "set-titles-string",
                TITLE_FORMAT,
            ]);
        }
        if spec.lock_keys {
            args.push(";");
            args.extend_from_slice(KEYS_DETACH_ONLY);
        }

        match self.run(&args) {
            Ok(_) => Ok(IsolatedStart::Started),
            Err(err)
                if err.downcast_ref::<NewSessionFailure>()
                    == Some(&NewSessionFailure::DuplicateName)
                    || format!("{err:#}")
                        .to_ascii_lowercase()
                        .contains("duplicate session") =>
            {
                Ok(IsolatedStart::DuplicateSession)
            }
            Err(err) => Err(err),
        }
    }

    /// Whether any client is attached to this tmux server; `None` if tmux did not answer.
    pub fn has_clients(&self) -> Option<bool> {
        self.run(&["list-clients"])
            .ok()
            .map(|out| !out.trim().is_empty())
    }

    /// `(history_size, cursor_y)` of `target`.
    pub fn pane_history_cursor(&self, target: &str) -> Option<(i64, i64)> {
        let at = self
            .run(&[
                "display-message",
                "-p",
                "-t",
                target,
                "#{history_size} #{cursor_y}",
            ])
            .ok()?;
        let mut it = at.split_whitespace().map(|n| n.parse::<i64>().ok());
        Some((it.next()??, it.next()??))
    }

    /// `history_size` of `target`.
    pub fn pane_history_size(&self, target: &str) -> Option<i64> {
        self.run(&["display-message", "-p", "-t", target, "#{history_size}"])
            .ok()?
            .trim()
            .parse()
            .ok()
    }

    /// `(window_width, window_height)` of `target`.
    pub fn window_size(&self, target: &str) -> Option<(u32, u32)> {
        let size = self
            .run(&[
                "display-message",
                "-p",
                "-t",
                target,
                "#{window_width} #{window_height}",
            ])
            .ok()?;
        let mut it = size.split_whitespace().map(|n| n.parse::<u32>().ok());
        Some((it.next()??, it.next()??))
    }

    /// Lock `window-size` to `manual` on `target`'s window (best-effort for
    /// older tmux versions without the option) and resize it.
    pub fn resize_window_manual(&self, target: &str, columns: u32, rows: u32) -> Result<()> {
        let _ = self.run(&["set-option", "-w", "-t", target, "window-size", "manual"]);
        let cols = columns.to_string();
        let rows = rows.to_string();
        self.run(&["resize-window", "-t", target, "-x", &cols, "-y", &rows])
            .map(drop)
    }

    /// Whether pane `pane_id` is dead (`remain-on-exit`) or gone (verifying
    /// `#{pane_id}` to guard against `display-message` falling back to another pane).
    pub fn pane_dead_or_gone(&self, pane_id: &str) -> bool {
        let Ok(out) = self.run(&[
            "display-message",
            "-p",
            "-t",
            pane_id,
            "#{pane_id}|:|#{pane_dead}",
        ]) else {
            return true;
        };
        let Some((actual_id, dead)) = out.trim_end().split_once(SEP) else {
            return true;
        };
        actual_id != pane_id || dead.trim() == "1"
    }

    /// Server, session, window and root-process topology of `pane_id`.
    pub fn pane_topology(&self, pane_id: &str) -> Option<PaneTopology> {
        let text = self
            .run(&[
                "display-message",
                "-p",
                "-t",
                pane_id,
                "#{pane_id}|#{session_id}|#{window_id}|#{pid}|#{pane_pid}|#{pane_dead}",
            ])
            .ok()?;
        PaneTopology::parse(&text, pane_id)
    }

    /// Nine-field liveness/exit probe of `pane_id`, rejecting fallback responses
    /// whose `#{pane_id}` does not match `pane_id`.
    pub fn pane_probe(&self, pane_id: &str) -> Option<PaneProbe> {
        let out = self
            .run(&[
                "display-message",
                "-p",
                "-t",
                pane_id,
                "#{pane_id}|:|#{pane_dead}|:|#{pane_dead_status}|:|#{pane_dead_signal}|:|#{session_id}|:|#{session_created}|:|#{start_time}|:|#{pane_pid}|:|#{pane_current_command}",
            ])
            .ok()?;
        let mut parts = out.trim_end().splitn(9, SEP);
        let actual_pane_id = parts.next()?.trim();
        if actual_pane_id != pane_id {
            return None;
        }
        let dead = parts.next()?.trim() == "1";
        let dead_status = parts.next().unwrap_or_default().trim().to_string();
        let dead_signal = parts.next().unwrap_or_default().trim().to_string();
        let session_id = parts.next().unwrap_or_default().trim().to_string();
        let session_created_secs = parts.next().and_then(|s| s.trim().parse::<i64>().ok());
        let server_start_secs = parts.next().and_then(|s| s.trim().parse::<i64>().ok());
        let pane_pid = parts.next().and_then(|s| s.trim().parse::<u32>().ok());
        let pane_current_command = parts.next().unwrap_or_default().trim().to_string();
        Some(PaneProbe {
            pane_id: actual_pane_id.to_string(),
            dead,
            dead_status,
            dead_signal,
            session_id,
            session_created_secs,
            server_start_secs,
            pane_pid,
            pane_current_command,
        })
    }

    /// Current working directory of `pane_id`, rejecting fallback responses
    /// whose `#{pane_id}` does not match `pane_id`.
    pub fn pane_current_path(&self, pane_id: &str) -> Option<String> {
        let out = self
            .run(&[
                "display-message",
                "-p",
                "-t",
                pane_id,
                "#{pane_id}|:|#{pane_current_path}",
            ])
            .ok()?;
        let (actual_pane_id, path) = out.trim_end().split_once(SEP)?;
        if actual_pane_id != pane_id {
            return None;
        }
        let trimmed = path.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_string())
    }

    /// Best-effort lookup of `(session_id, session_name)` for `pane_id`,
    /// rejecting fallback responses whose `#{pane_id}` does not match `pane_id`.
    pub fn pane_session_meta(&self, pane_id: &str) -> (Option<String>, Option<String>) {
        self.run(&[
            "display-message",
            "-p",
            "-t",
            pane_id,
            "#{pane_id}|:|#{session_id}|:|#{session_name}",
        ])
        .ok()
        .and_then(|text| {
            let mut parts = text.trim_end().splitn(3, SEP);
            let actual = parts.next()?;
            if actual != pane_id {
                return None;
            }
            let id = parts.next().filter(|s| !s.is_empty()).map(String::from);
            let name = parts.next().filter(|s| !s.is_empty()).map(String::from);
            Some((id, name))
        })
        .unwrap_or((None, None))
    }
}

/// Locate the current pane from the `TMUX` / `TMUX_PANE` values a hook inherits.
/// Session id and name are looked up best-effort; failure leaves them empty.
pub fn locate(tmux_env: Option<&str>, pane_env: Option<&str>) -> Option<TmuxLoc> {
    let socket = tmux_env?.split(',').next()?.to_string();
    let pane_id = pane_env?.to_string();
    if socket.is_empty() || pane_id.is_empty() {
        return None;
    }
    let t = Tmux::with_socket(Socket::Path(socket.clone()));
    let (session_id, session_name) = t.pane_session_meta(&pane_id);
    Some(TmuxLoc {
        socket,
        session_id,
        session_name,
        pane_id,
    })
}

/// The tmux pane a process runs under: walk up its parents until one of them
/// is a pane's process.
pub fn locate_in_panes(
    pid: u32,
    parents: &std::collections::HashMap<u32, u32>,
    panes: &[(u32, String, String, String)],
    socket: &str,
) -> Option<TmuxLoc> {
    let mut current = pid;
    for _ in 0..64 {
        if let Some((_, sid, name, pane)) = panes.iter().find(|p| p.0 == current) {
            return Some(TmuxLoc {
                socket: socket.to_string(),
                session_id: Some(sid.clone()),
                session_name: Some(name.clone()),
                pane_id: pane.clone(),
            });
        }
        current = *parents.get(&current)?;
        if current <= 1 {
            return None;
        }
    }
    None
}

/// Shared root/temp directories that must never be `chmod 0700`'d or used
/// directly for private scratch files.
pub(crate) fn is_shared_temp_dir(dir: &Path) -> bool {
    dir == Path::new("/")
        || dir == Path::new("/tmp")
        || dir == Path::new("/private/tmp")
        || dir == Path::new("/var/tmp")
        || dir == Path::new("/private/var/tmp")
        || dir == std::env::temp_dir()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[derive(Default)]
    struct RecordingRunner {
        calls: RefCell<Vec<Vec<String>>>,
    }

    impl Runner for RecordingRunner {
        fn run(&self, args: &[String]) -> Result<String> {
            self.calls.borrow_mut().push(args.to_vec());
            Ok(String::new())
        }
    }

    #[test]
    fn trailing_semicolon_is_escaped_for_display_name_rename_and_send_literal() {
        let tmux = Tmux::new(RecordingRunner::default());

        tmux.set_display_name("$1", "work;").unwrap();
        tmux.rename_session("$1", "renamed;").unwrap();
        tmux.send_literal("%2", "echo hi;").unwrap();
        tmux.new_isolated_session(&IsolatedSessionSpec {
            session_name: "demo",
            cwd: "/tmp/work",
            columns: 120,
            rows: 40,
            env: &[],
            argv: &["sh"],
            role_option: "@role",
            role_value: "moss",
            display_name: Some("Moss;"),
            lock_keys: false,
        })
        .unwrap();

        let calls = tmux.runner().calls.borrow();
        assert_eq!(calls.len(), 4);
        assert_eq!(calls[0].last().map(String::as_str), Some("work\\;"));
        assert_eq!(calls[1].last().map(String::as_str), Some("renamed\\;"));
        assert_eq!(calls[2].last().map(String::as_str), Some("echo hi\\;"));
        let name_pos = calls[3]
            .iter()
            .position(|a| a == NAME_OPTION)
            .expect("NAME_OPTION present in start_isolated");
        assert_eq!(calls[3][name_pos + 1], "Moss\\;");
    }

    #[test]
    fn single_dead_pane_of_only_matches_single_dead_pane_sessions() {
        struct StaticRunner(&'static str);
        impl Runner for StaticRunner {
            fn run(&self, _args: &[String]) -> Result<String> {
                Ok(self.0.to_string())
            }
        }

        // Single dead pane -> eligible for in-place reclaim.
        let dead = Tmux::new(StaticRunner("$11|:|%11|:|1\n"));
        assert_eq!(
            dead.single_dead_pane_of("host_work"),
            Some(("$11".into(), "%11".into()))
        );

        // Single live pane -> never reclaim.
        let live = Tmux::new(StaticRunner("$11|:|%11|:|0\n"));
        assert_eq!(live.single_dead_pane_of("host_work"), None);

        // Multi-pane session even if all panes dead -> never reclaim user layout.
        let multi = Tmux::new(StaticRunner("$11|:|%11|:|1\n$11|:|%12|:|1\n"));
        assert_eq!(multi.single_dead_pane_of("host_work"), None);

        // Empty output -> None.
        let empty = Tmux::new(StaticRunner(""));
        assert_eq!(empty.single_dead_pane_of("host_work"), None);
    }
}
