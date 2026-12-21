//! `cc-moss daemon`: one resident process per user, kept alive by launchd.
//!
//! `run` is what launchd starts: it takes the single-instance lock, writes
//! its status and a heartbeat, and stops cleanly on SIGTERM. `start`, `stop`
//! and `status` are for people and the app; `install` and `uninstall` place
//! and remove the LaunchAgent. While it runs it looks after Moss
//! ([`super::moss::Looker`]).

use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use moss_core::daemon::{self, lock, plist, status, Paths, LABEL};
use moss_core::debug::{DebugEvent, DebugLevel};
use moss_core::network::{NetworkMonitor, NetworkTransition};
use moss_core::platform::Platform;
use moss_core::proc;
use moss_core::slot::{now_ms, rfc3339};
use moss_core::stale_binary::{self, PidPath};

use super::{app, install, setup};

const VERSION: &str = env!("CARGO_PKG_VERSION");

// ---------------------------------------------------------------- run

/// Raise the process soft `RLIMIT_NOFILE` ceiling so the LaunchAgent daemon
/// (which macOS starts with a 256-FD soft limit) never hits `EMFILE` under
/// concurrent Web Console SSE streams, SQLite handles, and patrol subprocesses.
#[cfg(unix)]
pub(crate) fn raise_nofile_rlimit(target: u64) -> Option<(u64, u64)> {
    let mut rl = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: `rl` points to a valid initialized `libc::rlimit`.
    if unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut rl) } != 0 {
        return None;
    }
    #[allow(clippy::unnecessary_cast)]
    let before = rl.rlim_cur as u64;
    if before >= target {
        return Some((before, before));
    }
    #[allow(clippy::unnecessary_cast)]
    let hard = rl.rlim_max as u64;
    #[allow(clippy::unnecessary_cast)]
    let desired = if hard == libc::RLIM_INFINITY as u64 {
        target
    } else {
        target.min(hard)
    };
    if desired <= before {
        return Some((before, before));
    }
    rl.rlim_cur = desired as libc::rlim_t;
    // SAFETY: raising the soft FD limit within `rlim_max` requires no privileges.
    if unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &rl) } == 0 {
        return Some((before, desired));
    }
    let fallback = 4096u64.min(desired);
    if fallback > before {
        rl.rlim_cur = fallback as libc::rlim_t;
        // SAFETY: fallback soft FD limit is <= `desired` <= `rlim_max`.
        if unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &rl) } == 0 {
            return Some((before, fallback));
        }
    }
    None
}

/// `cc-moss daemon run`, in the foreground. False when another daemon
/// already holds the lock (exit 1).
pub fn run() -> Result<bool> {
    // Files root made here would lock the user's own daemon out for good.
    not_as_root()?;
    #[cfg(unix)]
    let _ = raise_nofile_rlimit(8192);
    let paths = Paths::current();
    moss_core::store_dir::ensure_private_dir(&paths.dir)
        .with_context(|| format!("{}", paths.dir.display()))?;
    let Some(_lock) =
        lock::try_acquire(&paths.lock).with_context(|| format!("{}", paths.lock.display()))?
    else {
        let pid = status::read(&paths.status).map(|s| s.pid);
        let line = match pid {
            Some(pid) => format!("another daemon is running (pid {pid}); exiting"),
            None => "another daemon is running; exiting".to_string(),
        };
        let _ = daemon::append_log(&paths.log, &stamp(&line));
        if under_launchd() {
            // launchd starts this copy again 30 seconds after each exit for
            // as long as another daemon (one run in a terminal) holds the
            // lock: wait between tries, and keep its stderr.log small.
            for out in [&paths.stdout, &paths.stderr] {
                let _ = daemon::truncate_if_large(out);
            }
            std::thread::sleep(busy_wait());
            return Ok(false);
        }
        eprintln!(
            "{}",
            match pid {
                Some(pid) => tr!(
                    format!("cc-moss daemon is already running (pid {pid})."),
                    format!("cc-moss 守护进程已经在运行了（pid {pid}）。")
                ),
                None => tr!(
                    "cc-moss daemon is already running.".to_string(),
                    "cc-moss 守护进程已经在运行了。".to_string()
                ),
            }
        );
        return Ok(false);
    };
    for out in [&paths.stdout, &paths.stderr] {
        let _ = daemon::truncate_if_large(out);
    }
    let stop = Arc::new(AtomicBool::new(false));
    for signal in [
        signal_hook::consts::SIGTERM,
        signal_hook::consts::SIGINT,
        signal_hook::consts::SIGHUP,
    ] {
        signal_hook::flag::register(signal, Arc::clone(&stop))
            .context("cannot listen for signals")?;
    }

    let pid = std::process::id();
    let started_ms = now_ms();
    // Capture previous heartbeat BEFORE overwriting status.json so BootRecovery
    // can distinguish a real OS reboot from a same-boot daemon restart.
    let prev_heartbeat_ms = status::read(&paths.status)
        .map(|s| s.heartbeat_ms)
        .or_else(|| super::host::read_last_heartbeat_ms(&paths.dir));
    let mut stored = status::Stored {
        schema: 1,
        pid,
        // `ps` may be slow right after login; without a start time the
        // status leans on the heartbeat alone.
        pid_start: (0..3).find_map(|_| proc::start_time(pid)),
        version: VERSION.to_string(),
        started_ms,
        heartbeat_ms: started_ms,
    };
    status::write(&paths.status, &stored).with_context(|| format!("{}", paths.status.display()))?;
    super::host::write_last_heartbeat_ms(&paths.dir, started_ms);
    log(&paths, &format!("started: pid {pid}, version {VERSION}"));

    // Non-blocking startup auto-reconcile: whenever the daemon boots after an upgrade
    // or restart, silently align built-in skills, hooks, CLI symlinks, and `t` alias
    // so users never have to click manual "sync built-in" buttons.
    let state_dir = moss_core::store_dir::state_dir();
    let cfg_path = moss_core::config::config_path();
    if std::env::var_os("CC_MOSS_FORBID_LAUNCHCTL").is_none()
        && !state_dir.starts_with(std::env::temp_dir())
    {
        let log_path = paths.log.clone();
        let boot_state = state_dir.clone();
        let boot_cfg = cfg_path.clone();
        let _ = std::thread::Builder::new()
            .name("daemon-boot-reconcile".to_string())
            .spawn(move || {
                match setup::reconcile_quiet() {
                    Ok(updated) if !updated.is_empty() => {
                        let _ = daemon::append_log(
                            &log_path,
                            &stamp(&format!(
                                "boot reconcile updated {} item(s): {}",
                                updated.len(),
                                updated.join(", ")
                            )),
                        );
                    }
                    Ok(_) => {}
                    Err(err) => {
                        let _ = daemon::append_log(
                            &log_path,
                            &stamp(&format!("boot reconcile skipped/error: {err:#}")),
                        );
                    }
                }
                let exe = setup::hook_exe().unwrap_or_else(|_| "cc-moss".into());
                match sync_existing_moss_home_managed_files(&boot_state, &boot_cfg, &exe) {
                    Ok(updated) if !updated.is_empty() => {
                        let _ = daemon::append_log(
                            &log_path,
                            &stamp(&format!(
                                "boot moss-home sync materialized {} managed file(s)",
                                updated.len()
                            )),
                        );
                    }
                    Ok(_) => {}
                    Err(err) => {
                        let _ = daemon::append_log(
                            &log_path,
                            &stamp(&format!("boot moss-home sync skipped/error: {err:#}")),
                        );
                    }
                }
            });
    }

    let request_worker = super::api_failure::worker(Arc::clone(&stop));
    let search_worker = super::find::worker(Arc::clone(&stop));
    let say = |line: &str| log(&paths, line);
    let mut network_monitor = NetworkMonitor::new(&state_dir);
    let mut slack_supervisor =
        super::slack::SlackSupervisor::new(state_dir.clone(), cfg_path.clone(), Arc::clone(&stop));
    slack_supervisor.set_network_signals(
        network_monitor.offline_flag(),
        network_monitor.recovered_wake_flag(),
        network_monitor.transport_failure_flag(),
    );
    let mut proactive_supervisor = super::proactive::ProactiveSupervisor::new(
        state_dir.clone(),
        cfg_path.clone(),
        Arc::clone(&stop),
    );
    proactive_supervisor.set_network_offline(network_monitor.offline_flag());
    let mut web_supervisor = super::web::WebConsoleSupervisor::new(
        state_dir.clone(),
        cfg_path.clone(),
        Arc::clone(&stop),
    );
    let mut mesh_supervisor = super::mesh_supervisor::MeshSupervisor::new(
        state_dir.clone(),
        cfg_path.clone(),
        Arc::clone(&stop),
    );
    let beat = heartbeat();
    let mut next = Instant::now() + beat;
    let mut moss = super::moss::Looker::new(&state_dir, &say);
    let mut worker_pool = super::moss_worker::ChannelWorkerPool::new(&state_dir, &say);
    let mut tidy = super::archive::Tidy::new(&state_dir);
    let mut steward_hygiene = super::proactive::StewardHygieneRunner::new(
        state_dir.clone(),
        cfg_path.clone(),
        Arc::clone(&stop),
    );
    let mut provider = super::provider::Watcher::new(&state_dir);
    let mut keep_awake = super::host::KeepAwake::new(&state_dir, cfg_path.clone(), pid);
    let mut boot_recovery = super::host::BootRecovery::new(
        &state_dir,
        cfg_path.clone(),
        prev_heartbeat_ms,
        Arc::clone(&stop),
    );
    let mut tmux_loss_watcher =
        super::host::TmuxLossWatcher::new(&state_dir, cfg_path.clone(), Arc::clone(&stop));
    let mut tmux_health_watch =
        super::host::TmuxHealthWatch::new(&state_dir, cfg_path, Arc::clone(&stop));
    let mut slot_courier = super::slot_courier::SlotCourier::new(state_dir.clone());
    const SLOT_COURIER_EVERY: Duration = Duration::from_millis(500);
    let mut next_slot_courier = Instant::now();
    let self_binary_every = self_binary_check_interval();
    let mut self_binary = SelfBinaryWatcher::for_current_process();
    let mut next_self_binary = Instant::now() + self_binary_every;
    let mut stop_reason = "asked to".to_string();
    const WORKERS_STATUS_EVERY: Duration = Duration::from_secs(60);
    let mut next_workers_status = Instant::now();
    let mut last_workers_semantic: Option<moss_core::proactive::WorkersStatusSnapshot> = None;
    let mut had_active_workers_status = false;
    while !stop.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(100));
        let now = Instant::now();
        match network_monitor.tick(now, now_ms()) {
            NetworkTransition::None => {}
            NetworkTransition::WentOffline { reason } => {
                log(
                    &paths,
                    &format!("network: offline detected ({reason}); entering offline hibernation"),
                );
                DebugEvent::builder(DebugLevel::Warn, "daemon", "network_offline")
                    .decision("hibernate")
                    .reason(reason)
                    .emit();
            }
            NetworkTransition::Recovering => {
                log(
                    &paths,
                    "network: connectivity returned; verifying stability before recovery",
                );
            }
            NetworkTransition::Recovered {
                offline_duration_ms,
            } => {
                log(
                    &paths,
                    &format!(
                        "network: connectivity recovered after {offline_duration_ms}ms; running NetworkRestore"
                    ),
                );
                DebugEvent::builder(DebugLevel::Info, "daemon", "network_recovered")
                    .decision("restore")
                    .data(serde_json::json!({
                        "offline_duration_ms": offline_duration_ms,
                    }))
                    .emit();
                slack_supervisor.wake_worker();
                if let Some(moss) = moss.as_mut() {
                    moss.on_network_recovered(now, &say);
                }
                boot_recovery.on_network_recovered(now, &say);
                mesh_supervisor.on_network_recovered(&say);
            }
        }
        let is_offline = network_monitor.is_offline();
        if let Some(moss) = moss.as_mut() {
            moss.tick_with_network(now, is_offline, &say);
        }
        slack_supervisor.tick(now, &say);
        proactive_supervisor.tick(now, &say);
        web_supervisor.tick(now, &say);
        mesh_supervisor.tick(now, boot_recovery.is_restoring(), &say);
        if let Some(pool) = worker_pool.as_mut() {
            pool.tick(now, &say);
        }
        let workers_active = worker_pool.as_ref().is_some_and(|p| p.is_enabled());
        if state_dir.is_absolute() && (workers_active || had_active_workers_status) {
            let now_millis = now_ms();
            let snap = match worker_pool.as_ref().filter(|p| p.is_enabled()) {
                Some(pool) => pool.status_snapshot(now, now_millis),
                None => moss_core::proactive::WorkersStatusSnapshot {
                    schema: moss_core::proactive::WORKERS_STATUS_SCHEMA,
                    updated_at: rfc3339(now_millis),
                    workers: Vec::new(),
                },
            };
            let semantic = snap.semantic_key();
            let changed = last_workers_semantic.as_ref() != Some(&semantic);
            if changed || (workers_active && now >= next_workers_status) {
                if let Err(e) = moss_core::proactive::write_workers_status(&state_dir, &snap) {
                    log(&paths, &format!("error: workers-status.json: {e:#}"));
                } else {
                    last_workers_semantic = Some(semantic);
                    had_active_workers_status = workers_active;
                }
                next_workers_status = now + WORKERS_STATUS_EVERY;
            }
        }
        tidy.tick(now, &say);
        steward_hygiene.tick(now, &say);
        provider.tick(now, &say);
        keep_awake.tick(now, &say);
        boot_recovery.tick_with_network(now, is_offline, &say);
        if boot_recovery.take_just_finished() {
            if let Some(moss) = moss.as_mut() {
                moss.on_network_recovered(now, &say);
            }
            boot_recovery.spawn_agy_login_heal(&say);
        }
        tmux_loss_watcher.tick(now, &say);
        tmux_health_watch.tick(now, &say);
        if now >= next_slot_courier {
            next_slot_courier = now + SLOT_COURIER_EVERY;
            tick_slot_courier_and_compact_watchdog(&state_dir, &mut slot_courier, &say);
        }
        if now >= next_self_binary {
            next_self_binary = now + self_binary_every;
            if let Some(watcher) = self_binary.as_mut() {
                let live_path = stale_binary::pid_executable_path(pid);
                match watcher.poll(&live_path) {
                    SelfBinaryAction::Continue | SelfBinaryAction::Pending => {}
                    SelfBinaryAction::Missing(reason) => {
                        log(&paths, &format!("warn: self binary unavailable ({reason})"));
                        DebugEvent::builder(DebugLevel::Warn, "daemon", "self_binary_missing")
                            .decision("warn")
                            .reason(reason)
                            .emit();
                    }
                    SelfBinaryAction::HandOffToLaunchd(reason) => {
                        if under_launchd() || allow_self_restart_in_test() {
                            log(
                                &paths,
                                &format!(
                                    "self-heal: executable replaced on disk ({reason}); handing off to launchd"
                                ),
                            );
                            DebugEvent::builder(DebugLevel::Info, "daemon", "self_binary_replaced")
                                .decision("restart")
                                .reason(reason.clone())
                                .emit();
                            stop_reason = format!("self binary replaced ({reason})");
                            stop.store(true, Ordering::Relaxed);
                        } else {
                            log(
                                &paths,
                                &format!(
                                    "warn: executable replaced on disk ({reason}); run `cc-moss daemon restart` to switch"
                                ),
                            );
                            DebugEvent::builder(DebugLevel::Warn, "daemon", "self_binary_stale")
                                .decision("warn")
                                .reason(reason)
                                .emit();
                        }
                    }
                }
            }
        }
        if Instant::now() >= next {
            stored.heartbeat_ms = now_ms();
            if let Err(e) = status::write(&paths.status, &stored) {
                log(&paths, &format!("error: heartbeat: {e}"));
            }
            super::host::write_last_heartbeat_ms(&paths.dir, stored.heartbeat_ms);
            next = Instant::now() + beat;
        }
    }
    if let Some(moss) = moss.as_mut() {
        moss.shutdown(&say);
    }
    if let Some(pool) = worker_pool.as_mut() {
        pool.shutdown(&say);
    }
    if state_dir.is_absolute() && had_active_workers_status {
        let empty = moss_core::proactive::WorkersStatusSnapshot {
            schema: moss_core::proactive::WORKERS_STATUS_SCHEMA,
            updated_at: rfc3339(now_ms()),
            workers: Vec::new(),
        };
        let _ = moss_core::proactive::write_workers_status(&state_dir, &empty);
    }
    keep_awake.stop(&say);
    boot_recovery.join();
    tmux_loss_watcher.join();
    tmux_health_watch.join();
    mesh_supervisor.join();
    web_supervisor.stop_and_join();
    proactive_supervisor.stop_and_join(&say);
    steward_hygiene.join();
    slack_supervisor.stop_and_join(&say);
    search_worker.thread().unpark();
    if search_worker.join().is_err() {
        log(&paths, "error: search index worker stopped unexpectedly");
    }
    request_worker.thread().unpark();
    if request_worker.join().is_err() {
        log(&paths, "error: request scan worker stopped unexpectedly");
    }
    log(&paths, &format!("stopping: {stop_reason}"));
    let _ = status::remove_if_ours(&paths.status, pid);
    Ok(true)
}

/// Every 30 seconds; debug builds (the tests) may say otherwise.
fn heartbeat() -> Duration {
    test_millis("CC_MOSS_DAEMON_HEARTBEAT_MS").unwrap_or(daemon::HEARTBEAT)
}

/// How often the daemon checks whether its own on-disk executable was replaced
/// (e.g. app bundle replacement or Homebrew upgrade without explicit `daemon restart`).
fn self_binary_check_interval() -> Duration {
    test_millis("CC_MOSS_DAEMON_SELF_CHECK_MS").unwrap_or(Duration::from_secs(5))
}

fn allow_self_restart_in_test() -> bool {
    app::test_override("CC_MOSS_TEST_SELF_RESTART").is_some()
}

/// Snapshot of a regular executable file on disk used to verify both replacement
/// and copy/codesign stability across consecutive ticks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FileFingerprint {
    dev: u64,
    ino: u64,
    len: u64,
    mtime: i64,
    mtime_nsec: i64,
}

impl FileFingerprint {
    fn from_executable(path: &Path) -> Option<Self> {
        let meta = std::fs::metadata(path).ok()?;
        if !meta.is_file() || meta.len() == 0 {
            return None;
        }
        if meta.permissions().mode() & 0o111 == 0 {
            return None;
        }
        Some(Self {
            dev: meta.dev(),
            ino: meta.ino(),
            len: meta.len(),
            mtime: meta.mtime(),
            mtime_nsec: meta.mtime_nsec(),
        })
    }

    fn same_inode(self, other: Self) -> bool {
        self.dev == other.dev && self.ino == other.ino
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum SelfBinaryAction {
    Continue,
    /// Replacement detected; waiting one extra tick so copy/codesign settles.
    Pending,
    /// Executable is absent or non-executable on disk (e.g. uninstalled); warn once.
    Missing(String),
    /// A new, settled, valid executable sits at `startup_path`; safe to hand off to launchd.
    HandOffToLaunchd(String),
}

struct SelfBinaryWatcher {
    startup_path: PathBuf,
    startup_fp: FileFingerprint,
    pending_fp: Option<FileFingerprint>,
    missing_reported: bool,
    unsupervised_reported: bool,
}

impl SelfBinaryWatcher {
    fn for_current_process() -> Option<Self> {
        let startup_path = std::env::current_exe().ok()?;
        Self::new(startup_path)
    }

    fn new(startup_path: PathBuf) -> Option<Self> {
        let startup_fp = FileFingerprint::from_executable(&startup_path)?;
        Some(Self {
            startup_path,
            startup_fp,
            pending_fp: None,
            missing_reported: false,
            unsupervised_reported: false,
        })
    }

    fn poll(&mut self, live_pid_path: &PidPath) -> SelfBinaryAction {
        let Some(disk_fp) = FileFingerprint::from_executable(&self.startup_path) else {
            self.pending_fp = None;
            if !self.missing_reported {
                self.missing_reported = true;
                return SelfBinaryAction::Missing(format!(
                    "{} missing or not executable",
                    self.startup_path.display()
                ));
            }
            return SelfBinaryAction::Continue;
        };
        self.missing_reported = false;

        let inode_replaced = !disk_fp.same_inode(self.startup_fp);
        let live_diverged = match live_pid_path {
            PidPath::Unlinked => Some("running_inode_unlinked".to_string()),
            PidPath::Found(live) if live != &self.startup_path => {
                // Compare canonical paths only when inode still matches to avoid symlink false positives.
                let live_canon = std::fs::canonicalize(live).ok();
                let start_canon = std::fs::canonicalize(&self.startup_path).ok();
                if live_canon.is_some() && live_canon == start_canon {
                    None
                } else {
                    Some(format!("running_from_{}", live.display()))
                }
            }
            _ => None,
        };

        if !inode_replaced && live_diverged.is_none() {
            self.pending_fp = None;
            self.unsupervised_reported = false;
            return SelfBinaryAction::Continue;
        }

        // Require the replacement binary's (dev, ino, len, mtime) to be identical on
        // two consecutive polls so we never exit mid-`ditto` / mid-`codesign`.
        if self.pending_fp != Some(disk_fp) {
            self.pending_fp = Some(disk_fp);
            return SelfBinaryAction::Pending;
        }

        if self.unsupervised_reported {
            return SelfBinaryAction::Continue;
        }
        self.unsupervised_reported = true;
        let reason = match (inode_replaced, live_diverged) {
            (true, Some(live)) => format!("inode_replaced; {live}"),
            (true, None) => "inode_replaced".to_string(),
            (false, Some(live)) => live,
            (false, None) => "replaced".to_string(),
        };
        SelfBinaryAction::HandOffToLaunchd(reason)
    }
}

/// How long a copy launchd started waits when another daemon has the lock.
fn busy_wait() -> Duration {
    test_millis("CC_MOSS_DAEMON_BUSY_WAIT_MS").unwrap_or(Duration::from_secs(5 * 60))
}

/// A duration in milliseconds that only debug builds read from `var`.
fn test_millis(var: &str) -> Option<Duration> {
    app::test_override(var)
        .and_then(|v| v.to_str()?.parse().ok())
        .map(Duration::from_millis)
}

/// launchd names the job it started in `XPC_SERVICE_NAME`.
fn under_launchd() -> bool {
    std::env::var("XPC_SERVICE_NAME").as_deref() == Ok(LABEL)
}

fn stamp(line: &str) -> String {
    format!("{} {line}", rfc3339(now_ms()))
}

fn log(paths: &Paths, line: &str) {
    let _ = daemon::append_log(&paths.log, &stamp(line));
}

/// Sync managed `PERSONA_DIALS.md` (OwnerMain + active Plane B workers) and newly
/// shipped built-in managed files (`CLAUDE.md` / `AGENTS.md`, `SECURITY.md`,
/// `skills/moss-*/SKILL.md`, and hooks/settings) into an existing `<moss_home>` on
/// daemon startup WITHOUT restarting Moss's live tmux session and WITHOUT creating
/// `<moss_home>` if Moss was never initialized. User files (`IDENTITY.md`, `SOUL.md`,
/// `USER.md`, `HEARTBEAT.md`, `MEMORY.md`), `skills-user/`, and L1 `skill-overrides/`
/// are strictly preserved.
pub(crate) fn sync_existing_moss_home_managed_files(
    state_dir: &Path,
    cfg_path: &Path,
    exe: &str,
) -> Result<Vec<PathBuf>> {
    let home = moss_core::moss::home_dir(state_dir);
    let Ok(meta) = std::fs::symlink_metadata(&home) else {
        return Ok(Vec::new());
    };
    if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
        return Ok(Vec::new());
    }
    let cfg = moss_core::config::Config::load_from(cfg_path).unwrap_or_default();
    let backend = cfg.moss.backend;
    let mode = cfg.moss.mode;

    // 1. Sync `PERSONA_DIALS.md` across OwnerMain and active Plane B workers FIRST so
    //    `files_for_mode` embeds the newly upgraded dials into `CLAUDE.md` / `AGENTS.md`.
    let mut updated = Vec::new();
    let synced_dials = moss_core::moss::home::sync_persona_dials_everywhere_for_mode(
        state_dir,
        cfg.moss.persona,
        mode,
    )
    .with_context(|| format!("sync PERSONA_DIALS.md in {}", state_dir.display()))?;
    if synced_dials > 0 {
        updated.push(home.join(moss_core::moss::home::PERSONA_DIALS_FILE));
    }

    // 2. Refresh all managed built-in skills (`skills/moss-*/SKILL.md`) and templates
    //    without overwriting user-custom `SOUL.md` / `USER.md` / `MEMORY.md` / `skills-user/`.
    let files = super::moss::files_for_mode(backend, mode, exe, state_dir);
    let outcome = moss_core::moss::home::lay_out_for(&home, backend, &files)
        .with_context(|| format!("sync managed files in {}", home.display()))?;
    updated.extend(outcome.updated);
    Ok(updated)
}

/// Tick [`super::slot_courier::SlotCourier`] and the 90s `/compact` hung watchdog
/// without opening SQLite on idle ticks when neither pending per-slot inboxes nor
/// active compact watches exist.
fn tick_slot_courier_and_compact_watchdog(
    state_dir: &Path,
    courier: &mut super::slot_courier::SlotCourier,
    say: &dyn Fn(&str),
) {
    let has_pending_inboxes = moss_core::slot_inbox::list_slots_with_pending(state_dir)
        .is_ok_and(|list| !list.is_empty());
    let has_compact_watches = super::slot_courier::compact_watches_path(state_dir).exists();
    if !has_pending_inboxes && !has_compact_watches {
        return;
    }
    let db = state_dir.join("registry.db");
    if !db.exists() {
        return;
    }
    let Ok(registry) = moss_core::registry::Registry::open_read_only(&db) else {
        return;
    };
    let Ok(slots) = registry.slots() else {
        return;
    };
    let now = now_ms();
    if has_pending_inboxes {
        let _ = courier.tick(&slots, now, say);
    }
    if has_compact_watches {
        for alert in super::slot_courier::tick_compact_watches(state_dir, &slots, now) {
            say(&format!(
                "compact-watchdog: slot `{}` ({}) hung >90s -> alerted {}",
                alert.slot_name, alert.slot_id, alert.routed_to
            ));
        }
    }
}

// ---------------------------------------------------------------- status

/// What `status` says, from the status file and whether its pid is still
/// that process.
pub fn report() -> status::Report {
    let stored = status::read(&daemon_paths().status);
    status::report(stored.as_ref(), now_ms(), proc::liveness)
}

/// The daemon's files. Where its LaunchAgent says when there is one: the
/// app (started from the Dock) and a shell with its own CC_MOSS_STATE_DIR
/// or XDG_STATE_HOME then still look where the daemon writes.
fn daemon_paths() -> Paths {
    Paths::new(&state())
}

/// The state directory the daemon uses: its LaunchAgent's, else this one.
pub fn state() -> PathBuf {
    pinned_state().unwrap_or_else(moss_core::store_dir::state_dir)
}

/// The PATH the installed LaunchAgent gives the daemon.
pub fn pinned_path() -> Option<String> {
    pinned_value("PATH")
}

/// The config file the installed LaunchAgent pins.
pub fn pinned_config() -> Option<PathBuf> {
    pinned_value("CC_MOSS_CONFIG").map(PathBuf::from)
}

/// One of the installed LaunchAgent's environment variables.
fn pinned_value(name: &str) -> Option<String> {
    if !applies() {
        return None;
    }
    let text = std::fs::read_to_string(Launchd::plist_path().ok()?).ok()?;
    plist::environment_value(&text, name).filter(|s| !s.is_empty())
}

/// The state directory the installed LaunchAgent pins.
fn pinned_state() -> Option<PathBuf> {
    pinned_value("CC_MOSS_STATE_DIR").map(PathBuf::from)
}

/// `cc-moss daemon status [--json]`.
pub fn print_status(json: bool) -> Result<()> {
    let r = report();
    if json {
        println!("{}", serde_json::to_string(&r)?);
        return Ok(());
    }
    println!("{}", describe(&r));
    if let Some(have) = r.version.as_deref().filter(|v| *v != VERSION) {
        println!(
            "{}",
            tr!(
                format!("It runs {have}; `cc-moss install` swaps in {VERSION}."),
                format!("它跑的是 {have}；运行 `cc-moss install` 换成 {VERSION}。")
            )
        );
    }
    Ok(())
}

/// One line about the daemon, for `status` and `doctor`.
pub fn describe(r: &status::Report) -> String {
    if !r.running {
        return tr!(
            "The cc-moss daemon is not running. Start it: cc-moss daemon start",
            "cc-moss 守护进程没在运行。启动它：cc-moss daemon start"
        )
        .to_string();
    }
    let up = uptime(r).unwrap_or_else(|| "?".into());
    let pid = r.pid.unwrap_or_default();
    let version = r.version.as_deref().unwrap_or("?");
    tr!(
        format!("The cc-moss daemon is running: up {up}, pid {pid}, version {version}."),
        format!("cc-moss 守护进程运行中：已运行 {up}，pid {pid}，版本 {version}。")
    )
}

/// `3 hours`, `5 minutes`: how long it has been up.
pub fn uptime(r: &status::Report) -> Option<String> {
    Some(span(now_ms() - r.started_ms?))
}

pub fn span(ms: i64) -> String {
    let s = ms.max(0) / 1000;
    let unit = |n: i64, en: &str, zh: &str| {
        tr!(
            format!("{n} {en}{}", if n == 1 { "" } else { "s" }),
            format!("{n} {zh}")
        )
    };
    match s {
        0..=59 => unit(s, "second", "秒"),
        60..=3599 => unit(s / 60, "minute", "分钟"),
        3600..=86_399 => unit(s / 3600, "hour", "小时"),
        _ => unit(s / 86_400, "day", "天"),
    }
}

// ---------------------------------------------------------------- launchd

/// What cc-moss asks launchd to do. The real one runs `launchctl`; tests
/// get one that writes each call down and runs nothing.
pub trait Launchctl {
    fn bootstrap(&self, plist: &Path) -> Result<()>;
    fn bootout(&self) -> Result<()>;
    /// `kill`: stop a running instance first (`-k`), to swap in a new binary.
    fn kickstart(&self, kill: bool) -> Result<()>;
    fn enable(&self) -> Result<()>;
    fn disable(&self) -> Result<()>;
    fn is_loaded(&self) -> bool;
    fn is_disabled(&self) -> bool;
    /// Whether launchd really acts on these calls (worth waiting for).
    fn is_real(&self) -> bool;
}

/// `launchctl` in the user's GUI domain.
struct RealLaunchctl {
    domain: String,
}

/// Tests set `CC_MOSS_FORBID_LAUNCHCTL` for every run of the binary: in a
/// debug build, reaching the real launchctl then panics, so a test that would
/// touch the developer's own launchd fails loudly instead.
fn forbid_in_tests() {
    if cfg!(debug_assertions) && std::env::var_os("CC_MOSS_FORBID_LAUNCHCTL").is_some() {
        panic!("a test reached the real /bin/launchctl (CC_MOSS_FORBID_LAUNCHCTL is set)");
    }
}

impl RealLaunchctl {
    fn new() -> Self {
        forbid_in_tests();
        // SAFETY: getuid has no preconditions and cannot fail.
        let uid = unsafe { libc::getuid() };
        RealLaunchctl {
            domain: format!("gui/{uid}"),
        }
    }

    fn service(&self) -> String {
        format!("{}/{LABEL}", self.domain)
    }

    fn call(&self, args: &[&str]) -> Result<()> {
        forbid_in_tests();
        let out = std::process::Command::new("/bin/launchctl")
            .args(args)
            .output()
            .context("cannot run launchctl")?;
        if out.status.success() {
            return Ok(());
        }
        let said = String::from_utf8_lossy(&out.stderr);
        bail!(
            "launchctl {} failed ({}): {}",
            args.join(" "),
            out.status,
            said.trim()
        )
    }
}

impl RealLaunchctl {
    fn presence(&self) -> Presence {
        forbid_in_tests();
        match std::process::Command::new("/bin/launchctl")
            .args(["print", &self.service()])
            .stderr(std::process::Stdio::null())
            .output()
        {
            Ok(o) if o.status.success() => presence_in(&String::from_utf8_lossy(&o.stdout)),
            _ => Presence::Gone,
        }
    }
}

/// Where the service is in launchd, from `launchctl print`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Presence {
    /// Not in the domain: a bootstrap can load it.
    Gone,
    /// Booted out, its process still finishing. `print` still shows it and
    /// a bootstrap fails with EIO; once it has exited it is gone, and so is
    /// any plist loaded meanwhile (seen as a daemon that install said was
    /// updated, and that never came back).
    Exiting,
    Loaded,
}

/// The service's own `state` (the first line indented once; nested
/// sections have their own, indented further).
fn presence_in(print: &str) -> Presence {
    let state = print
        .lines()
        .find_map(|l| l.strip_prefix('\t')?.strip_prefix("state = "))
        .unwrap_or_default()
        .trim();
    if state.starts_with("SIG") || state == "exiting" {
        Presence::Exiting
    } else {
        Presence::Loaded
    }
}

/// How long a bootstrap keeps trying while the old instance exits: past
/// launchd's own 20 s before it kills one that does not.
const BOOTSTRAP_ATTEMPTS: u32 = 80;
const BOOTSTRAP_PAUSE: Duration = Duration::from_millis(300);

/// Bootstrap, trying again while a booted-out instance is still exiting.
/// Done when a bootstrap succeeds, or fails because the service is loaded
/// and not on its way out.
fn bootstrap_retrying(
    mut bootstrap: impl FnMut() -> Result<()>,
    mut presence: impl FnMut() -> Presence,
    mut pause: impl FnMut(),
) -> Result<()> {
    let mut last = None;
    for _ in 0..BOOTSTRAP_ATTEMPTS {
        match bootstrap() {
            Ok(()) => return Ok(()),
            Err(e) => last = Some(e),
        }
        if presence() == Presence::Loaded {
            return Ok(());
        }
        pause();
    }
    Err(last.unwrap_or_else(|| anyhow::anyhow!("launchctl bootstrap failed")))
}

impl Launchctl for RealLaunchctl {
    fn bootstrap(&self, plist: &Path) -> Result<()> {
        let plist = plist.to_string_lossy();
        bootstrap_retrying(
            || self.call(&["bootstrap", &self.domain, &plist]),
            || self.presence(),
            || std::thread::sleep(BOOTSTRAP_PAUSE),
        )
    }
    fn bootout(&self) -> Result<()> {
        self.call(&["bootout", &self.service()])
    }
    fn kickstart(&self, kill: bool) -> Result<()> {
        let service = self.service();
        if kill {
            self.call(&["kickstart", "-k", &service])
        } else {
            self.call(&["kickstart", &service])
        }
    }
    fn enable(&self) -> Result<()> {
        self.call(&["enable", &self.service()])
    }
    fn disable(&self) -> Result<()> {
        self.call(&["disable", &self.service()])
    }
    fn is_loaded(&self) -> bool {
        self.presence() == Presence::Loaded
    }
    fn is_disabled(&self) -> bool {
        forbid_in_tests();
        std::process::Command::new("/bin/launchctl")
            .args(["print-disabled", &self.domain])
            .output()
            .is_ok_and(|o| disabled_in(&String::from_utf8_lossy(&o.stdout), LABEL))
    }
    fn is_real(&self) -> bool {
        true
    }
}

/// Whether `launchctl print-disabled` lists `label` as disabled. macOS 13
/// and later say `=> disabled`, earlier ones `=> true`.
fn disabled_in(listing: &str, label: &str) -> bool {
    let quoted = format!("\"{label}\"");
    listing.lines().any(|l| {
        let l = l.trim();
        l.starts_with(&quoted) && (l.ends_with("=> disabled") || l.ends_with("=> true"))
    })
}

/// Writes each call to a file and runs nothing. What is loaded or disabled
/// follows from the calls written so far. The calls named in
/// `CC_MOSS_LAUNCHCTL_FAIL` (comma separated) fail instead, unwritten.
struct RecordingLaunchctl {
    log: PathBuf,
    fail: Vec<String>,
}

impl RecordingLaunchctl {
    fn new(log: PathBuf) -> Self {
        let fail = app::test_override("CC_MOSS_LAUNCHCTL_FAIL")
            .map(|v| {
                v.to_string_lossy()
                    .split(',')
                    .map(|c| c.trim().to_string())
                    .filter(|c| !c.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        RecordingLaunchctl { log, fail }
    }

    fn record(&self, call: &str) -> Result<()> {
        use std::io::Write;
        let verb = call.split_whitespace().next().unwrap_or_default();
        if self.fail.iter().any(|f| f == verb) {
            bail!("launchctl {verb} failed (as the test asked)");
        }
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.log)?
            .write_all(format!("{call}\n").as_bytes())?;
        Ok(())
    }

    fn last_of(&self, a: &str, b: &str) -> Option<String> {
        let text = std::fs::read_to_string(&self.log).unwrap_or_default();
        text.lines()
            .rev()
            .map(|l| l.split_whitespace().next().unwrap_or_default().to_string())
            .find(|w| w == a || w == b)
    }
}

impl Launchctl for RecordingLaunchctl {
    fn bootstrap(&self, plist: &Path) -> Result<()> {
        self.record(&format!("bootstrap {}", plist.display()))
    }
    fn bootout(&self) -> Result<()> {
        self.record("bootout")
    }
    fn kickstart(&self, kill: bool) -> Result<()> {
        self.record(if kill { "kickstart -k" } else { "kickstart" })
    }
    fn enable(&self) -> Result<()> {
        self.record("enable")
    }
    fn disable(&self) -> Result<()> {
        self.record("disable")
    }
    fn is_loaded(&self) -> bool {
        self.last_of("bootstrap", "bootout").as_deref() == Some("bootstrap")
    }
    fn is_disabled(&self) -> bool {
        self.last_of("enable", "disable").as_deref() == Some("disable")
    }
    fn is_real(&self) -> bool {
        false
    }
}

/// Where the LaunchAgent goes and who to tell about it.
pub struct Launchd {
    pub plist: PathBuf,
    /// Nobody to tell for a home that is not this account's own (a test's):
    /// launchd never reads LaunchAgents from there.
    ctl: Option<Box<dyn Launchctl>>,
}

impl Launchd {
    /// `CC_MOSS_LAUNCHD_DIR` (debug builds only) puts the plist in that
    /// folder and records launchctl calls in `launchctl.log` there instead
    /// of making them. Otherwise `~/Library/LaunchAgents`, and the real
    /// launchctl only when `HOME` is this account's home.
    pub fn detect() -> Result<Launchd> {
        let plist = Self::plist_path()?;
        if let Some(dir) = launchd_dir() {
            return Ok(Launchd {
                plist,
                ctl: Some(Box::new(RecordingLaunchctl::new(dir.join("launchctl.log")))),
            });
        }
        let ctl: Option<Box<dyn Launchctl>> = if cfg!(target_os = "macos") && is_own_home(&home()?)
        {
            Some(Box::new(RealLaunchctl::new()))
        } else {
            None
        };
        Ok(Launchd { plist, ctl })
    }

    /// Where the LaunchAgent goes, without asking anything of launchd.
    fn plist_path() -> Result<PathBuf> {
        let file = format!("{LABEL}.plist");
        Ok(match launchd_dir() {
            Some(dir) => dir.join(file),
            None => home()?.join("Library/LaunchAgents").join(file),
        })
    }
}

fn launchd_dir() -> Option<PathBuf> {
    app::test_override("CC_MOSS_LAUNCHD_DIR").filter(|d| !d.as_os_str().is_empty())
}

fn home() -> Result<PathBuf> {
    std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
        .context("HOME is not set")
}

/// Whether `home` is this account's home directory. Unsure means no: then
/// cc-moss never registers anything.
fn is_own_home(home: &Path) -> bool {
    account_home().is_some_and(|real| same_dir(&real, home))
}

/// This account's home directory as the user database has it (network and
/// mobile accounts included), whatever `HOME` says.
fn account_home() -> Option<PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    // SAFETY: getpwuid_r writes into `pwd` and `buf`, both ours and alive
    // for the call; `pw_dir` points into `buf` and is read before it goes.
    unsafe {
        let uid = libc::getuid();
        let mut buf = vec![0 as libc::c_char; 4096];
        loop {
            let mut pwd: libc::passwd = std::mem::zeroed();
            let mut found: *mut libc::passwd = std::ptr::null_mut();
            let rc = libc::getpwuid_r(uid, &mut pwd, buf.as_mut_ptr(), buf.len(), &mut found);
            if rc == libc::ERANGE && buf.len() < 1 << 20 {
                buf.resize(buf.len() * 2, 0);
                continue;
            }
            if rc != 0 || found.is_null() || pwd.pw_dir.is_null() {
                return None;
            }
            let dir = std::ffi::CStr::from_ptr(pwd.pw_dir).to_bytes();
            return (!dir.is_empty()).then(|| PathBuf::from(std::ffi::OsStr::from_bytes(dir)));
        }
    }
}

/// Whether two paths name the same folder: through symlinks, and with or
/// without a trailing slash.
fn same_dir(a: &Path, b: &Path) -> bool {
    let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.components().collect());
    canon(a) == canon(b)
}

/// launchd manages the daemon on macOS only, and never for root.
pub fn applies() -> bool {
    install::platform() == Platform::MacOs
}

/// Executable path written into LaunchAgent `ProgramArguments`.
///
/// When the running binary resolves to a CLI bundled inside a macOS `.app`
/// (`.../*.app/Contents/MacOS/cc-moss-cli`), preserve that canonical
/// inside-bundle path so `launchd` attributes the daemon directly to the
/// app's bundle identifier (`io.github.larrykoo711.cc-moss`) rather than
/// launching through an external symlink. Standalone binaries (Homebrew
/// Cellar, cargo, test binaries) keep `stable_entry` unchanged.
fn daemon_exe_for(current: &Path, path_var: Option<&std::ffi::OsStr>) -> Result<String> {
    let real = std::fs::canonicalize(current).unwrap_or_else(|_| current.to_path_buf());
    let chosen = if app::app_for_cli(&real).is_some() {
        real
    } else {
        moss_core::aliases::stable_entry(current, path_var)
    };
    chosen
        .into_os_string()
        .into_string()
        .map_err(|_| anyhow::anyhow!("the cc-moss executable path is not valid UTF-8"))
}

fn daemon_exe() -> Result<String> {
    let current = std::env::current_exe().context("cannot locate the cc-moss executable")?;
    let chosen = daemon_exe_for(&current, std::env::var_os("PATH").as_deref())?;
    let chosen_path = Path::new(&chosen);
    if app::app_for_cli(chosen_path).is_some() && !chosen_path.exists() {
        if let Some(installed) = app::installed_cli() {
            return installed
                .into_os_string()
                .into_string()
                .map_err(|_| anyhow::anyhow!("the cc-moss executable path is not valid UTF-8"));
        }
    }
    Ok(chosen)
}

/// Directory added to the daemon's `PATH` alongside `exe`.
///
/// Never add `*.app/Contents/MacOS` to `PATH`: that directory contains the
/// GUI menubar binary named `cc-moss`, which would shadow the CLI symlink
/// (e.g. `~/.local/bin/cc-moss`) in child shells.
fn daemon_exe_dir_for(daemon_exe: &Path, hook_exe: Option<&Path>) -> Option<PathBuf> {
    if app::app_for_cli(daemon_exe).is_some() {
        hook_exe
            .filter(|p| app::app_for_cli(p).is_none())
            .and_then(|p| p.parent().map(Path::to_path_buf))
    } else {
        daemon_exe.parent().map(Path::to_path_buf)
    }
}

/// The LaunchAgent for this cc-moss and state directory.
pub fn agent_plist() -> Result<String> {
    let state = moss_core::store_dir::state_dir();
    if !state.is_absolute() {
        bail!(moss_core::store_dir::NOT_ABSOLUTE);
    }
    let exe = daemon_exe()?;
    let hook = setup::hook_exe().ok().map(PathBuf::from);
    let exe_dir = daemon_exe_dir_for(Path::new(&exe), hook.as_deref());
    let path = daemon_search_path(
        pinned_path().as_deref(),
        std::env::var("PATH").ok().as_deref(),
        std::env::var_os("HOME")
            .filter(|h| !h.is_empty())
            .map(PathBuf::from)
            .as_deref(),
        exe_dir.as_deref(),
    );
    let config = moss_core::config::config_path();
    let config = Some(config).filter(|c| c.is_absolute());
    Ok(plist::render(&agent(
        &exe,
        &state,
        &path,
        config.as_deref(),
    )))
}

fn agent(exe: &str, state: &Path, path: &str, config: Option<&Path>) -> plist::Agent {
    let paths = Paths::new(state);
    plist::Agent {
        label: LABEL.to_string(),
        program_arguments: vec![exe.to_string(), "daemon".into(), "run".into()],
        stdout: paths.stdout,
        stderr: paths.stderr,
        // launchd does not start the daemon from the user's shell: pin the
        // state directory so the daemon, the CLI and the app agree on it,
        // and a PATH where Moss finds `claude` and `tmux`.
        environment: vec![
            (
                "CC_MOSS_STATE_DIR".to_string(),
                state.to_string_lossy().into_owned(),
            ),
            ("PATH".to_string(), path.to_string()),
        ]
        .into_iter()
        // And the config file, so the switch `moss stop` writes is the one
        // the daemon reads, whatever XDG_CONFIG_HOME a shell has.
        .chain(config.map(|c| {
            (
                "CC_MOSS_CONFIG".to_string(),
                c.to_string_lossy().into_owned(),
            )
        }))
        .collect(),
    }
}

/// The daemon's PATH: this process's PATH, then cc-moss's own folder and
/// where Homebrew and Claude Code's installers put programs, each folder
/// once. Rebuilt on every install, so a folder that left the user's PATH
/// (an old nvm) leaves the daemon's too. When the result holds the same
/// folders as the installed LaunchAgent's, that one is kept as it is, so
/// installing from another shell or the app does not reshuffle it.
fn daemon_search_path(
    pinned: Option<&str>,
    current: Option<&str>,
    home: Option<&Path>,
    exe_dir: Option<&Path>,
) -> String {
    let mut dirs: Vec<String> = Vec::new();
    let mut add = |d: String| {
        let d = d.trim_end_matches('/').to_string();
        if !d.is_empty() && d.starts_with('/') && !per_shell(&d) && !dirs.contains(&d) {
            dirs.push(d);
        }
    };
    for d in current.unwrap_or_default().split(':') {
        add(d.to_string());
    }
    if let Some(dir) = exe_dir {
        add(dir.to_string_lossy().into_owned());
    }
    add("/opt/homebrew/bin".into());
    add("/usr/local/bin".into());
    if let Some(home) = home {
        add(home.join(".local/bin").to_string_lossy().into_owned());
        add(home.join(".claude/local").to_string_lossy().into_owned());
    }
    for d in ["/usr/bin", "/bin", "/usr/sbin", "/sbin"] {
        add(d.into());
    }
    if let Some(pinned) = pinned {
        let mut old: Vec<&str> = pinned.split(':').collect();
        let mut new: Vec<&str> = dirs.iter().map(String::as_str).collect();
        old.sort_unstable();
        new.sort_unstable();
        if old == new {
            return pinned.to_string();
        }
    }
    dirs.join(":")
}

/// A folder made for one shell and gone with it (fnm's `fnm_multishells/
/// <pid>_<time>/bin`): kept, it would change the plist on every install from
/// a new shell and leave dead folders on the daemon's PATH.
fn per_shell(dir: &str) -> bool {
    dir.contains("/fnm_multishells/")
}

/// Write the plist if it differs. True when it changed.
fn place_plist(launchd: &Launchd, text: &str) -> Result<bool> {
    if std::fs::read_to_string(&launchd.plist).ok().as_deref() == Some(text) {
        return Ok(false);
    }
    if let Some(dir) = launchd.plist.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("{}", dir.display()))?;
    }
    std::fs::write(&launchd.plist, text).with_context(|| format!("{}", launchd.plist.display()))?;
    Ok(true)
}

/// `cc-moss install`'s daemon step: place the LaunchAgent and have launchd
/// run it; after an upgrade, swap in the new binary. Problems are told and
/// never stop the rest of install.
pub fn install_step(dry_run: bool) -> Result<()> {
    if !applies() || app::as_root() {
        return Ok(());
    }
    let (launchd, text) = match Launchd::detect().and_then(|l| Ok((l, agent_plist()?))) {
        Ok(ready) => ready,
        Err(e) => {
            println!(
                "\n{}",
                tr!(
                    format!("Left the cc-moss daemon out: {e:#}."),
                    format!("没有设置 cc-moss 守护进程：{e:#}。")
                )
            );
            return Ok(());
        }
    };
    if dry_run {
        if std::fs::read_to_string(&launchd.plist).ok().as_deref() != Some(text.as_str()) {
            println!(
                "\n{}",
                tr!(
                    format!(
                        "Would set up the cc-moss daemon: {}",
                        launchd.plist.display()
                    ),
                    format!("会设置 cc-moss 守护进程：{}", launchd.plist.display())
                )
            );
        }
        return Ok(());
    }
    if let Err(e) = bring_up(&launchd, &text) {
        println!(
            "\n{}",
            tr!(
                format!("The cc-moss daemon did not start: {e:#}. Try `cc-moss daemon start`."),
                format!("cc-moss 守护进程没能启动：{e:#}。试试 `cc-moss daemon start`。")
            )
        );
    }
    Ok(())
}

fn bring_up(launchd: &Launchd, text: &str) -> Result<()> {
    let state = moss_core::store_dir::state_dir();
    let before = pinned_state();
    moss_core::store_dir::ensure_private_dir(&Paths::new(&state).dir)?;
    let changed = place_plist(launchd, text)?;
    if let Some(old) = before.filter(|old| changed && !same_dir(old, &state)) {
        println!(
            "\n{}",
            tr!(
                format!(
                    "The cc-moss daemon now keeps its files in {} (before: {}).",
                    state.display(),
                    old.display()
                ),
                format!(
                    "cc-moss 守护进程的文件现在放在 {}（之前在 {}）。",
                    state.display(),
                    old.display()
                )
            )
        );
    }
    let Some(ctl) = &launchd.ctl else {
        println!("\n{}", not_own_home_note(&launchd.plist));
        return Ok(());
    };
    if ctl.is_disabled() {
        println!(
            "\n{}",
            tr!(
                "The cc-moss daemon stays stopped, as you left it. To start it: cc-moss daemon start",
                "cc-moss 守护进程保持停止，跟你上次设的一样。要启动：cc-moss daemon start"
            )
        );
        return Ok(());
    }
    let said = if !ctl.is_loaded() {
        ctl.bootstrap(&launchd.plist)?;
        Some(tr!(
            "Started the cc-moss daemon; it starts again at login and if it stops.",
            "已启动 cc-moss 守护进程；登录时、意外退出后都会自己回来。"
        ))
    } else if changed {
        // launchd keeps the plist it loaded: load the new one.
        ctl.bootout()?;
        ctl.bootstrap(&launchd.plist)?;
        Some(tr!(
            "Updated the cc-moss daemon.",
            "已更新 cc-moss 守护进程。"
        ))
    } else {
        let r = report();
        if !r.running {
            ctl.kickstart(false)?;
            Some(tr!(
                "Started the cc-moss daemon.",
                "已启动 cc-moss 守护进程。"
            ))
        } else if r.version.as_deref() != Some(VERSION) {
            ctl.kickstart(true)?;
            Some(tr!(
                "Restarted the cc-moss daemon on the new version.",
                "已用新版本重启 cc-moss 守护进程。"
            ))
        } else {
            None
        }
    };
    // Say so only once it is up: launchd accepting the calls is not the
    // daemon running.
    if said.is_some() && ctl.is_real() && !wait_for(true).running {
        bail!(tr!(
            format!(
                "launchd did not bring it up; see {}",
                daemon_paths().log.display()
            ),
            format!(
                "launchd 没能把它拉起来；看看 {}",
                daemon_paths().log.display()
            )
        ));
    }
    if let Some(said) = said {
        println!("\n{said}");
    }
    Ok(())
}

/// Why launchd was left out: a plist under a home that is not this
/// account's is never read.
fn not_own_home_note(plist: &Path) -> String {
    tr!(
        format!(
            "Wrote {} but did not start the cc-moss daemon: HOME is not your account's home folder, so launchd never looks there.",
            plist.display()
        ),
        format!(
            "已写好 {}，但没有启动 cc-moss 守护进程：HOME 不是你这个账户的家目录，launchd 不会去那里找。",
            plist.display()
        )
    )
}

/// `cc-moss install --uninstall`'s daemon step: stop it, forget a `daemon
/// stop`, and remove the plist. A step that fails is told and the rest
/// still happens.
pub fn uninstall_step(dry_run: bool) -> Result<()> {
    if !applies() {
        return Ok(());
    }
    if app::as_root() {
        if Launchd::plist_path().is_ok_and(|p| p.exists()) {
            println!(
                "\n{}",
                tr!(
                    "Running as root, so the cc-moss daemon was left alone: run `cc-moss install --uninstall` without sudo to remove it.",
                    "正在以 root 身份运行，所以没有动 cc-moss 守护进程：不加 sudo 运行 `cc-moss install --uninstall` 就能移除它。"
                )
            );
        }
        return Ok(());
    }
    let launchd = Launchd::detect()?;
    let ctl = launchd.ctl.as_ref();
    let loaded = ctl.is_some_and(|c| c.is_loaded());
    let disabled = ctl.is_some_and(|c| c.is_disabled());
    let present = launchd.plist.exists();
    if !present && !loaded && !disabled {
        return Ok(());
    }
    if dry_run {
        println!(
            "\n{}",
            tr!(
                format!(
                    "Would stop the cc-moss daemon and delete {}.",
                    launchd.plist.display()
                ),
                format!(
                    "会停掉 cc-moss 守护进程，并删除 {}。",
                    launchd.plist.display()
                )
            )
        );
        return Ok(());
    }
    let warn = |e: anyhow::Error| {
        println!(
            "\n{}",
            tr!(
                format!("Could not stop the cc-moss daemon: {e:#}. It won't start again after you log out."),
                format!("没能停掉 cc-moss 守护进程：{e:#}。注销重新登录后它就不会再启动了。")
            )
        )
    };
    let mut stopped = false;
    if let Some(ctl) = ctl {
        if loaded {
            match ctl.bootout() {
                Ok(()) => stopped = true,
                Err(e) => warn(e),
            }
        }
        // A `daemon stop` is remembered by launchd past the plist: forget
        // it, so installing again starts the daemon again.
        if disabled {
            let _ = ctl.enable();
        }
    }
    let mut deleted = false;
    if present {
        match std::fs::remove_file(&launchd.plist) {
            Ok(()) => deleted = true,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => println!(
                "\n{}",
                tr!(
                    format!("Could not delete {}: {e}.", launchd.plist.display()),
                    format!("没能删除 {}：{e}。", launchd.plist.display())
                )
            ),
        }
    }
    let plist = launchd.plist.display();
    let said = match (stopped, deleted) {
        (true, true) => tr!(
            format!("Stopped the cc-moss daemon and deleted {plist}."),
            format!("已停掉 cc-moss 守护进程，并删除 {plist}。")
        ),
        (true, false) => tr!(
            "Stopped the cc-moss daemon.".to_string(),
            "已停掉 cc-moss 守护进程。".to_string()
        ),
        (false, true) if ctl.is_none() => tr!(
            format!("Deleted {plist}. launchd was not asked to stop the daemon: HOME is not your account's home folder."),
            format!("已删除 {plist}。没有让 launchd 停掉守护进程：HOME 不是你这个账户的家目录。")
        ),
        (false, true) => tr!(format!("Deleted {plist}."), format!("已删除 {plist}。")),
        (false, false) => return Ok(()),
    };
    println!("{said}");
    Ok(())
}

/// After `cc-moss update` put a new binary in place: have launchd restart
/// a running daemon on it. One you stopped stays stopped.
pub fn follow_update() {
    if !applies() || app::as_root() {
        return;
    }
    let Ok(launchd) = Launchd::detect() else {
        return;
    };
    let Some(ctl) = &launchd.ctl else {
        return;
    };
    if !launchd.plist.exists() || ctl.is_disabled() || !ctl.is_loaded() {
        return;
    }
    match ctl.kickstart(true) {
        Ok(()) => println!(
            "{}",
            tr!(
                "Restarted the cc-moss daemon on the new version.",
                "已用新版本重启 cc-moss 守护进程。"
            )
        ),
        Err(e) => println!(
            "{}",
            tr!(
                format!("Could not restart the cc-moss daemon: {e:#}. `cc-moss install` swaps in the new version."),
                format!("没能重启 cc-moss 守护进程：{e:#}。运行 `cc-moss install` 换上新版本。")
            )
        ),
    }
}

/// Whether the LaunchAgent is in place (for doctor).
pub fn plist_present() -> bool {
    Launchd::plist_path().is_ok_and(|p| p.exists())
}

// ---------------------------------------------------------------- start / stop

const NOT_OWN_HOME: &str =
    "HOME is not this account's home directory, so launchd would never see the daemon";

fn not_as_root() -> Result<()> {
    if app::as_root() {
        bail!(tr!(
            "the daemon runs as you, not as root: run this without sudo",
            "守护进程以你自己的身份运行，不用 root：去掉 sudo 再运行"
        ));
    }
    Ok(())
}

fn need_launchd() -> Result<()> {
    if !applies() {
        bail!(tr!(
            "launchd runs the daemon on macOS only; elsewhere run `cc-moss daemon run` yourself",
            "只有 macOS 上由 launchd 托管守护进程；其他系统请自己运行 `cc-moss daemon run`"
        ));
    }
    not_as_root()
}

/// `cc-moss daemon start`: set it up if needed and have launchd run it.
pub fn start() -> Result<()> {
    need_launchd()?;
    let launchd = Launchd::detect()?;
    let ctl = launchd.ctl.as_ref().context(NOT_OWN_HOME)?;
    let state = moss_core::store_dir::state_dir();
    // A LaunchAgent pinning another state directory was set up from a shell
    // that had its own: keep it rather than move the daemon behind its back
    // (the app, started from the Dock, has neither variable).
    let changed = match pinned_state().filter(|p| !same_dir(p, &state)) {
        Some(pinned) => {
            println!(
                "{}",
                tr!(
                    format!(
                        "The daemon uses {}, not {} as this terminal would. Kept it that way; to switch, run `cc-moss install` here.",
                        pinned.display(),
                        state.display()
                    ),
                    format!(
                        "守护进程用的是 {}，不是这个终端会用的 {}。先保持不变；要换过来，在这里运行 `cc-moss install`。",
                        pinned.display(),
                        state.display()
                    )
                )
            );
            false
        }
        None => place_plist(&launchd, &agent_plist()?)?,
    };
    moss_core::store_dir::ensure_private_dir(&daemon_paths().dir)?;
    if ctl.is_disabled() {
        ctl.enable()?;
    }
    // launchd may be starting it right now and refuse a kickstart: then
    // what the daemon does next decides.
    let mut refused = None;
    if !ctl.is_loaded() {
        ctl.bootstrap(&launchd.plist)?;
    } else if changed {
        ctl.bootout()?;
        ctl.bootstrap(&launchd.plist)?;
    } else if !report().running {
        refused = ctl.kickstart(false).err();
    }
    if !ctl.is_real() {
        if let Some(e) = refused {
            return Err(e);
        }
        println!(
            "{}",
            tr!(
                "Asked launchd to start the daemon.",
                "已请 launchd 启动守护进程。"
            )
        );
        return Ok(());
    }
    let r = wait_for(true);
    if r.running {
        println!("{}", describe(&r));
        return Ok(());
    }
    if let Some(e) = refused {
        return Err(e);
    }
    let log = daemon_paths().log;
    bail!(tr!(
        format!("launchd did not bring the daemon up; see {}", log.display()),
        format!("launchd 没能把守护进程拉起来；看看 {}", log.display())
    ))
}

/// `cc-moss daemon stop`: stop it until `daemon start`, across logins too.
pub fn stop() -> Result<()> {
    need_launchd()?;
    let launchd = Launchd::detect()?;
    let ctl = launchd.ctl.as_ref().context(NOT_OWN_HOME)?;
    ctl.disable()?;
    if ctl.is_loaded() {
        ctl.bootout()?;
    }
    if ctl.is_real() && wait_for(false).running {
        bail!(tr!(
            "the daemon is still running; try again in a moment",
            "守护进程还在运行；稍等一下再试一次"
        ));
    }
    println!(
        "{}",
        tr!(
            "Stopped the cc-moss daemon. It stays off until `cc-moss daemon start`.",
            "cc-moss 守护进程已停止；在你运行 `cc-moss daemon start` 之前不会再启动。"
        )
    );
    // Moss runs on its own tmux server: without the daemon nobody looks
    // after it, so it stops too (its switch stays as it is, and `daemon
    // start` brings it back). An upgrade restarts the daemon with
    // `kickstart -k` instead, which leaves Moss running.
    match super::moss::end_with_daemon() {
        Ok(true) => println!("{}", tr!("Moss stopped with it.", "Moss 也跟着停下了。")),
        Ok(false) => {}
        Err(e) => eprintln!(
            "{}",
            tr!(
                format!("Could not stop Moss: {e:#}"),
                format!("没能停掉 Moss：{e:#}")
            )
        ),
    }
    Ok(())
}

/// `cc-moss daemon restart`: cleanly restart the daemon under launchd
/// without stopping Moss or companion tmux sessions.
pub fn restart() -> Result<()> {
    need_launchd()?;
    let launchd = Launchd::detect()?;
    let ctl = launchd.ctl.as_ref().context(NOT_OWN_HOME)?;
    let state = moss_core::store_dir::state_dir();
    let changed = match pinned_state().filter(|p| !same_dir(p, &state)) {
        Some(pinned) => {
            println!(
                "{}",
                tr!(
                    format!(
                        "The daemon uses {}, not {} as this terminal would. Kept it that way; to switch, run `cc-moss install` here.",
                        pinned.display(),
                        state.display()
                    ),
                    format!(
                        "守护进程用的是 {}，不是这个终端会用的 {}。先保持不变；要换过来，在这里运行 `cc-moss install`。",
                        pinned.display(),
                        state.display()
                    )
                )
            );
            false
        }
        None => place_plist(&launchd, &agent_plist()?)?,
    };
    moss_core::store_dir::ensure_private_dir(&daemon_paths().dir)?;
    if ctl.is_disabled() {
        ctl.enable()?;
    }
    let prev_pid = if ctl.is_real() {
        let r = report();
        if r.running {
            r.pid
        } else {
            None
        }
    } else {
        None
    };

    if !ctl.is_loaded() {
        ctl.bootstrap(&launchd.plist)?;
    } else if changed {
        ctl.bootout()?;
        if ctl.is_real() {
            let _ = wait_for(false);
        }
        ctl.bootstrap(&launchd.plist)?;
    } else if let Err(err) = ctl.kickstart(true) {
        if !ctl.is_real() {
            return Err(err);
        }
        ctl.bootout()?;
        let _ = wait_for(false);
        ctl.bootstrap(&launchd.plist)?;
    }

    if !ctl.is_real() {
        println!(
            "{}",
            tr!(
                "Asked launchd to restart the daemon.",
                "已请 launchd 重启守护进程。"
            )
        );
        return Ok(());
    }

    let r = wait_for_restarted(prev_pid);
    if r.running {
        println!("{}", describe(&r));
        return Ok(());
    }
    let log = daemon_paths().log;
    bail!(tr!(
        format!(
            "launchd did not bring the daemon back up; see {}",
            log.display()
        ),
        format!("launchd 没能把守护进程重新拉起来；看看 {}", log.display())
    ))
}

/// Wait until the daemon is running with a new PID (if one was running before)
/// or until the timeout elapses.
fn wait_for_restarted(prev_pid: Option<u32>) -> status::Report {
    let until = Instant::now() + Duration::from_secs(8);
    loop {
        let r = report();
        if r.running && (prev_pid.is_none() || r.pid != prev_pid) {
            return r;
        }
        if Instant::now() >= until {
            return r;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// The report once it says `running`, or after five seconds.
fn wait_for(running: bool) -> status::Report {
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        let r = report();
        if r.running == running || Instant::now() >= until {
            return r;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn daemon_plist_contents() {
        let text = plist::render(&agent(
            "/Users/someone/My Tools/cc-moss",
            Path::new("/Users/someone/.local/state/cc-moss"),
            "/opt/homebrew/bin:/usr/bin:/bin",
            Some(Path::new("/Users/someone/.config/cc-moss/config.toml")),
        ));
        for want in [
            "<key>Label</key>\n    <string>io.github.larrykoo711.cc-moss.daemon</string>",
            "<array>\n        <string>/Users/someone/My Tools/cc-moss</string>\n        <string>daemon</string>\n        <string>run</string>\n    </array>",
            "<key>KeepAlive</key>\n    <true/>",
            "<key>RunAtLoad</key>\n    <true/>",
            "<key>ThrottleInterval</key>\n    <integer>5</integer>",
            "<key>ProcessType</key>\n    <string>Standard</string>",
            "<key>PATH</key>\n        <string>/opt/homebrew/bin:/usr/bin:/bin</string>",
            "<string>/Users/someone/.local/state/cc-moss/daemon/stdout.log</string>",
            "<string>/Users/someone/.local/state/cc-moss/daemon/stderr.log</string>",
            "<key>CC_MOSS_STATE_DIR</key>\n        <string>/Users/someone/.local/state/cc-moss</string>",
            "<key>CC_MOSS_CONFIG</key>\n        <string>/Users/someone/.config/cc-moss/config.toml</string>",
        ] {
            assert!(text.contains(want), "missing {want:?} in\n{text}");
        }
    }

    #[test]
    fn daemon_path_follows_the_current_path_and_stays_put_when_unchanged() {
        let path = daemon_search_path(
            Some("/custom/bin:/usr/bin"),
            Some("/usr/bin:/Users/a/.npm/bin::relative:/opt/homebrew/bin/"),
            Some(Path::new("/Users/a")),
            Some(Path::new("/opt/homebrew/Cellar/cc-moss/1/bin")),
        );
        assert_eq!(
            path,
            "/usr/bin:/Users/a/.npm/bin:/opt/homebrew/bin:\
             /opt/homebrew/Cellar/cc-moss/1/bin:/usr/local/bin:/Users/a/.local/bin:\
             /Users/a/.claude/local:/bin:/usr/sbin:/sbin",
            "a folder that left the PATH (/custom/bin) leaves the daemon's too"
        );
        // The same folders in another order: the installed one is kept.
        let reordered = "/sbin:/usr/sbin:/bin:/Users/a/.claude/local:/Users/a/.local/bin:\
                         /usr/local/bin:/opt/homebrew/Cellar/cc-moss/1/bin:/opt/homebrew/bin:\
                         /Users/a/.npm/bin:/usr/bin";
        assert_eq!(
            daemon_search_path(
                Some(reordered),
                Some("/usr/bin:/Users/a/.npm/bin:/opt/homebrew/bin"),
                Some(Path::new("/Users/a")),
                Some(Path::new("/opt/homebrew/Cellar/cc-moss/1/bin")),
            ),
            reordered
        );
        let bare = daemon_search_path(None, None, None, None);
        assert_eq!(
            bare,
            "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin"
        );
    }

    #[test]
    fn a_booted_out_service_still_exiting_is_not_loaded() {
        let print = |state: &str| {
            format!("gui/501/{LABEL} = {{\n\tactive count = 1\n\tstate = {state}\n\n\tendpoints = {{\n\t\tstate = active\n\t}}\n}}\n")
        };
        assert_eq!(presence_in(&print("running")), Presence::Loaded);
        assert_eq!(presence_in(&print("not running")), Presence::Loaded);
        assert_eq!(presence_in(&print("SIGTERMed")), Presence::Exiting);
        assert_eq!(presence_in(&print("SIGKILLed")), Presence::Exiting);
        assert_eq!(presence_in(&print("exiting")), Presence::Exiting);
    }

    /// What launchd did on a Mac after install's bootout: the old instance
    /// lingers as SIGTERMed, each bootstrap answers EIO, then it is gone.
    #[test]
    fn bootstrap_waits_out_an_exiting_instance_and_then_loads() {
        use std::cell::{Cell, RefCell};
        let exiting_for = 3;
        let tries = Cell::new(0);
        let loaded = Cell::new(false);
        let seen = RefCell::new(Vec::new());
        let out = bootstrap_retrying(
            || {
                tries.set(tries.get() + 1);
                if tries.get() <= exiting_for {
                    bail!("launchctl bootstrap failed: 5: Input/output error")
                }
                loaded.set(true);
                Ok(())
            },
            || {
                let p = if loaded.get() {
                    Presence::Loaded
                } else if tries.get() <= exiting_for {
                    Presence::Exiting
                } else {
                    Presence::Gone
                };
                seen.borrow_mut().push(p);
                p
            },
            || {},
        );
        assert!(out.is_ok(), "{out:?}");
        assert!(loaded.get(), "the new plist was never loaded");
        assert_eq!(tries.get(), exiting_for + 1);
    }

    #[test]
    fn bootstrap_that_never_gets_through_fails() {
        let out = bootstrap_retrying(
            || bail!("launchctl bootstrap failed: 5: Input/output error"),
            || Presence::Exiting,
            || {},
        );
        assert!(out.is_err());
    }

    #[test]
    fn bootstrap_refused_because_it_is_already_loaded_is_fine() {
        let out = bootstrap_retrying(
            || bail!("launchctl bootstrap failed: 37: Operation already in progress"),
            || Presence::Loaded,
            || {},
        );
        assert!(out.is_ok());
    }

    #[test]
    fn per_shell_folders_stay_off_the_daemon_path() {
        let path = daemon_search_path(
            None,
            Some(
                "/opt/homebrew/bin:/Users/a/.local/state/fnm_multishells/23609_1794392086726/bin:\
                 /Users/a/.orbstack/bin",
            ),
            None,
            None,
        );
        assert!(!path.contains("fnm_multishells"), "{path}");
        assert!(path.contains("/Users/a/.orbstack/bin"), "{path}");
        // A new shell's fnm folder does not change what was installed.
        let installed = path.clone();
        let again = daemon_search_path(
            Some(&installed),
            Some(
                "/opt/homebrew/bin:/Users/a/.local/state/fnm_multishells/40000_1794400000000/bin:\
                 /Users/a/.orbstack/bin",
            ),
            None,
            None,
        );
        assert_eq!(again, installed);
    }

    #[test]
    fn disabled_listing_is_read_in_both_formats() {
        let new = "disabled services = {\n\t\"com.other\" => enabled\n\t\"io.github.larrykoo711.cc-moss.daemon\" => disabled\n}\n";
        let old = "disabled services = {\n\t\"io.github.larrykoo711.cc-moss.daemon\" => true\n}\n";
        let on =
            "disabled services = {\n\t\"io.github.larrykoo711.cc-moss.daemon\" => enabled\n}\n";
        assert!(disabled_in(new, LABEL));
        assert!(disabled_in(old, LABEL));
        assert!(!disabled_in(on, LABEL));
        assert!(!disabled_in(new, "com.other"));
    }

    #[test]
    fn recorded_calls_track_loaded_and_disabled() {
        let dir = tempfile::tempdir().unwrap();
        let ctl = RecordingLaunchctl {
            log: dir.path().join("launchctl.log"),
            fail: vec![],
        };
        assert!(!ctl.is_loaded() && !ctl.is_disabled());
        ctl.bootstrap(Path::new("/x.plist")).unwrap();
        assert!(ctl.is_loaded());
        ctl.kickstart(true).unwrap();
        assert!(ctl.is_loaded());
        ctl.disable().unwrap();
        ctl.bootout().unwrap();
        assert!(!ctl.is_loaded() && ctl.is_disabled());
        ctl.enable().unwrap();
        assert!(!ctl.is_disabled());
    }

    #[test]
    fn spans_read_naturally() {
        crate::i18n::set_for_test(crate::i18n::Lang::En);
        assert_eq!(span(5_000), "5 seconds");
        assert_eq!(span(60_000), "1 minute");
        assert_eq!(span(3 * 3_600_000 + 10), "3 hours");
        assert_eq!(span(2 * 86_400_000), "2 days");
    }

    #[test]
    fn same_dir_sees_through_symlinks_and_slashes() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        std::fs::create_dir(&home).unwrap();
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&home, &link).unwrap();
        let slash = PathBuf::from(format!("{}/", home.display()));
        assert!(same_dir(&home, &home));
        assert!(same_dir(&home, &link), "a symlink to it");
        assert!(same_dir(&home, &slash), "a trailing slash");
        assert!(!same_dir(&home, dir.path()), "its parent");
        assert!(
            !same_dir(&home, &dir.path().join("other")),
            "a missing folder"
        );
        let gone = Path::new("/nonexistent/cc-moss-home");
        assert!(same_dir(gone, Path::new("/nonexistent/cc-moss-home/")));
    }

    #[test]
    fn a_temporary_home_is_not_this_accounts() {
        // A container may run as a uid with no entry in the user database.
        let Some(real) = account_home() else { return };
        assert!(real.is_absolute(), "{}", real.display());
        let dir = tempfile::tempdir().unwrap();
        assert!(!is_own_home(dir.path()));
        assert!(is_own_home(&real));
    }

    #[test]
    fn daemon_exe_keeps_canonical_bundled_cli_path_and_excludes_macos_dir_from_path() {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let app_dir = root.join("Applications/cc-moss.app");
        let bundled = app::bundled_cli(&app_dir);
        std::fs::create_dir_all(bundled.parent().unwrap()).unwrap();
        std::fs::write(&bundled, "#!/bin/sh\n").unwrap();

        let local_bin = root.join(".local/bin");
        std::fs::create_dir_all(&local_bin).unwrap();
        let symlink_entry = local_bin.join("cc-moss");
        std::os::unix::fs::symlink(&bundled, &symlink_entry).unwrap();

        let path_env = std::ffi::OsString::from(format!("{}:/usr/bin", local_bin.display()));

        // Hooks keep the short stable symlink, while launchd gets the canonical inside-bundle CLI.
        let hook = moss_core::aliases::stable_entry(&symlink_entry, Some(&path_env));
        assert_eq!(hook, symlink_entry);

        let daemon_from_link = daemon_exe_for(&symlink_entry, Some(&path_env)).unwrap();
        assert_eq!(PathBuf::from(&daemon_from_link), bundled);

        let daemon_direct = daemon_exe_for(&bundled, Some(&path_env)).unwrap();
        assert_eq!(PathBuf::from(&daemon_direct), bundled);

        // Daemon PATH must never include Contents/MacOS (where GUI `cc-moss` lives).
        let dir_with_link = daemon_exe_dir_for(&bundled, Some(&hook));
        assert_eq!(dir_with_link.as_deref(), Some(local_bin.as_path()));
        let dir_without_link = daemon_exe_dir_for(&bundled, Some(&bundled));
        assert_eq!(dir_without_link, None);

        let search = daemon_search_path(
            None,
            Some("/usr/bin"),
            Some(&root),
            dir_without_link.as_deref(),
        );
        assert!(!search.contains("Contents/MacOS"), "{search}");

        // Rendered LaunchAgent plist carries the inside-bundle CLI path.
        let rendered = plist::render(&agent(
            &daemon_from_link,
            &root.join("state"),
            &search,
            None,
        ));
        assert!(
            rendered.contains(&format!(
                "<string>{}</string>\n        <string>daemon</string>",
                bundled.display()
            )),
            "{rendered}"
        );
    }

    #[test]
    fn daemon_exe_preserves_stable_entry_for_standalone_and_homebrew_binaries() {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let cellar_bin = root.join("homebrew/Cellar/cc-moss/0.4.0/bin/cc-moss");
        std::fs::create_dir_all(cellar_bin.parent().unwrap()).unwrap();
        std::fs::write(&cellar_bin, "#!/bin/sh\n").unwrap();

        let brew_bin = root.join("homebrew/bin");
        std::fs::create_dir_all(&brew_bin).unwrap();
        let brew_link = brew_bin.join("cc-moss");
        std::os::unix::fs::symlink(&cellar_bin, &brew_link).unwrap();

        let path_env = std::ffi::OsString::from(format!("{}:/usr/bin", brew_bin.display()));
        let chosen = daemon_exe_for(&cellar_bin, Some(&path_env)).unwrap();
        assert_eq!(PathBuf::from(&chosen), brew_link);
        assert_eq!(
            daemon_exe_dir_for(Path::new(&chosen), Some(&brew_link)).as_deref(),
            Some(brew_bin.as_path())
        );
    }

    #[test]
    fn sync_existing_moss_home_materializes_builtin_skills_without_touching_user_files() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        let cfg = dir.path().join("config.toml");
        std::fs::create_dir_all(&state).unwrap();
        std::fs::write(
            &cfg,
            "[moss]\nenabled = true\nbackend = \"claude\"\nmode = \"host\"\n",
        )
        .unwrap();

        // When moss_home does NOT exist yet, startup sync is a clean no-op.
        let skipped = sync_existing_moss_home_managed_files(&state, &cfg, "cc-moss").unwrap();
        assert!(skipped.is_empty());
        assert!(!moss_core::moss::home_dir(&state).exists());

        // When moss_home already exists with custom USER.md/SOUL.md/MEMORY.md/skills-user/
        // plus stale PERSONA_DIALS.md (`≤650 chars`) and stale built-in moss-voice/SKILL.md,
        // startup sync refreshes PERSONA_DIALS.md (Owner + workers) and built-in skills while
        // preserving all user files untouched.
        let home = moss_core::moss::home_dir(&state);
        let worker = moss_core::moss::home::workers_root_dir(&state).join("C0123456789");
        std::fs::create_dir_all(home.join(".claude/skills/moss-voice")).unwrap();
        std::fs::create_dir_all(home.join("skills-user/my-custom")).unwrap();
        std::fs::create_dir_all(&worker).unwrap();
        std::fs::write(home.join("SOUL.md"), "# Owner custom soul\n").unwrap();
        std::fs::write(home.join("USER.md"), "# Owner custom preference\n").unwrap();
        std::fs::write(home.join("MEMORY.md"), "# Owner durable memory\n").unwrap();
        std::fs::write(
            home.join("skills-user/my-custom/SKILL.md"),
            "---\nname: my-custom\n---\ncustom rule\n",
        )
        .unwrap();
        let stale_dials = "# Active Voice & Emotion Dials\n- Keep chat ≤650 chars.\n";
        std::fs::write(
            home.join(moss_core::moss::home::PERSONA_DIALS_FILE),
            stale_dials,
        )
        .unwrap();
        std::fs::write(
            worker.join(moss_core::moss::home::PERSONA_DIALS_FILE),
            stale_dials,
        )
        .unwrap();
        std::fs::write(
            home.join(".claude/skills/moss-voice/SKILL.md"),
            "stale voice skill\n",
        )
        .unwrap();

        let updated = sync_existing_moss_home_managed_files(&state, &cfg, "cc-moss").unwrap();
        assert!(!updated.is_empty());
        let owner_dials =
            std::fs::read_to_string(home.join(moss_core::moss::home::PERSONA_DIALS_FILE)).unwrap();
        let worker_dials =
            std::fs::read_to_string(worker.join(moss_core::moss::home::PERSONA_DIALS_FILE))
                .unwrap();
        assert!(owner_dials.contains("≤350 chars"), "{owner_dials}");
        assert!(!owner_dials.contains("≤650 chars"), "{owner_dials}");
        assert!(owner_dials.contains("Dream Privacy"), "{owner_dials}");
        assert_eq!(worker_dials, owner_dials);

        // CLAUDE.md embeds the freshly synced PERSONA_DIALS.md, and built-in skills refreshed.
        let claude_md = std::fs::read_to_string(home.join("CLAUDE.md")).unwrap();
        assert!(claude_md.contains("≤350 chars"));
        assert!(!claude_md.contains("≤650 chars"));
        assert!(home
            .join(".claude/skills/moss-slack-chat/SKILL.md")
            .is_file());
        let voice_skill =
            std::fs::read_to_string(home.join(".claude/skills/moss-voice/SKILL.md")).unwrap();
        assert!(
            voice_skill.contains("emoji-only silent ack"),
            "{voice_skill}"
        );

        // User-owned files and skills-user/ remain strictly untouched.
        assert_eq!(
            std::fs::read_to_string(home.join("SOUL.md")).unwrap(),
            "# Owner custom soul\n"
        );
        assert_eq!(
            std::fs::read_to_string(home.join("USER.md")).unwrap(),
            "# Owner custom preference\n"
        );
        assert_eq!(
            std::fs::read_to_string(home.join("MEMORY.md")).unwrap(),
            "# Owner durable memory\n"
        );
        assert_eq!(
            std::fs::read_to_string(home.join("skills-user/my-custom/SKILL.md")).unwrap(),
            "---\nname: my-custom\n---\ncustom rule\n"
        );

        // Second sync with unchanged config is a clean idempotent no-op.
        let second = sync_existing_moss_home_managed_files(&state, &cfg, "cc-moss").unwrap();
        assert!(
            second.is_empty(),
            "expected idempotent second sync, got {second:?}"
        );
    }

    #[test]
    fn self_binary_watcher_requires_two_settled_ticks_and_never_loops_on_missing_file() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("cc-moss-cli");
        std::fs::write(&bin, b"#!/bin/sh\necho v1\n").unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();

        let mut watcher = SelfBinaryWatcher::new(bin.clone()).expect("watcher init");

        // 1. Unchanged executable -> Continue.
        assert_eq!(
            watcher.poll(&PidPath::Found(bin.clone())),
            SelfBinaryAction::Continue
        );

        // 2. Deleted executable (e.g. app trashed or mid-move) -> Missing once, never HandOff.
        std::fs::remove_file(&bin).unwrap();
        assert!(matches!(
            watcher.poll(&PidPath::Unlinked),
            SelfBinaryAction::Missing(_)
        ));
        assert_eq!(watcher.poll(&PidPath::Unlinked), SelfBinaryAction::Continue);

        // 3. Non-executable file on disk -> still not safe to hand off.
        std::fs::write(&bin, b"partial-write").unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(watcher.poll(&PidPath::Unlinked), SelfBinaryAction::Continue);

        // 4. Executable appears (new inode) -> tick 1 Pending; growing file stays Pending;
        //    once settled on tick N+1 -> HandOffToLaunchd.
        let staging = dir.path().join("cc-moss-cli.new");
        std::fs::write(&staging, b"#!/bin/sh\necho v2\n").unwrap();
        std::fs::set_permissions(&staging, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::rename(&staging, &bin).unwrap();

        assert_eq!(watcher.poll(&PidPath::Unlinked), SelfBinaryAction::Pending);
        // Simulate mid-copy growth (size changes -> must stay Pending).
        std::fs::write(&bin, b"#!/bin/sh\necho v2-longer-binary\n").unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(watcher.poll(&PidPath::Unlinked), SelfBinaryAction::Pending);
        // Next poll with identical settled fingerprint -> HandOffToLaunchd.
        match watcher.poll(&PidPath::Unlinked) {
            SelfBinaryAction::HandOffToLaunchd(reason) => {
                assert!(reason.contains("inode_replaced"), "{reason}");
                assert!(reason.contains("running_inode_unlinked"), "{reason}");
            }
            other => panic!("expected HandOffToLaunchd, got {other:?}"),
        }
        // Subsequent poll does not spam duplicate notifications in unsupervised mode.
        assert_eq!(watcher.poll(&PidPath::Unlinked), SelfBinaryAction::Continue);
    }
}
