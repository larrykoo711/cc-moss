//! Shared runtime binary staleness probe for `doctor`, `checkup`, and
//! `restart --stale-binary`. Covers managed `agy` / `claude` sessions (and Moss)
//! plus active `tmux` server processes (default/configured socket and Moss's
//! isolated socket).

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use moss_core::command::run_with_timeout;
use moss_core::config::Config;
use moss_core::moss;
use moss_core::proc;
use moss_core::registry::Registry;
use moss_core::slot::{Slot, Status};
use moss_core::stale_binary::{
    inspect_pid, is_homebrew_cellar_tmux, resolve_current_executable, BinaryObservation,
    BinaryState,
};
use moss_core::store_dir;
use serde::Serialize;

const TMUX_PID_TIMEOUT: Duration = Duration::from_millis(1500);

/// Resolved current on-disk executables for each supported runtime.
#[derive(Debug, Clone, Default)]
pub struct ExpectedBinaries {
    pub agy: Option<PathBuf>,
    pub claude: Option<PathBuf>,
    pub tmux: Option<PathBuf>,
}

impl ExpectedBinaries {
    pub fn detect() -> Self {
        let agy = super::launch::agy_bin()
            .ok()
            .and_then(|p| resolve_current_executable(Path::new(&p)));
        let claude = super::launch::claude_bin()
            .ok()
            .and_then(|p| resolve_current_executable(Path::new(&p)));
        let tmux = find_tmux_on_path().and_then(|p| resolve_current_executable(&p));
        Self { agy, claude, tmux }
    }

    pub fn for_agent(&self, agent: &str) -> Option<&Path> {
        match agent {
            "agy" => self.agy.as_deref(),
            "claude" => self.claude.as_deref(),
            _ => None,
        }
    }
}

/// Binary status of one running managed session (`agy` or `claude`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SessionBinaryStatus {
    pub slot_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub agent: String,
    pub is_moss: bool,
    pub pid: u32,
    pub state: BinaryState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub running_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected_path: Option<String>,
}

/// Binary status of one active `tmux` server process.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TmuxServerStatus {
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub socket: Option<String>,
    pub pid: u32,
    pub state: BinaryState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub running_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected_path: Option<String>,
    /// True on macOS when a Homebrew Cellar `tmux` server is stale: restarting
    /// onto a new `/Cellar/tmux/<ver>/bin/tmux` path also invalidates the old
    /// ad-hoc Full Disk Access entry in System Settings.
    pub macos_tcc_regrant_needed: bool,
}

/// Aggregated snapshot of runtime binary health across sessions and tmux servers.
#[derive(Debug, Clone, Default, Serialize)]
pub struct RuntimeBinaryReport {
    pub unlinked_count: usize,
    pub outdated_count: usize,
    pub sessions: Vec<SessionBinaryStatus>,
    pub tmux_servers: Vec<TmuxServerStatus>,
}

impl RuntimeBinaryReport {
    pub fn unlinked_sessions(&self) -> Vec<&SessionBinaryStatus> {
        self.sessions
            .iter()
            .filter(|s| s.state == BinaryState::Unlinked)
            .collect()
    }

    pub fn outdated_sessions(&self) -> Vec<&SessionBinaryStatus> {
        self.sessions
            .iter()
            .filter(|s| s.state == BinaryState::Outdated)
            .collect()
    }

    pub fn stale_tmux_servers(&self) -> Vec<&TmuxServerStatus> {
        self.tmux_servers
            .iter()
            .filter(|t| t.state.is_stale())
            .collect()
    }

    pub fn has_stale_non_moss_sessions(&self) -> bool {
        self.sessions
            .iter()
            .any(|s| !s.is_moss && s.state.is_stale())
    }

    pub fn has_stale_moss(&self) -> bool {
        self.sessions
            .iter()
            .any(|s| s.is_moss && s.state.is_stale())
    }
}

/// Inspect a single running slot's live process executable against `expected`.
/// Returns `None` when the slot is not running or has no recorded PID.
pub fn inspect_slot(
    slot: &Slot,
    status: Status,
    expected: &ExpectedBinaries,
) -> Option<BinaryObservation> {
    if status != Status::Running {
        return None;
    }
    let pid = slot.pid?;
    if !proc::is_alive(pid, slot.pid_start.as_deref()) {
        return None;
    }
    Some(inspect_pid(
        pid,
        &slot.agent,
        expected.for_agent(&slot.agent),
    ))
}

/// Scan all currently running slots in `registry.db` plus active `tmux` servers.
pub fn scan_all() -> RuntimeBinaryReport {
    let expected = ExpectedBinaries::detect();
    let reg_path = store_dir::registry_path();
    let slots = if reg_path.exists() {
        Registry::open(&reg_path)
            .and_then(|r| r.slots())
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    scan_slots_and_tmux(&slots, &expected)
}

/// Scan `slots` only (skipping tmux server subprocess probes) using pre-resolved `expected` paths.
/// Used by the 60s background binary-drift patrol so idle/isolated runs never spawn `tmux`.
pub fn scan_slots_only(slots: &[Slot], expected: &ExpectedBinaries) -> Vec<SessionBinaryStatus> {
    let mut sessions = Vec::new();
    for slot in slots {
        if slot.is_archived() {
            continue;
        }
        let status = slot.effective_status(proc::is_alive);
        let Some(obs) = inspect_slot(slot, status, expected) else {
            continue;
        };
        if obs.state == BinaryState::Unknown {
            continue;
        }
        sessions.push(SessionBinaryStatus {
            slot_id: slot.slot_id.clone(),
            name: slot.name.clone(),
            agent: slot.agent.clone(),
            is_moss: slot.is_moss(),
            pid: obs.pid,
            state: obs.state,
            running_path: obs.running_path,
            expected_path: obs.expected_path,
        });
    }
    sessions
}

/// Scan `slots` and active `tmux` servers using pre-resolved `expected` paths.
pub fn scan_slots_and_tmux(slots: &[Slot], expected: &ExpectedBinaries) -> RuntimeBinaryReport {
    let sessions = scan_slots_only(slots, expected);
    let tmux_servers = inspect_tmux_servers(expected);
    let unlinked_count = sessions
        .iter()
        .filter(|s| s.state == BinaryState::Unlinked)
        .count()
        + tmux_servers
            .iter()
            .filter(|t| t.state == BinaryState::Unlinked)
            .count();
    let outdated_count = sessions
        .iter()
        .filter(|s| s.state == BinaryState::Outdated)
        .count()
        + tmux_servers
            .iter()
            .filter(|t| t.state == BinaryState::Outdated)
            .count();
    RuntimeBinaryReport {
        unlinked_count,
        outdated_count,
        sessions,
        tmux_servers,
    }
}

fn inspect_tmux_servers(expected: &ExpectedBinaries) -> Vec<TmuxServerStatus> {
    let mut targets: Vec<(String, Option<String>)> = Vec::new();
    let test_isolated = std::env::var_os("CC_MOSS_FORBID_LAUNCHCTL").is_some();
    if let Ok(cfg) = Config::load() {
        if let Some(sock) = cfg.tmux_socket() {
            targets.push((format!("tmux ({sock})"), Some(sock)));
        } else if !test_isolated {
            targets.push(("tmux (default)".to_string(), None));
        }
    } else if !test_isolated {
        targets.push(("tmux (default)".to_string(), None));
    }
    if !test_isolated {
        targets.push(("tmux (moss)".to_string(), Some(moss::SOCKET.to_string())));
    }

    let mut seen_pids = HashSet::new();
    let mut out = Vec::new();
    for (label, socket) in targets {
        let Some(pid) = query_tmux_server_pid(socket.as_deref()) else {
            continue;
        };
        if !seen_pids.insert(pid) {
            continue;
        }
        let obs = inspect_pid(pid, "tmux", expected.tmux.as_deref());
        if obs.state == BinaryState::Unknown {
            continue;
        }
        let cellar = obs
            .running_path
            .as_deref()
            .is_some_and(|p| is_homebrew_cellar_tmux(Path::new(p)))
            || obs
                .expected_path
                .as_deref()
                .is_some_and(|p| is_homebrew_cellar_tmux(Path::new(p)));
        out.push(TmuxServerStatus {
            label,
            socket,
            pid,
            state: obs.state,
            running_path: obs.running_path,
            expected_path: obs.expected_path,
            macos_tcc_regrant_needed: cfg!(target_os = "macos") && obs.state.is_stale() && cellar,
        });
    }
    out
}

fn query_tmux_server_pid(socket: Option<&str>) -> Option<u32> {
    let mut cmd = Command::new("tmux");
    cmd.env_remove("TMUX")
        .env_remove("TMUX_PANE")
        .stdin(Stdio::null());
    if let Some(sock) = socket {
        if sock.contains('/') {
            cmd.args(["-S", sock]);
        } else {
            cmd.args(["-L", sock]);
        }
    }
    cmd.args(["display-message", "-p", "#{pid}"]);
    let out = run_with_timeout(&mut cmd, TMUX_PID_TIMEOUT).ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse::<u32>()
        .ok()
        .filter(|&p| p > 0)
}

fn find_tmux_on_path() -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let candidate = dir.join("tmux");
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}
