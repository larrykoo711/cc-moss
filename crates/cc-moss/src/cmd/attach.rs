//! `cc-moss attach <name>`: jump to the tmux session of a Claude Code session.

use std::ffi::OsStr;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::Command;

use anyhow::{bail, Context, Result};
use moss_core::host::{AnyHostBackend, BackendKind, HostBackend, HostHandle, TmuxBackend};
use moss_core::registry::Registry;

use moss_core::store_dir;
use moss_core::tmux::Socket;

pub fn run(name: &str) -> Result<()> {
    let registry = Registry::open(&store_dir::registry_path())?;
    let slots = registry.slots()?;
    let slot = super::resolve(&slots, name)?;
    // A stopped session's tmux ids belong to a dead server and may now point
    // at another session.
    if crate::reconcile::slot_effective_status(slot) != moss_core::slot::Status::Running {
        bail!(tr!(
            format!(
                "`{name}` is not running right now; bring it back with `cc-moss restore {name}`"
            ),
            format!("`{name}` 现在没在运行，可以用 `cc-moss restore {name}` 把它叫回来")
        ));
    }
    if let Some(handle) = slot
        .resolved_host_handle()
        .filter(|h| h.backend == BackendKind::Rex)
    {
        return attach_handle(&handle);
    }
    let Some(loc) = slot.tmux.as_ref() else {
        if slot.agent == "claude" {
            if let Some(job) = background_job(slot) {
                // Claude Code's own way into a background session.
                let claude =
                    std::env::var("CC_MOSS_CLAUDE_BIN").unwrap_or_else(|_| "claude".into());
                let err = Command::new(claude).args(["attach", &job]).exec();
                return Err(err).context("claude attach");
            }
        }
        bail!(tr!(
            format!("`{name}` is not running in tmux"),
            format!("`{name}` 不在 tmux 里运行")
        ));
    };
    let Some(target) = loc.session_id.as_deref().or(loc.session_name.as_deref()) else {
        bail!(tr!(
            format!("`{name}` has no known tmux session"),
            format!("`{name}` 没有登记过 tmux 会话")
        ));
    };
    attach_tmux(&Socket::Path(loc.socket.clone()), target)
}

/// The background job a running slot is, when Claude Code's supervisor runs
/// it rather than a terminal (`/resume`, `claude agents`; 2.1.314).
pub fn background_job(slot: &moss_core::slot::Slot) -> Option<String> {
    if slot.agent != "claude" {
        return None;
    }
    let entry = moss_core::agent::claude::process_entry(slot.pid?, slot.pid_start.as_deref())?;
    if entry.is_background() {
        entry.job_id.filter(|j| !j.is_empty())
    } else {
        None
    }
}

/// Whether the current `$TMUX` (`<socket_path>,<pid>,<session_id>`) points to
/// the same tmux server as `socket`. Moss runs on its own `-L cc-moss-moss`
/// server, so a `$TMUX` inherited from the default server cannot `switch-client`
/// to it (tmux exits with `no current client`).
fn same_tmux_server(tmux_env: &str, socket: &Socket) -> bool {
    let env_socket = tmux_env.split(',').next().unwrap_or("").trim();
    if env_socket.is_empty() {
        return false;
    }
    let env_path = Path::new(env_socket);
    match socket {
        Socket::Path(path) => {
            if env_socket == path {
                return true;
            }
            match (std::fs::canonicalize(env_path), std::fs::canonicalize(path)) {
                (Ok(a), Ok(b)) => a == b,
                _ => false,
            }
        }
        Socket::Name(name) | Socket::Isolated(name) => {
            env_path.file_name() == Some(OsStr::new(name))
        }
        Socket::Default => env_path.file_name() == Some(OsStr::new("default")),
    }
}

/// Switch to `target` when already inside the *same* tmux server, otherwise
/// replace this process with `tmux attach-session` (stripping any foreign or
/// stale `TMUX`/`TMUX_PANE` so tmux neither errors with `no current client`
/// nor refuses nested attach).
pub fn attach_tmux(socket: &Socket, target: &str) -> Result<()> {
    if let Ok(tmux_env) = std::env::var("TMUX") {
        if same_tmux_server(&tmux_env, socket) && moss_core::tmux::switch_client(socket, target)? {
            return Ok(());
        }
        // Stale inherited $TMUX (e.g. a new terminal tab opened from a tmux
        // pane): fall through to attach-session on the current TTY.
    }
    let handle = HostHandle {
        backend: BackendKind::Tmux,
        endpoint: None,
        session_id: Some(target.to_string()),
        session_name: None,
        pane_id: None,
    };
    let mut cmd = TmuxBackend::with_socket(socket.clone()).attach_command(&handle)?;
    Err(cmd.exec()).context("tmux attach-session")
}

/// Attach or focus a session through its resolved [`HostHandle`].
pub fn attach_handle(handle: &HostHandle) -> Result<()> {
    match handle.backend {
        BackendKind::Tmux => {
            let socket = Socket::from_config(handle.endpoint.as_deref());
            let target = handle
                .session_id
                .as_deref()
                .or(handle.session_name.as_deref())
                .ok_or_else(|| anyhow::anyhow!("tmux handle has no session target"))?;
            attach_tmux(&socket, target)
        }
        BackendKind::Rex => {
            let backend = AnyHostBackend::for_handle(handle, std::time::Duration::from_secs(5))?;
            let mut cmd = backend.attach_command(handle)?;
            Err(cmd.exec()).context("rex focus")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_tmux_server_distinguishes_default_and_moss_sockets() {
        let default_env = "/private/tmp/tmux-501/default,12345,0";
        let moss_env = "/private/tmp/tmux-501/cc-moss-moss,67890,0";

        assert!(same_tmux_server(default_env, &Socket::Default));
        assert!(same_tmux_server(
            default_env,
            &Socket::Path("/private/tmp/tmux-501/default".into())
        ));
        assert!(!same_tmux_server(
            default_env,
            &Socket::Name("cc-moss-moss".into())
        ));
        assert!(!same_tmux_server(
            default_env,
            &Socket::Path("/private/tmp/tmux-501/cc-moss-moss".into())
        ));

        assert!(same_tmux_server(
            moss_env,
            &Socket::Name("cc-moss-moss".into())
        ));
        assert!(same_tmux_server(
            moss_env,
            &Socket::Isolated("cc-moss-moss".into())
        ));
        assert!(!same_tmux_server(
            default_env,
            &Socket::Isolated("cc-moss-moss".into())
        ));
        assert!(!same_tmux_server(moss_env, &Socket::Default));
        assert!(!same_tmux_server("", &Socket::Default));
    }
}
