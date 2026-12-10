//! Pluggable terminal multiplexer host backend abstraction (`HostBackend`) and
//! the default [`TmuxBackend`] implementation.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};

use crate::event::TmuxLoc;
use crate::tmux::{CaptureOptions, ProcessRunner, Runner, Socket, Tmux};

/// Environment variable injected by `cc-moss new --backend rex` to mark explicit
/// opt-in to the experimental Rex backend without capturing default `tmux` users'
/// ordinary `Rex.app` tabs.
pub const HOST_BACKEND_ENV: &str = "CC_MOSS_HOST_BACKEND";

/// Which multiplexer backend hosts a managed user session.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackendKind {
    #[default]
    Tmux,
    /// Reserved for experimental Rex backend (P5 T5.2).
    Rex,
}

impl BackendKind {
    pub fn as_str(self) -> &'static str {
        match self {
            BackendKind::Tmux => "tmux",
            BackendKind::Rex => "rex",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "tmux" => Some(BackendKind::Tmux),
            "rex" => Some(BackendKind::Rex),
            _ => None,
        }
    }
}

/// Runtime capabilities advertised by a [`HostBackend`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capabilities {
    pub respawn_in_place: bool,
    pub sync_name: bool,
    pub osc_status: bool,
}

/// Backend-neutral address of a hosted session and/or pane.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostHandle {
    pub backend: BackendKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endpoint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pane_id: Option<String>,
}

impl HostHandle {
    pub fn from_tmux_loc(loc: &TmuxLoc) -> Self {
        Self {
            backend: BackendKind::Tmux,
            endpoint: (!loc.socket.is_empty()).then(|| loc.socket.clone()),
            session_id: loc.session_id.clone(),
            session_name: loc.session_name.clone(),
            pane_id: (!loc.pane_id.is_empty()).then(|| loc.pane_id.clone()),
        }
    }

    pub fn to_tmux_loc(&self) -> Option<TmuxLoc> {
        if self.backend != BackendKind::Tmux {
            return None;
        }
        let socket = self.endpoint.as_ref().filter(|s| !s.is_empty())?.clone();
        let pane_id = self.pane_id.as_ref().filter(|p| !p.is_empty())?.clone();
        Some(TmuxLoc {
            socket,
            session_id: self.session_id.clone(),
            session_name: self.session_name.clone(),
            pane_id,
        })
    }

    pub fn encode(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    pub fn decode(raw: &str) -> Option<Self> {
        serde_json::from_str(raw).ok()
    }
}

/// Specification for spawning a new detached hosted session.
#[derive(Debug, Clone)]
pub struct SpawnSpec<'a> {
    pub name: &'a str,
    pub cwd: &'a str,
    pub argv: &'a [&'a str],
}

/// Metadata returned when [`HostBackend::spawn`] starts a session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpawnedSession {
    pub handle: HostHandle,
    pub pid: u32,
    pub start_command: String,
}

/// How [`HostBackend::send_text`] injects text into a pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendTextMode {
    Literal,
    BracketedPaste,
}

/// Options for [`HostBackend::send_text`].
#[derive(Debug, Clone)]
pub struct SendTextOptions<'a> {
    pub mode: SendTextMode,
    pub scratch_dir: Option<&'a Path>,
    pub buffer_name: Option<&'a str>,
}

/// Options for [`HostBackend::capture`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HostCaptureOptions {
    pub escape_sequences: bool,
    pub tail_lines: Option<usize>,
}

/// Summary row returned by [`HostBackend::list`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostedSession {
    pub handle: HostHandle,
    pub name: String,
    pub activity_ms: i64,
    pub attached: bool,
    pub path: String,
}

/// Process environment snapshot used by [`HostBackend::locate_from_env`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HostEnv {
    pub tmux: Option<String>,
    pub tmux_pane: Option<String>,
    /// Rex terminal block ID (`REX_BLOCK`, e.g. `block:<uuid>`).
    pub rex_block: Option<String>,
    /// Rex session ID (`REX_SESSION`, falling back to `REX_SESSION_ID`).
    pub rex_session_id: Option<String>,
}

impl HostEnv {
    pub fn from_process() -> Self {
        let non_empty = |key: &str| std::env::var(key).ok().filter(|v| !v.is_empty());
        Self {
            tmux: non_empty("TMUX"),
            tmux_pane: non_empty("TMUX_PANE"),
            rex_block: non_empty("REX_BLOCK"),
            rex_session_id: non_empty("REX_SESSION").or_else(|| non_empty("REX_SESSION_ID")),
        }
    }

    /// Extract the tmux socket path from `$TMUX` (`<socket>,<pid>,<session>`).
    pub fn tmux_socket(&self) -> Option<Socket> {
        let socket = self.tmux.as_deref()?.split(',').next()?.trim();
        (!socket.is_empty()).then(|| Socket::Path(socket.to_string()))
    }
}

/// Multiplexer backend contract for user sessions.
pub trait HostBackend {
    fn kind(&self) -> BackendKind;
    fn capabilities(&self) -> Capabilities;
    fn spawn(&self, spec: &SpawnSpec<'_>) -> Result<SpawnedSession>;
    fn attach_command(&self, handle: &HostHandle) -> Result<Command>;
    fn send_text(&self, handle: &HostHandle, text: &str, opts: &SendTextOptions<'_>) -> Result<()>;
    fn send_key(&self, handle: &HostHandle, key: &str) -> Result<()>;
    fn capture(&self, handle: &HostHandle, opts: HostCaptureOptions) -> Result<String>;
    fn kill(&self, handle: &HostHandle) -> Result<()>;
    fn list(&self) -> Result<Vec<HostedSession>>;
    fn locate_from_env(&self, env: &HostEnv) -> Option<HostHandle>;
}

/// Default [`HostBackend`] backed by [`Tmux`].
pub struct TmuxBackend<R: Runner = ProcessRunner> {
    socket: Socket,
    tmux: Tmux<R>,
}

impl TmuxBackend<ProcessRunner> {
    pub fn with_socket(socket: Socket) -> Self {
        let tmux = Tmux::with_socket(socket.clone());
        Self { socket, tmux }
    }

    pub fn with_timeout(socket: Socket, timeout: Duration) -> Self {
        let tmux = Tmux::with_timeout(socket.clone(), timeout);
        Self { socket, tmux }
    }

    pub fn from_loc(loc: &TmuxLoc, timeout: Duration) -> Self {
        let socket = if loc.socket.is_empty() {
            Socket::Default
        } else {
            Socket::Path(loc.socket.clone())
        };
        Self::with_timeout(socket, timeout)
    }

    pub fn for_handle(handle: &HostHandle, timeout: Duration) -> Result<Self> {
        ensure_tmux_handle(handle)?;
        let socket = Socket::from_config(handle.endpoint.as_deref());
        Ok(Self::with_timeout(socket, timeout))
    }
}

impl<R: Runner> TmuxBackend<R> {
    pub fn new(socket: Socket, tmux: Tmux<R>) -> Self {
        Self { socket, tmux }
    }

    pub fn socket(&self) -> &Socket {
        &self.socket
    }

    pub fn tmux(&self) -> &Tmux<R> {
        &self.tmux
    }
}

fn ensure_tmux_handle(handle: &HostHandle) -> Result<()> {
    if handle.backend != BackendKind::Tmux {
        bail!(
            "TmuxBackend cannot operate on {} handle",
            handle.backend.as_str()
        );
    }
    Ok(())
}

fn require_pane(handle: &HostHandle) -> Result<&str> {
    ensure_tmux_handle(handle)?;
    handle
        .pane_id
        .as_deref()
        .filter(|p| !p.is_empty())
        .ok_or_else(|| anyhow::anyhow!("tmux handle is missing pane_id"))
}

fn require_session_id(handle: &HostHandle) -> Result<&str> {
    ensure_tmux_handle(handle)?;
    handle
        .session_id
        .as_deref()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| anyhow::anyhow!("tmux handle is missing session_id"))
}

fn require_attach_target(handle: &HostHandle) -> Result<&str> {
    ensure_tmux_handle(handle)?;
    handle
        .session_id
        .as_deref()
        .filter(|s| !s.is_empty())
        .or_else(|| handle.session_name.as_deref().filter(|s| !s.is_empty()))
        .ok_or_else(|| anyhow::anyhow!("tmux handle is missing session_id and session_name"))
}

fn endpoint_from_socket(socket: &Socket) -> Option<String> {
    match socket {
        Socket::Default => None,
        Socket::Name(name) | Socket::Isolated(name) if !name.is_empty() => Some(name.clone()),
        Socket::Path(path) if !path.is_empty() => Some(path.clone()),
        Socket::Name(_) | Socket::Isolated(_) | Socket::Path(_) => None,
    }
}

fn default_scratch_dir() -> PathBuf {
    let state = crate::store_dir::state_dir();
    if state.is_absolute() && !crate::tmux::is_shared_temp_dir(&state) {
        return state;
    }
    // SAFETY: `geteuid` is an always-safe POSIX syscall with no preconditions.
    let uid = unsafe { libc::geteuid() };
    std::env::temp_dir().join(format!("cc-moss-scratch-{uid}"))
}

impl<R: Runner> HostBackend for TmuxBackend<R> {
    fn kind(&self) -> BackendKind {
        BackendKind::Tmux
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            respawn_in_place: true,
            sync_name: true,
            osc_status: true,
        }
    }

    fn spawn(&self, spec: &SpawnSpec<'_>) -> Result<SpawnedSession> {
        let pane = self.tmux.new_session(spec.name, spec.cwd, spec.argv)?;
        Ok(SpawnedSession {
            handle: HostHandle {
                backend: BackendKind::Tmux,
                endpoint: endpoint_from_socket(&self.socket),
                session_id: Some(pane.session_id),
                session_name: Some(spec.name.to_string()),
                pane_id: Some(pane.pane_id),
            },
            pid: pane.pid,
            start_command: pane.start_command,
        })
    }

    fn attach_command(&self, handle: &HostHandle) -> Result<Command> {
        let target = require_attach_target(handle)?;
        let socket = match (
            &self.socket,
            handle.endpoint.as_deref().filter(|s| !s.is_empty()),
        ) {
            (Socket::Default, Some(ep)) => Socket::from_config(Some(ep)),
            _ => self.socket.clone(),
        };
        Ok(crate::tmux::attach_command(&socket, target))
    }

    fn send_text(&self, handle: &HostHandle, text: &str, opts: &SendTextOptions<'_>) -> Result<()> {
        let pane = require_pane(handle)?;
        match opts.mode {
            SendTextMode::Literal => self.tmux.send_literal(pane, text),
            SendTextMode::BracketedPaste => {
                let default_buf = format!("cc-moss-send-{}", std::process::id());
                let buffer = opts
                    .buffer_name
                    .filter(|b| !b.is_empty())
                    .unwrap_or(&default_buf);
                let scratch_dir = opts
                    .scratch_dir
                    .map(Path::to_path_buf)
                    .unwrap_or_else(default_scratch_dir);
                let safe_name = buffer.replace(['/', '\\'], "_");
                let scratch_file = scratch_dir.join(format!("{safe_name}.txt"));
                self.tmux.paste_text(pane, buffer, &scratch_file, text)
            }
        }
    }

    fn send_key(&self, handle: &HostHandle, key: &str) -> Result<()> {
        let pane = require_pane(handle)?;
        self.tmux.send_key(pane, key)
    }

    fn capture(&self, handle: &HostHandle, opts: HostCaptureOptions) -> Result<String> {
        let pane = require_pane(handle)?;
        let start_line = opts
            .tail_lines
            .map(|lines| i64::try_from(lines).map(|n| -n).unwrap_or(i64::MIN + 1));
        self.tmux.capture_pane(
            pane,
            CaptureOptions {
                escape_sequences: opts.escape_sequences,
                start_line,
            },
        )
    }

    fn kill(&self, handle: &HostHandle) -> Result<()> {
        let session_id = require_session_id(handle)?;
        match self.tmux.kill_session(session_id) {
            Ok(()) => Ok(()),
            Err(err) if crate::tmux::is_session_already_gone(&err) => Ok(()),
            Err(err) => Err(err),
        }
    }

    fn list(&self) -> Result<Vec<HostedSession>> {
        let endpoint = endpoint_from_socket(&self.socket);
        let infos = self.tmux.session_infos_checked()?;
        Ok(infos
            .into_iter()
            .map(|info| HostedSession {
                handle: HostHandle {
                    backend: BackendKind::Tmux,
                    endpoint: endpoint.clone(),
                    session_id: Some(info.id),
                    session_name: Some(info.name.clone()),
                    pane_id: None,
                },
                name: info.name,
                activity_ms: info.activity_ms,
                attached: info.attached,
                path: info.path,
            })
            .collect())
    }

    fn locate_from_env(&self, env: &HostEnv) -> Option<HostHandle> {
        let env_socket = env.tmux_socket()?;
        if self.socket != env_socket {
            return None;
        }
        let Socket::Path(socket) = env_socket else {
            return None;
        };
        let pane_id = env.tmux_pane.as_deref()?.trim().to_string();
        if pane_id.is_empty() {
            return None;
        }
        let (session_id, session_name) = self.tmux.pane_session_meta(&pane_id);
        Some(HostHandle {
            backend: BackendKind::Tmux,
            endpoint: Some(socket),
            session_id,
            session_name,
            pane_id: Some(pane_id),
        })
    }
}

/// Dispatching wrapper routing [`HostBackend`] calls to either [`TmuxBackend`]
/// or the experimental [`crate::host_rex::RexBackend`].
pub enum AnyHostBackend {
    Tmux(TmuxBackend<ProcessRunner>),
    Rex(crate::host_rex::RexBackend<crate::host_rex::ProcessRexRunner>),
}

impl AnyHostBackend {
    pub fn for_handle(handle: &HostHandle, timeout: Duration) -> Result<Self> {
        match handle.backend {
            BackendKind::Tmux => Ok(Self::Tmux(TmuxBackend::for_handle(handle, timeout)?)),
            BackendKind::Rex => Ok(Self::Rex(crate::host_rex::RexBackend::for_handle(
                handle, timeout,
            )?)),
        }
    }
}

impl HostBackend for AnyHostBackend {
    fn kind(&self) -> BackendKind {
        match self {
            Self::Tmux(b) => b.kind(),
            Self::Rex(b) => b.kind(),
        }
    }

    fn capabilities(&self) -> Capabilities {
        match self {
            Self::Tmux(b) => b.capabilities(),
            Self::Rex(b) => b.capabilities(),
        }
    }

    fn spawn(&self, spec: &SpawnSpec<'_>) -> Result<SpawnedSession> {
        match self {
            Self::Tmux(b) => b.spawn(spec),
            Self::Rex(b) => b.spawn(spec),
        }
    }

    fn attach_command(&self, handle: &HostHandle) -> Result<Command> {
        match self {
            Self::Tmux(b) => b.attach_command(handle),
            Self::Rex(b) => b.attach_command(handle),
        }
    }

    fn send_text(&self, handle: &HostHandle, text: &str, opts: &SendTextOptions<'_>) -> Result<()> {
        match self {
            Self::Tmux(b) => b.send_text(handle, text, opts),
            Self::Rex(b) => b.send_text(handle, text, opts),
        }
    }

    fn send_key(&self, handle: &HostHandle, key: &str) -> Result<()> {
        match self {
            Self::Tmux(b) => b.send_key(handle, key),
            Self::Rex(b) => b.send_key(handle, key),
        }
    }

    fn capture(&self, handle: &HostHandle, opts: HostCaptureOptions) -> Result<String> {
        match self {
            Self::Tmux(b) => b.capture(handle, opts),
            Self::Rex(b) => b.capture(handle, opts),
        }
    }

    fn kill(&self, handle: &HostHandle) -> Result<()> {
        match self {
            Self::Tmux(b) => b.kill(handle),
            Self::Rex(b) => b.kill(handle),
        }
    }

    fn list(&self) -> Result<Vec<HostedSession>> {
        match self {
            Self::Tmux(b) => b.list(),
            Self::Rex(b) => b.list(),
        }
    }

    fn locate_from_env(&self, env: &HostEnv) -> Option<HostHandle> {
        match self {
            Self::Tmux(b) => b.locate_from_env(env),
            Self::Rex(b) => b.locate_from_env(env),
        }
    }
}
