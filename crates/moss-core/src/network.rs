//! Network reachability & offline-hibernation state machine for `cc-moss daemon`.
//!
//! Tracks whether the host currently has upstream connectivity, persists
//! `<state>/daemon/network-status.json` (schema 1), optionally consumes
//! `<state>/daemon/network-hint.json` written by the macOS app's `NWPathMonitor`,
//! and emits debounced transitions (`WentOffline`, `Recovering`, `Recovered`)
//! so daemon subsystems can hibernate cleanly during outages and self-heal once
//! connectivity stabilizes.

use std::io;
use std::net::{TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::daemon::Paths as DaemonPaths;
use crate::fs_atomic::{read_no_follow, write_atomic_private};
use crate::slot::now_ms;

/// Schema version for `<state>/daemon/network-status.json`.
pub const NETWORK_STATUS_SCHEMA: u32 = 1;
/// Schema version for `<state>/daemon/network-hint.json`.
pub const NETWORK_HINT_SCHEMA: u32 = 1;
/// File name inside `<state>/daemon/` for daemon-owned network state.
pub const NETWORK_STATUS_FILE: &str = "network-status.json";
/// File name inside `<state>/daemon/` for app-written `NWPathMonitor` hints.
pub const NETWORK_HINT_FILE: &str = "network-hint.json";

/// Maximum age of `network-hint.json` before falling back to Rust probes.
pub const HINT_FRESH_WINDOW_MS: i64 = 90_000;
/// Maximum forward clock skew tolerated on `network-hint.json`.
const HINT_MAX_FUTURE_SKEW_MS: i64 = 60_000;
/// Maximum size accepted when reading status or hint JSON files.
const MAX_NETWORK_FILE_BYTES: usize = 16 * 1024;

/// Probe cadence while `Online`.
pub const ONLINE_PROBE_INTERVAL: Duration = Duration::from_secs(20);
/// Probe cadence while `OfflineHibernating` or `Recovering`.
pub const OFFLINE_PROBE_INTERVAL: Duration = Duration::from_secs(5);
/// Quick re-probe interval after the first failure while `Online`.
pub const VERIFY_OFFLINE_INTERVAL: Duration = Duration::from_secs(1);
/// Continuous online confirmation window before `Recovering -> Online`.
pub const RECOVER_CONFIRM_DURATION: Duration = Duration::from_secs(3);
/// Per-probe DNS + TCP connect timeout.
pub const PROBE_CONNECT_TIMEOUT: Duration = Duration::from_secs(2);
/// Consecutive probe failures required to transition `Online -> OfflineHibernating`.
pub const OFFLINE_FAILURE_THRESHOLD: u32 = 2;
/// Heartbeat refresh interval for `network-status.json` when steady.
const STATUS_HEARTBEAT_INTERVAL: Duration = Duration::from_secs(30);

/// Endpoints probed for upstream connectivity (any 1 succeeding = online).
const PROBE_ENDPOINTS: &[&str] = &["slack.com:443", "oauth2.googleapis.com:443"];

/// Reachability phase of the daemon's network state machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NetworkPhase {
    Online,
    OfflineHibernating,
    Recovering,
}

impl NetworkPhase {
    pub fn as_str(self) -> &'static str {
        match self {
            NetworkPhase::Online => "online",
            NetworkPhase::OfflineHibernating => "offline_hibernating",
            NetworkPhase::Recovering => "recovering",
        }
    }
}

/// Persisted daemon network status (`<state>/daemon/network-status.json`, schema 1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkStatus {
    pub schema: u32,
    pub phase: NetworkPhase,
    pub since_ms: i64,
    pub updated_at_ms: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default)]
    pub offline_count: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_recovery_at_ms: Option<i64>,
}

fn default_hint_schema() -> u32 {
    NETWORK_HINT_SCHEMA
}

/// Hint written by the macOS app's `NWPathMonitor` (`<state>/daemon/network-hint.json`, schema 1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkHint {
    #[serde(default = "default_hint_schema")]
    pub schema: u32,
    pub online: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interface: Option<String>,
    /// Optional host power state reported by macOS (`"awake"` or `"sleeping"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub power_state: Option<String>,
    pub updated_at_ms: i64,
}

impl NetworkHint {
    /// True when this hint is schema-compatible and within [`HINT_FRESH_WINDOW_MS`] of `now_epoch_ms`.
    pub fn is_fresh(&self, now_epoch_ms: i64) -> bool {
        if self.schema != NETWORK_HINT_SCHEMA {
            return false;
        }
        let age = now_epoch_ms.saturating_sub(self.updated_at_ms);
        age <= HINT_FRESH_WINDOW_MS
            && self.updated_at_ms <= now_epoch_ms.saturating_add(HINT_MAX_FUTURE_SKEW_MS)
    }

    /// True when macOS explicitly reported impending lid-close / system sleep.
    pub fn is_sleeping(&self) -> bool {
        self.power_state.as_deref() == Some("sleeping")
    }
}

/// Outcome of a single reachability probe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProbeOutcome {
    Online,
    Offline(String),
}

/// State transition emitted by [`NetworkMonitor::tick`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NetworkTransition {
    None,
    WentOffline { reason: String },
    Recovering,
    Recovered { offline_duration_ms: i64 },
}

/// Timing configuration for [`NetworkMonitor`] (customizable in tests).
#[derive(Debug, Clone, Copy)]
pub struct NetworkTiming {
    pub online_interval: Duration,
    pub offline_interval: Duration,
    pub verify_offline_interval: Duration,
    pub recover_confirm: Duration,
    pub failure_threshold: u32,
}

impl Default for NetworkTiming {
    fn default() -> Self {
        Self {
            online_interval: ONLINE_PROBE_INTERVAL,
            offline_interval: OFFLINE_PROBE_INTERVAL,
            verify_offline_interval: VERIFY_OFFLINE_INTERVAL,
            recover_confirm: RECOVER_CONFIRM_DURATION,
            failure_threshold: OFFLINE_FAILURE_THRESHOLD,
        }
    }
}

/// Path to `<state>/daemon/network-status.json`.
pub fn status_path(state_dir: &Path) -> PathBuf {
    DaemonPaths::new(state_dir).dir.join(NETWORK_STATUS_FILE)
}

/// Path to `<state>/daemon/network-hint.json`.
pub fn hint_path(state_dir: &Path) -> PathBuf {
    DaemonPaths::new(state_dir).dir.join(NETWORK_HINT_FILE)
}

/// Read `<state>/daemon/network-status.json` if present and valid.
pub fn read_status(state_dir: &Path) -> Option<NetworkStatus> {
    let raw = read_no_follow(&status_path(state_dir), MAX_NETWORK_FILE_BYTES).ok()?;
    serde_json::from_slice(&raw).ok()
}

/// Atomically persist `<state>/daemon/network-status.json` with private `0o600` permissions.
pub fn write_status(state_dir: &Path, status: &NetworkStatus) -> io::Result<()> {
    let mut text = serde_json::to_string_pretty(status).map_err(io::Error::other)?;
    text.push('\n');
    write_atomic_private(&status_path(state_dir), text.as_bytes())
}

/// Read `<state>/daemon/network-hint.json` if present and valid.
pub fn read_hint(state_dir: &Path) -> Option<NetworkHint> {
    let raw = read_no_follow(&hint_path(state_dir), MAX_NETWORK_FILE_BYTES).ok()?;
    serde_json::from_slice(&raw).ok()
}

/// Read `<state>/daemon/network-hint.json` only if it is fresh relative to `now_epoch_ms`.
pub fn read_fresh_hint(state_dir: &Path, now_epoch_ms: i64) -> Option<NetworkHint> {
    read_hint(state_dir).filter(|h| h.is_fresh(now_epoch_ms))
}

/// Atomically persist `<state>/daemon/network-hint.json` (used by tests and helper tooling).
pub fn write_hint(state_dir: &Path, hint: &NetworkHint) -> io::Result<()> {
    let mut text = serde_json::to_string_pretty(hint).map_err(io::Error::other)?;
    text.push('\n');
    write_atomic_private(&hint_path(state_dir), text.as_bytes())
}

/// Read deterministic test network state from `CC_MOSS_TEST_NETWORK_STATE`, if set.
fn env_test_network_state() -> Option<ProbeOutcome> {
    let raw = std::env::var("CC_MOSS_TEST_NETWORK_STATE").ok()?;
    match raw.trim().to_ascii_lowercase().as_str() {
        "online" => Some(ProbeOutcome::Online),
        "offline" => Some(ProbeOutcome::Offline("test_forced_offline".to_string())),
        _ => None,
    }
}

/// Whether this process is running under test isolation where live DNS/TCP probes
/// must be bypassed and connectivity defaults to `Online`.
pub fn is_test_isolated(state_dir: &Path) -> bool {
    if cfg!(test) {
        return true;
    }
    for var in [
        "CC_MOSS_TEST_MODE",
        "CC_MOSS_DISABLE_NETWORK_PROBE",
        "CC_MOSS_FORBID_LAUNCHCTL",
    ] {
        if std::env::var_os(var).is_some() {
            return true;
        }
    }
    let tmp = std::env::temp_dir();
    if state_dir.starts_with(&tmp) {
        return true;
    }
    if let (Ok(canon_state), Ok(canon_tmp)) = (
        std::fs::canonicalize(state_dir),
        std::fs::canonicalize(&tmp),
    ) {
        if canon_state.starts_with(&canon_tmp) {
            return true;
        }
    }
    false
}

/// Probe upstream reachability by attempting DNS resolution + TCP connect (2s hard cap)
/// against [`PROBE_ENDPOINTS`]. Succeeds as soon as any single endpoint connects.
pub fn probe_upstream_reachability(timeout: Duration) -> ProbeOutcome {
    let (tx, rx) = mpsc::channel::<Result<(), &'static str>>();
    for &endpoint in PROBE_ENDPOINTS {
        let tx = tx.clone();
        let _ = std::thread::Builder::new()
            .name("cc-moss-net-ep".into())
            .spawn(move || {
                let res = match endpoint.to_socket_addrs() {
                    Ok(addrs) => {
                        let mut connected = false;
                        for addr in addrs.take(3) {
                            if TcpStream::connect_timeout(&addr, timeout).is_ok() {
                                connected = true;
                                break;
                            }
                        }
                        if connected {
                            Ok(())
                        } else {
                            Err("tcp_unreachable")
                        }
                    }
                    Err(_) => Err("dns_unreachable"),
                };
                let _ = tx.send(res);
            });
    }
    drop(tx);

    let deadline = Instant::now() + timeout;
    let mut last_err = "dns_unreachable";
    let mut received = 0usize;
    while received < PROBE_ENDPOINTS.len() {
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            break;
        };
        match rx.recv_timeout(remaining) {
            Ok(Ok(())) => return ProbeOutcome::Online,
            Ok(Err(reason)) => {
                last_err = reason;
                received += 1;
            }
            Err(_) => break,
        }
    }
    ProbeOutcome::Offline(last_err.to_string())
}

type CustomProbe = Box<dyn FnMut() -> ProbeOutcome + Send>;

/// Daemon-resident network reachability monitor with hysteresis and atomic status persistence.
pub struct NetworkMonitor {
    state_dir: PathBuf,
    timing: NetworkTiming,
    phase: NetworkPhase,
    since_ms: i64,
    updated_at_ms: i64,
    reason: Option<String>,
    offline_count: u32,
    last_recovery_at_ms: Option<i64>,
    offline_since_ms: Option<i64>,
    recovering_since: Option<Instant>,
    consecutive_failures: u32,
    next_probe: Instant,
    force_probe: bool,
    last_persisted_at: Option<Instant>,
    probe_handle: Option<JoinHandle<ProbeOutcome>>,
    custom_probe: Option<CustomProbe>,
    test_isolated: bool,
    offline_flag: Arc<AtomicBool>,
    recovered_wake: Arc<AtomicBool>,
    transport_failure_nudge: Arc<AtomicBool>,
}

impl NetworkMonitor {
    /// Create a monitor for `state_dir` using default production intervals and probes.
    ///
    /// In production (non-test), if a fresh `network-hint.json` already reports `online: false`
    /// or `CC_MOSS_TEST_NETWORK_STATE=offline`, the monitor initializes straight into
    /// `OfflineHibernating` so cold-boot subsystems do not spawn into a known outage.
    pub fn new(state_dir: &Path) -> Self {
        let now = Instant::now();
        let epoch_ms = now_ms();
        let test_isolated = is_test_isolated(state_dir);
        let initial_offline_reason = if let Some(forced) = env_test_network_state() {
            match forced {
                ProbeOutcome::Online => None,
                ProbeOutcome::Offline(reason) => Some(reason),
            }
        } else if !test_isolated {
            if read_fresh_hint(state_dir, epoch_ms).is_some_and(|h| !h.online) {
                Some("nw_path_unsatisfied".to_string())
            } else {
                None
            }
        } else {
            None
        };

        let (phase, reason, offline_count, offline_since_ms, offline_bool) =
            if let Some(reason) = initial_offline_reason {
                (
                    NetworkPhase::OfflineHibernating,
                    Some(reason),
                    1,
                    Some(epoch_ms),
                    true,
                )
            } else {
                (NetworkPhase::Online, None, 0, None, false)
            };

        let mut monitor = Self {
            state_dir: state_dir.to_path_buf(),
            timing: NetworkTiming::default(),
            phase,
            since_ms: epoch_ms,
            updated_at_ms: epoch_ms,
            reason,
            offline_count,
            last_recovery_at_ms: None,
            offline_since_ms,
            recovering_since: None,
            consecutive_failures: if offline_bool {
                OFFLINE_FAILURE_THRESHOLD
            } else {
                0
            },
            next_probe: now,
            force_probe: false,
            last_persisted_at: None,
            probe_handle: None,
            custom_probe: None,
            test_isolated,
            offline_flag: Arc::new(AtomicBool::new(offline_bool)),
            recovered_wake: Arc::new(AtomicBool::new(false)),
            transport_failure_nudge: Arc::new(AtomicBool::new(false)),
        };
        monitor.persist_status(now);
        monitor
    }

    /// Create a monitor with a deterministic synchronous probe closure and custom timing (for tests).
    pub fn with_probe<F>(
        state_dir: &Path,
        timing: NetworkTiming,
        now: Instant,
        now_epoch_ms: i64,
        probe: F,
    ) -> Self
    where
        F: FnMut() -> ProbeOutcome + Send + 'static,
    {
        let mut monitor = Self {
            state_dir: state_dir.to_path_buf(),
            timing,
            phase: NetworkPhase::Online,
            since_ms: now_epoch_ms,
            updated_at_ms: now_epoch_ms,
            reason: None,
            offline_count: 0,
            last_recovery_at_ms: None,
            offline_since_ms: None,
            recovering_since: None,
            consecutive_failures: 0,
            next_probe: now,
            force_probe: false,
            last_persisted_at: None,
            probe_handle: None,
            custom_probe: Some(Box::new(probe)),
            test_isolated: false,
            offline_flag: Arc::new(AtomicBool::new(false)),
            recovered_wake: Arc::new(AtomicBool::new(false)),
            transport_failure_nudge: Arc::new(AtomicBool::new(false)),
        };
        monitor.persist_status(now);
        monitor
    }

    /// Current network phase.
    pub fn phase(&self) -> NetworkPhase {
        self.phase
    }

    /// True while the daemon is hibernating or still confirming recovery (`!= Online`).
    pub fn is_offline(&self) -> bool {
        self.phase != NetworkPhase::Online
    }

    /// Snapshot of the persisted status payload.
    pub fn status(&self) -> NetworkStatus {
        NetworkStatus {
            schema: NETWORK_STATUS_SCHEMA,
            phase: self.phase,
            since_ms: self.since_ms,
            updated_at_ms: self.updated_at_ms,
            reason: self.reason.clone(),
            offline_count: self.offline_count,
            last_recovery_at_ms: self.last_recovery_at_ms,
        }
    }

    /// Shared atomic flag mirroring [`Self::is_offline`] for background worker threads.
    pub fn offline_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.offline_flag)
    }

    /// Shared atomic flag set to `true` when `NetworkTransition::Recovered` fires.
    pub fn recovered_wake_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.recovered_wake)
    }

    /// Shared atomic flag background threads (e.g. Slack) can set to trigger an immediate probe
    /// after observing a DNS/connection transport failure.
    pub fn transport_failure_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.transport_failure_nudge)
    }

    /// Schedule an immediate reachability probe on the next [`Self::tick`].
    pub fn force_probe_now(&mut self) {
        self.force_probe = true;
    }

    /// Record an observed transport failure (e.g. DNS failure or connection timeout) from
    /// Slack or Moss, accelerating the next reachability probe so offline detection does not
    /// wait for the full 20-second online polling interval.
    pub fn note_transport_failure(&mut self, _reason: &str) {
        self.force_probe = true;
        if self.phase == NetworkPhase::Online && self.consecutive_failures == 0 {
            self.consecutive_failures = 1;
        }
    }

    /// Advance the reachability state machine. Non-blocking on the daemon's 100ms main loop:
    /// live DNS/TCP probes run on a short-lived background thread.
    pub fn tick(&mut self, now: Instant, now_epoch_ms: i64) -> NetworkTransition {
        if self.transport_failure_nudge.swap(false, Ordering::AcqRel) {
            self.note_transport_failure("transport_error");
        }

        // 1. Reap any completed background probe first.
        if self
            .probe_handle
            .as_ref()
            .is_some_and(|handle| handle.is_finished())
        {
            if let Some(handle) = self.probe_handle.take() {
                if let Ok(outcome) = handle.join() {
                    return self.record_probe(outcome, now, now_epoch_ms);
                }
            }
        }

        if self.probe_handle.is_some() {
            return NetworkTransition::None;
        }

        if !self.force_probe && now < self.next_probe {
            return NetworkTransition::None;
        }
        self.force_probe = false;

        // 2. Deterministic env override (`CC_MOSS_TEST_NETWORK_STATE`).
        if let Some(forced) = env_test_network_state() {
            return self.record_probe(forced, now, now_epoch_ms);
        }

        // 3. Fast path: fresh `network-hint.json` with `online == false` skips network I/O (0ms).
        if let Some(hint) = read_fresh_hint(&self.state_dir, now_epoch_ms) {
            if !hint.online {
                return self.record_probe(
                    ProbeOutcome::Offline("nw_path_unsatisfied".to_string()),
                    now,
                    now_epoch_ms,
                );
            }
        }

        // 4. Injected test probe (synchronous).
        if let Some(ref mut custom) = self.custom_probe {
            let outcome = custom();
            return self.record_probe(outcome, now, now_epoch_ms);
        }

        // 5. Test isolation safety: never hit live DNS/TCP in isolated tests.
        if self.test_isolated {
            return self.record_probe(ProbeOutcome::Online, now, now_epoch_ms);
        }

        // 6. Production live probe on a bounded background thread.
        match std::thread::Builder::new()
            .name("cc-moss-net-probe".into())
            .spawn(|| probe_upstream_reachability(PROBE_CONNECT_TIMEOUT))
        {
            Ok(handle) => {
                self.probe_handle = Some(handle);
            }
            Err(_) => {
                // Thread spawn failure is not a network outage; try again at the next interval.
                self.next_probe = now + self.timing.online_interval;
            }
        }
        NetworkTransition::None
    }

    /// Apply a probe outcome to the hysteresis state machine.
    pub fn record_probe(
        &mut self,
        outcome: ProbeOutcome,
        now: Instant,
        now_epoch_ms: i64,
    ) -> NetworkTransition {
        self.updated_at_ms = now_epoch_ms;
        let mut transition = NetworkTransition::None;
        let mut status_changed = false;

        match (self.phase, outcome) {
            (NetworkPhase::Online, ProbeOutcome::Online) => {
                self.consecutive_failures = 0;
                self.next_probe = now + self.timing.online_interval;
            }
            (NetworkPhase::Online, ProbeOutcome::Offline(reason)) => {
                self.consecutive_failures = self.consecutive_failures.saturating_add(1);
                if self.consecutive_failures >= self.timing.failure_threshold.max(1) {
                    self.phase = NetworkPhase::OfflineHibernating;
                    self.since_ms = now_epoch_ms;
                    self.offline_since_ms = Some(now_epoch_ms);
                    self.recovering_since = None;
                    self.offline_count = self.offline_count.saturating_add(1);
                    self.reason = Some(reason.clone());
                    self.next_probe = now + self.timing.offline_interval;
                    self.offline_flag.store(true, Ordering::Release);
                    status_changed = true;
                    transition = NetworkTransition::WentOffline { reason };
                } else {
                    self.next_probe = now + self.timing.verify_offline_interval;
                }
            }
            (NetworkPhase::OfflineHibernating, ProbeOutcome::Offline(reason)) => {
                if self.reason.as_deref() != Some(reason.as_str()) {
                    self.reason = Some(reason);
                    status_changed = true;
                }
                self.next_probe = now + self.timing.offline_interval;
            }
            (NetworkPhase::OfflineHibernating, ProbeOutcome::Online) => {
                self.phase = NetworkPhase::Recovering;
                self.since_ms = now_epoch_ms;
                self.recovering_since = Some(now);
                self.reason = Some("verifying_connectivity".to_string());
                self.next_probe = now + self.timing.recover_confirm;
                status_changed = true;
                transition = NetworkTransition::Recovering;
            }
            (NetworkPhase::Recovering, ProbeOutcome::Offline(reason)) => {
                self.phase = NetworkPhase::OfflineHibernating;
                self.since_ms = now_epoch_ms;
                self.recovering_since = None;
                self.reason = Some(reason);
                self.next_probe = now + self.timing.offline_interval;
                status_changed = true;
            }
            (NetworkPhase::Recovering, ProbeOutcome::Online) => {
                let confirmed = self.recovering_since.is_some_and(|start| {
                    now.saturating_duration_since(start) >= self.timing.recover_confirm
                });
                if confirmed {
                    let offline_duration_ms = self
                        .offline_since_ms
                        .map(|s| now_epoch_ms.saturating_sub(s).max(0))
                        .unwrap_or(0);
                    self.phase = NetworkPhase::Online;
                    self.since_ms = now_epoch_ms;
                    self.last_recovery_at_ms = Some(now_epoch_ms);
                    self.offline_since_ms = None;
                    self.recovering_since = None;
                    self.consecutive_failures = 0;
                    self.reason = Some("recovery_complete".to_string());
                    self.next_probe = now + self.timing.online_interval;
                    self.offline_flag.store(false, Ordering::Release);
                    self.recovered_wake.store(true, Ordering::Release);
                    status_changed = true;
                    transition = NetworkTransition::Recovered {
                        offline_duration_ms,
                    };
                } else if let Some(start) = self.recovering_since {
                    self.next_probe = start + self.timing.recover_confirm;
                } else {
                    self.next_probe = now + self.timing.recover_confirm;
                }
            }
        }

        let heartbeat_due = self
            .last_persisted_at
            .is_none_or(|t| now.saturating_duration_since(t) >= STATUS_HEARTBEAT_INTERVAL);
        if status_changed || heartbeat_due {
            self.persist_status(now);
        }
        transition
    }

    fn persist_status(&mut self, now: Instant) {
        if self.state_dir.is_absolute() {
            let _ = write_status(&self.state_dir, &self.status());
            self.last_persisted_at = Some(now);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::Mutex;

    fn test_timing() -> NetworkTiming {
        NetworkTiming {
            online_interval: Duration::from_secs(20),
            offline_interval: Duration::from_secs(5),
            verify_offline_interval: Duration::from_secs(1),
            recover_confirm: Duration::from_secs(3),
            failure_threshold: 2,
        }
    }

    #[test]
    fn state_machine_debounces_offline_and_confirms_recovery() {
        let tmp = tempfile::tempdir().unwrap();
        let outcomes = Arc::new(Mutex::new(VecDeque::from(vec![
            ProbeOutcome::Offline("dns_unreachable".into()),
            ProbeOutcome::Offline("dns_unreachable".into()),
            ProbeOutcome::Online,
            ProbeOutcome::Online,
        ])));
        let q = Arc::clone(&outcomes);
        let t0 = Instant::now();
        let mut mon = NetworkMonitor::with_probe(
            tmp.path(),
            test_timing(),
            t0,
            1_700_000_000_000,
            move || {
                q.lock()
                    .unwrap()
                    .pop_front()
                    .unwrap_or(ProbeOutcome::Online)
            },
        );

        assert_eq!(mon.phase(), NetworkPhase::Online);
        assert!(!mon.is_offline());

        // 1st failure: stays Online (debounced), schedules quick verify in 1s.
        assert_eq!(mon.tick(t0, 1_700_000_000_000), NetworkTransition::None);
        assert_eq!(mon.phase(), NetworkPhase::Online);
        assert!(!mon.is_offline());

        // Before verify interval (500ms): no probe yet.
        assert_eq!(
            mon.tick(t0 + Duration::from_millis(500), 1_700_000_000_500),
            NetworkTransition::None
        );

        // 2nd consecutive failure at +1s: transitions to OfflineHibernating.
        assert_eq!(
            mon.tick(t0 + Duration::from_secs(1), 1_700_000_001_000),
            NetworkTransition::WentOffline {
                reason: "dns_unreachable".into(),
            }
        );
        assert_eq!(mon.phase(), NetworkPhase::OfflineHibernating);
        assert!(mon.is_offline());
        assert!(mon.offline_flag().load(Ordering::Relaxed));

        let persisted = read_status(tmp.path()).expect("network-status.json persisted");
        assert_eq!(persisted.schema, 1);
        assert_eq!(persisted.phase, NetworkPhase::OfflineHibernating);
        assert_eq!(persisted.offline_count, 1);
        assert_eq!(persisted.reason.as_deref(), Some("dns_unreachable"));

        // 1st online probe at +6s: transitions to Recovering (still hibernating for 3s confirm).
        assert_eq!(
            mon.tick(t0 + Duration::from_secs(6), 1_700_000_006_000),
            NetworkTransition::Recovering
        );
        assert_eq!(mon.phase(), NetworkPhase::Recovering);
        assert!(mon.is_offline());

        // 2nd online probe at +9s (>=3s confirm): emits Recovered and transitions to Online.
        assert_eq!(
            mon.tick(t0 + Duration::from_secs(9), 1_700_000_009_000),
            NetworkTransition::Recovered {
                offline_duration_ms: 8_000,
            }
        );
        assert_eq!(mon.phase(), NetworkPhase::Online);
        assert!(!mon.is_offline());
        assert!(!mon.offline_flag().load(Ordering::Relaxed));
        assert!(mon.recovered_wake_flag().load(Ordering::Relaxed));

        let persisted = read_status(tmp.path()).expect("network-status.json updated");
        assert_eq!(persisted.phase, NetworkPhase::Online);
        assert_eq!(persisted.last_recovery_at_ms, Some(1_700_000_009_000));
        assert_eq!(persisted.reason.as_deref(), Some("recovery_complete"));
    }

    #[test]
    fn recovering_flapping_back_offline_returns_to_hibernating() {
        let tmp = tempfile::tempdir().unwrap();
        let outcomes = Arc::new(Mutex::new(VecDeque::from(vec![
            ProbeOutcome::Offline("dns_unreachable".into()),
            ProbeOutcome::Offline("dns_unreachable".into()),
            ProbeOutcome::Online,
            ProbeOutcome::Offline("tcp_unreachable".into()),
        ])));
        let q = Arc::clone(&outcomes);
        let t0 = Instant::now();
        let mut mon = NetworkMonitor::with_probe(
            tmp.path(),
            test_timing(),
            t0,
            1_700_000_000_000,
            move || {
                q.lock()
                    .unwrap()
                    .pop_front()
                    .unwrap_or(ProbeOutcome::Online)
            },
        );

        assert_eq!(mon.tick(t0, 1_700_000_000_000), NetworkTransition::None);
        assert!(matches!(
            mon.tick(t0 + Duration::from_secs(1), 1_700_000_001_000),
            NetworkTransition::WentOffline { .. }
        ));
        assert_eq!(
            mon.tick(t0 + Duration::from_secs(6), 1_700_000_006_000),
            NetworkTransition::Recovering
        );
        // Fails during 3s confirm -> drops back to OfflineHibernating without emitting Recovered.
        assert_eq!(
            mon.tick(t0 + Duration::from_secs(9), 1_700_000_009_000),
            NetworkTransition::None
        );
        assert_eq!(mon.phase(), NetworkPhase::OfflineHibernating);
        assert!(mon.is_offline());
        assert!(!mon.recovered_wake_flag().load(Ordering::Relaxed));
    }

    #[test]
    fn fresh_network_hint_overrides_probe_and_stale_hint_falls_back() {
        let tmp = tempfile::tempdir().unwrap();
        let probe_calls = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let calls = Arc::clone(&probe_calls);
        let t0 = Instant::now();
        let epoch0 = 1_700_000_000_000_i64;
        let mut mon =
            NetworkMonitor::with_probe(tmp.path(), test_timing(), t0, epoch0, move || {
                calls.fetch_add(1, Ordering::SeqCst);
                ProbeOutcome::Online
            });

        // Write a fresh offline hint (<90s old).
        write_hint(
            tmp.path(),
            &NetworkHint {
                schema: 1,
                online: false,
                interface: Some("en0".into()),
                power_state: None,
                updated_at_ms: epoch0,
            },
        )
        .unwrap();

        // Tick 1 + verify tick 2: both use the fresh offline hint without calling the Rust probe!
        assert_eq!(mon.tick(t0, epoch0), NetworkTransition::None);
        assert_eq!(
            mon.tick(t0 + Duration::from_secs(1), epoch0 + 1_000),
            NetworkTransition::WentOffline {
                reason: "nw_path_unsatisfied".into(),
            }
        );
        assert_eq!(probe_calls.load(Ordering::SeqCst), 0);

        // Advance past 90s so the hint becomes stale: monitor falls back to the Rust probe (Online).
        let stale_epoch = epoch0 + HINT_FRESH_WINDOW_MS + 5_000;
        let stale_now = t0 + Duration::from_secs(95);
        assert_eq!(
            mon.tick(stale_now, stale_epoch),
            NetworkTransition::Recovering
        );
        assert_eq!(probe_calls.load(Ordering::SeqCst), 1);

        assert_eq!(
            mon.tick(stale_now + Duration::from_secs(3), stale_epoch + 3_000),
            NetworkTransition::Recovered {
                offline_duration_ms: (stale_epoch + 3_000) - (epoch0 + 1_000),
            }
        );
        assert_eq!(probe_calls.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn transport_failure_nudge_triggers_immediate_verify_probe() {
        let tmp = tempfile::tempdir().unwrap();
        let t0 = Instant::now();
        let epoch0 = 1_700_000_000_000_i64;
        let outcomes = Arc::new(Mutex::new(VecDeque::from(vec![
            ProbeOutcome::Online,
            ProbeOutcome::Offline("dns_unreachable".into()),
        ])));
        let q = Arc::clone(&outcomes);
        let mut mon =
            NetworkMonitor::with_probe(tmp.path(), test_timing(), t0, epoch0, move || {
                q.lock()
                    .unwrap()
                    .pop_front()
                    .unwrap_or(ProbeOutcome::Online)
            });

        // Initial online probe sets next_probe = t0 + 20s.
        assert_eq!(mon.tick(t0, epoch0), NetworkTransition::None);
        assert_eq!(mon.phase(), NetworkPhase::Online);

        // Slack signals a transport failure at +2s (well before the 20s interval).
        mon.transport_failure_flag().store(true, Ordering::Release);
        assert_eq!(
            mon.tick(t0 + Duration::from_secs(2), epoch0 + 2_000),
            NetworkTransition::WentOffline {
                reason: "dns_unreachable".into(),
            }
        );
        assert_eq!(mon.phase(), NetworkPhase::OfflineHibernating);
    }
}
