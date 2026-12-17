#[allow(unused_imports)]
use super::*;

// ---------------------------------------------------------------- daemon bridge

/// Dynamic daemon supervisor for the Slack Socket Mode bridge: spawns the `cc-moss-slack`
/// thread (and initializes HTTP/Keychain handles) ONLY while `[slack] enabled = true`.
/// When Slack is not connected/enabled, ZERO Slack thread is spawned and ZERO Keychain
/// or network calls occur.
pub struct SlackSupervisor {
    pub(super) state: PathBuf,
    pub(super) cfg_path: PathBuf,
    pub(super) daemon_stop: Arc<AtomicBool>,
    pub(super) worker_stop: Option<Arc<AtomicBool>>,
    pub(super) handle: Option<std::thread::JoinHandle<()>>,
    pub(super) spawned_at: Option<Instant>,
    pub(super) respawn_backoff: Duration,
    pub(super) next_check: Instant,
    pub(super) was_enabled: Option<bool>,
    pub(super) stale_first_seen: Option<(Instant, i64)>,
    pub(super) detached_stale_workers: u32,
    pub(super) network_offline: Arc<AtomicBool>,
    pub(super) network_recovered_wake: Arc<AtomicBool>,
    pub(super) network_transport_nudge: Arc<AtomicBool>,
}

pub(super) const SLACK_SUPERVISOR_CHECK_EVERY: Duration = Duration::from_secs(2);
pub(super) const SLACK_RESPAWN_BACKOFF_MIN: Duration = Duration::from_secs(2);
pub(super) const SLACK_RESPAWN_BACKOFF_MAX: Duration = Duration::from_secs(30);
pub(super) const SLACK_HEALTHY_RESET_AFTER: Duration = Duration::from_secs(60);
/// Wall-clock heartbeat age (6x `STATUS_HEARTBEAT_INTERVAL`) past which a live
/// `cc-moss-slack` worker is suspected of being wedged in a blocking syscall.
pub(super) const SLACK_STALE_HEARTBEAT_AFTER_MS: i64 = 180_000;
/// Continuous monotonic awake grace window required before detaching a stale worker,
/// preventing false-positive restarts on the first tick immediately after macOS wake.
pub(super) const SLACK_STALE_CONFIRM_GRACE: Duration = Duration::from_secs(30);
/// Cap on detached wedged worker threads before escalating to a clean daemon restart
/// via `launchd` (`ThrottleInterval = 5s`).
pub(super) const SLACK_MAX_DETACHED_STALE_WORKERS: u32 = 3;

impl SlackSupervisor {
    pub fn new(state: PathBuf, cfg_path: PathBuf, daemon_stop: Arc<AtomicBool>) -> Self {
        Self {
            state,
            cfg_path,
            daemon_stop,
            worker_stop: None,
            handle: None,
            spawned_at: None,
            respawn_backoff: SLACK_RESPAWN_BACKOFF_MIN,
            next_check: Instant::now(),
            was_enabled: None,
            stale_first_seen: None,
            detached_stale_workers: 0,
            network_offline: Arc::new(AtomicBool::new(false)),
            network_recovered_wake: Arc::new(AtomicBool::new(false)),
            network_transport_nudge: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Attach daemon-owned network reachability signals so the Slack bridge
    /// hibernates cleanly while offline, wakes immediately upon recovery, and
    /// nudges the network monitor on DNS/connection transport errors.
    pub fn set_network_signals(
        &mut self,
        network_offline: Arc<AtomicBool>,
        network_recovered_wake: Arc<AtomicBool>,
        network_transport_nudge: Arc<AtomicBool>,
    ) {
        self.network_offline = network_offline;
        self.network_recovered_wake = network_recovered_wake;
        self.network_transport_nudge = network_transport_nudge;
    }

    /// Wake the Slack bridge worker thread immediately (e.g. after network recovery).
    pub fn wake_worker(&self) {
        if let Some(handle) = self.handle.as_ref() {
            handle.thread().unpark();
        }
    }

    /// Evaluate whether the active worker's persisted `slack-status.json` heartbeat has
    /// remained stale past [`SLACK_STALE_HEARTBEAT_AFTER_MS`] across at least
    /// [`SLACK_STALE_CONFIRM_GRACE`] of continuous monotonic awake time.
    ///
    /// Returns `Some(stale_age_secs)` when recovery should trigger.
    pub(super) fn evaluate_stale_heartbeat(
        &mut self,
        now: Instant,
        now_epoch_ms: i64,
        status: Option<&SlackStatus>,
        current_pid: u32,
    ) -> Option<u64> {
        let Some(st) = status else {
            self.stale_first_seen = None;
            return None;
        };
        if !st.connected || st.daemon_pid != Some(current_pid) {
            self.stale_first_seen = None;
            return None;
        }
        let Some(updated_at_ms) = st.updated_at_ms else {
            self.stale_first_seen = None;
            return None;
        };
        let age_ms = now_epoch_ms.saturating_sub(updated_at_ms);
        if age_ms < SLACK_STALE_HEARTBEAT_AFTER_MS {
            self.stale_first_seen = None;
            return None;
        }
        match self.stale_first_seen {
            Some((first_at, seen_ts)) if seen_ts == updated_at_ms => {
                if now.saturating_duration_since(first_at) >= SLACK_STALE_CONFIRM_GRACE {
                    self.stale_first_seen = None;
                    Some((age_ms / 1000) as u64)
                } else {
                    None
                }
            }
            _ => {
                self.stale_first_seen = Some((now, updated_at_ms));
                None
            }
        }
    }

    pub fn tick(&mut self, now: Instant, log_fn: &dyn Fn(&str)) {
        if self.network_recovered_wake.load(Ordering::Relaxed) {
            self.wake_worker();
        }
        if now < self.next_check {
            return;
        }
        self.next_check = now + SLACK_SUPERVISOR_CHECK_EVERY;

        let enabled = Config::load_from(&self.cfg_path)
            .unwrap_or_default()
            .slack
            .enabled;

        if !enabled {
            if self.handle.is_some() {
                self.stop_and_join(log_fn);
                log_fn("slack bridge stopped (slack.enabled = false)");
            } else if self.was_enabled.is_none() {
                log_fn("slack bridge not started (slack.enabled = false)");
            }
            self.was_enabled = Some(false);
            self.respawn_backoff = SLACK_RESPAWN_BACKOFF_MIN;
            return;
        }

        self.was_enabled = Some(true);
        if let Some(handle) = self.handle.as_ref() {
            if !handle.is_finished() {
                let alive_for = self
                    .spawned_at
                    .map(|t| now.saturating_duration_since(t))
                    .unwrap_or_default();
                if alive_for >= SLACK_HEALTHY_RESET_AFTER {
                    self.respawn_backoff = SLACK_RESPAWN_BACKOFF_MIN;
                }
                if self.network_offline.load(Ordering::Relaxed) {
                    self.stale_first_seen = None;
                } else if alive_for >= Duration::from_millis(SLACK_STALE_HEARTBEAT_AFTER_MS as u64)
                {
                    let status = slack::read_status(&self.state);
                    if let Some(age_secs) = self.evaluate_stale_heartbeat(
                        now,
                        now_ms(),
                        status.as_ref(),
                        std::process::id(),
                    ) {
                        // Signal the wedged worker to stop and detach its handle (never block
                        // the daemon main loop on `.join()` while the thread may be stuck in a
                        // kernel TLS/socket syscall).
                        if let Some(ws) = self.worker_stop.take() {
                            ws.store(true, Ordering::SeqCst);
                        }
                        if let Some(wedged) = self.handle.take() {
                            wedged.thread().unpark();
                            drop(wedged);
                        }
                        self.spawned_at = None;
                        self.detached_stale_workers = self.detached_stale_workers.saturating_add(1);
                        update_bridge_error(
                            &self.state,
                            &format!(
                                "Slack bridge heartbeat stale for {age_secs}s; recovering worker"
                            ),
                        );
                        if moss_core::debug::should_record(
                            moss_core::debug::DebugLevel::Error,
                            "slack",
                        ) {
                            moss_core::debug::DebugEvent::builder(
                                moss_core::debug::DebugLevel::Error,
                                "slack",
                                "bridge_heartbeat_stale_recovery",
                            )
                            .decision("recover")
                            .data(serde_json::json!({
                                "stale_secs": age_secs,
                                "detached_count": self.detached_stale_workers,
                            }))
                            .emit();
                        }
                        if self.detached_stale_workers > SLACK_MAX_DETACHED_STALE_WORKERS {
                            log_fn(&format!(
                                "error: slack bridge wedged {} times (heartbeat stale {}s); requesting clean daemon restart",
                                self.detached_stale_workers, age_secs
                            ));
                            self.daemon_stop.store(true, Ordering::SeqCst);
                            return;
                        }
                        log_fn(&format!(
                            "error: slack bridge heartbeat stale for {}s; detaching wedged worker (#{}) and scheduling respawn",
                            age_secs, self.detached_stale_workers
                        ));
                        let wait = self.respawn_backoff;
                        self.respawn_backoff =
                            (self.respawn_backoff * 2).min(SLACK_RESPAWN_BACKOFF_MAX);
                        self.next_check = now + wait;
                        return;
                    }
                } else {
                    self.stale_first_seen = None;
                }
                return;
            }
            // Worker thread died unexpectedly (e.g. panic or premature exit): reap and respawn.
            self.stale_first_seen = None;
            let dead = self.handle.take().unwrap();
            if let Some(ws) = self.worker_stop.take() {
                ws.store(true, Ordering::SeqCst);
            }
            match dead.join() {
                Ok(()) => {
                    log_fn("error: slack bridge worker exited unexpectedly; scheduling restart")
                }
                Err(_) => {
                    log_fn("error: slack bridge worker panicked; scheduling automatic restart")
                }
            }
            let wait = self.respawn_backoff;
            self.respawn_backoff = (self.respawn_backoff * 2).min(SLACK_RESPAWN_BACKOFF_MAX);
            self.next_check = now + wait;
            return;
        }
        let worker_stop = Arc::new(AtomicBool::new(false));
        let state = self.state.clone();
        let cfg_path = self.cfg_path.clone();
        let daemon_stop = Arc::clone(&self.daemon_stop);
        let thread_stop = Arc::clone(&worker_stop);
        let net_offline = Arc::clone(&self.network_offline);
        let net_wake = Arc::clone(&self.network_recovered_wake);
        let net_nudge = Arc::clone(&self.network_transport_nudge);
        let handle = std::thread::Builder::new()
            .name("cc-moss-slack".into())
            .spawn(move || {
                let paths = Paths::new(&state);
                let api = HttpSlackApi::from_env();
                let store = keychain::default_store();
                let combined_stop = Arc::new(AtomicBool::new(false));
                // Bridge exits when either worker_stop or daemon_stop flips.
                let poll_stop = Arc::clone(&combined_stop);
                let d_stop = Arc::clone(&daemon_stop);
                let w_stop = Arc::clone(&thread_stop);
                let _watcher = std::thread::Builder::new()
                    .name("cc-moss-slack-stop".into())
                    .spawn(move || {
                        while !poll_stop.load(Ordering::Relaxed) {
                            if d_stop.load(Ordering::Relaxed) || w_stop.load(Ordering::Relaxed) {
                                poll_stop.store(true, Ordering::SeqCst);
                                break;
                            }
                            std::thread::sleep(Duration::from_millis(100));
                        }
                    });
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    run_bridge_with_network(
                        &state,
                        &cfg_path,
                        &paths,
                        &api,
                        &*store,
                        &combined_stop,
                        &net_offline,
                        &net_wake,
                        &net_nudge,
                    );
                }));
                combined_stop.store(true, Ordering::SeqCst);
                if result.is_err() {
                    update_bridge_error(&state, "slack bridge worker panicked");
                    let _ = moss_core::daemon::append_log(
                        &paths.log,
                        "error: slack bridge caught panic; supervisor will respawn worker",
                    );
                }
            })
            .expect("spawn cc-moss-slack worker");
        self.worker_stop = Some(worker_stop);
        self.handle = Some(handle);
        self.spawned_at = Some(now);
        log_fn("slack bridge started (slack.enabled = true)");
    }

    pub fn stop_and_join(&mut self, log_fn: &dyn Fn(&str)) {
        if let Some(ws) = self.worker_stop.take() {
            ws.store(true, Ordering::SeqCst);
        }
        if let Some(handle) = self.handle.take() {
            handle.thread().unpark();
            if handle.join().is_err() {
                log_fn("error: slack bridge worker stopped unexpectedly");
            }
        }
        self.spawned_at = None;
        self.stale_first_seen = None;
    }

    #[cfg(test)]
    pub fn is_running(&self) -> bool {
        self.handle.as_ref().is_some_and(|h| !h.is_finished())
    }
}

/// Spawn the background Slack Socket Mode bridge thread owned by `cc-moss daemon run`.
#[allow(dead_code)]
pub fn worker(stop: Arc<AtomicBool>) -> std::thread::JoinHandle<()> {
    std::thread::Builder::new()
        .name("cc-moss-slack".into())
        .spawn(move || {
            let state = store_dir::state_dir();
            let cfg_path = moss_core::config::config_path();
            let paths = Paths::new(&state);
            let api = HttpSlackApi::from_env();
            let store = keychain::default_store();
            run_bridge(&state, &cfg_path, &paths, &api, &*store, &stop);
        })
        .expect("spawn cc-moss-slack worker")
}

/// Record the newest top-level Owner DM message timestamp per DM channel so
/// out-of-order replies to older DM turns can automatically quote the original message.
pub(super) fn record_latest_dm_inbound_ts(
    latest_dm_inbound_ts: &mut HashMap<String, String>,
    channel_id: &str,
    ts: &str,
) {
    let trimmed = ts.trim();
    if channel_id.is_empty() || trimmed.is_empty() {
        return;
    }
    let should_update = latest_dm_inbound_ts
        .get(channel_id)
        .is_none_or(|prev| ts_sort_tuple(trimmed) > ts_sort_tuple(prev));
    if should_update {
        latest_dm_inbound_ts.insert(channel_id.to_string(), trimmed.to_string());
    }
}

/// Sleep up to `dur` while breaking immediately on `stop`, `network_offline`, or
/// `network_recovered_wake`. Returns `true` when woken early by `network_recovered_wake`.
fn sleep_backoff_with_network(
    stop: &Arc<AtomicBool>,
    network_offline: &Arc<AtomicBool>,
    network_recovered_wake: &Arc<AtomicBool>,
    dur: Duration,
) -> bool {
    let deadline = Instant::now() + dur;
    while !stop.load(Ordering::Relaxed) && Instant::now() < deadline {
        if network_recovered_wake.swap(false, Ordering::AcqRel) {
            return true;
        }
        if network_offline.load(Ordering::Relaxed) {
            return false;
        }
        let left = deadline.saturating_duration_since(Instant::now());
        std::thread::park_timeout(left.min(Duration::from_millis(250)));
    }
    false
}

/// Sleep 1-second hibernation slices while `network_offline` remains true.
fn sleep_offline_slice(stop: &Arc<AtomicBool>, network_offline: &Arc<AtomicBool>) {
    let deadline = Instant::now() + Duration::from_secs(1);
    while !stop.load(Ordering::Relaxed)
        && network_offline.load(Ordering::Relaxed)
        && Instant::now() < deadline
    {
        let left = deadline.saturating_duration_since(Instant::now());
        std::thread::park_timeout(left.min(Duration::from_millis(200)));
    }
}

pub(super) fn run_bridge(
    state: &Path,
    cfg_path: &Path,
    paths: &Paths,
    api: &dyn SlackApi,
    store: &dyn SecretStore,
    stop: &Arc<AtomicBool>,
) {
    let offline = Arc::new(AtomicBool::new(false));
    let wake = Arc::new(AtomicBool::new(false));
    let nudge = Arc::new(AtomicBool::new(false));
    run_bridge_with_network(
        state, cfg_path, paths, api, store, stop, &offline, &wake, &nudge,
    );
}

#[allow(clippy::too_many_arguments)]
pub(super) fn run_bridge_with_network(
    state: &Path,
    cfg_path: &Path,
    paths: &Paths,
    api: &dyn SlackApi,
    store: &dyn SecretStore,
    stop: &Arc<AtomicBool>,
    network_offline: &Arc<AtomicBool>,
    network_recovered_wake: &Arc<AtomicBool>,
    network_transport_nudge: &Arc<AtomicBool>,
) {
    let _status_guard = BridgeStatusDropGuard { state };
    let mut backoff = BACKOFF_MIN;
    let mut st = BridgeState::new(state, paths);
    let mut hibernating = false;

    while !stop.load(Ordering::Relaxed) {
        let cfg = Config::load_from(cfg_path).unwrap_or_default();
        if !cfg.slack.enabled {
            ask::Store::new(state).untake("slack");
            if slack::read_status(state).is_some_and(|s| s.connected) {
                update_bridge_disconnected(state, None);
            }
            st.fatal_auth_pause = None;
            hibernating = false;
            backoff = BACKOFF_MIN;
            sleep_interruptible(stop, CONFIG_RELOAD_INTERVAL);
            continue;
        }
        if network_offline.load(Ordering::Relaxed) {
            if !hibernating {
                hibernating = true;
                ask::Store::new(state).untake("slack");
                update_bridge_hibernating(state);
                log_daemon(
                    paths,
                    "entering offline hibernation (waiting for network recovery)",
                );
            }
            sleep_offline_slice(stop, network_offline);
            continue;
        }
        if hibernating || network_recovered_wake.swap(false, Ordering::AcqRel) {
            if hibernating {
                hibernating = false;
                log_daemon(paths, "network recovered; waking Slack bridge immediately");
            }
            backoff = BACKOFF_MIN;
        }
        if let Some(ref pause) = st.fatal_auth_pause {
            if pause.should_resume(state, store) {
                st.fatal_auth_pause = None;
                backoff = BACKOFF_MIN;
                log_daemon(
                    paths,
                    "detected updated Slack credentials or status; resuming bridge",
                );
            } else {
                sleep_interruptible(stop, CONFIG_RELOAD_INTERVAL);
                continue;
            }
        }

        let tokens = match keychain::load_tokens(store) {
            Ok(t) => t,
            Err(SecretError::Locked) => {
                let mut prev = slack::read_status(state).unwrap_or_default();
                prev.connected = false;
                prev.keychain_locked = true;
                prev.last_error = Some("macOS Keychain is locked (exit 36)".into());
                let prev = enrich_slack_status(state, prev);
                let _ = slack::write_status(state, &prev);
                log_daemon(
                    paths,
                    "Keychain is locked (exit 36); keeping saved credentials and retrying later",
                );
                sleep_interruptible(stop, jittered_backoff(backoff));
                backoff = socket::next_backoff(backoff);
                continue;
            }
            Err(SecretError::NotFound) => {
                sleep_interruptible(stop, Duration::from_secs(10));
                continue;
            }
            Err(SecretError::Io(msg)) => {
                log_daemon(paths, &format!("keychain error: {msg}"));
                sleep_interruptible(stop, jittered_backoff(backoff));
                backoff = socket::next_backoff(backoff);
                continue;
            }
        };

        let auth = match api.auth_test(&tokens.bot_token) {
            Ok(a) => a,
            Err(e) => {
                if matches!(e, SlackApiError::Transport(_)) {
                    network_transport_nudge.store(true, Ordering::Release);
                }
                update_bridge_error(state, &format!("auth.test failed: {e}"));
                log_daemon(paths, &format!("auth.test failed: {e}"));
                if e.is_fatal_auth() {
                    st.fatal_auth_pause = Some(FatalAuthPause::capture(state, Some(&tokens)));
                    continue;
                }
                if sleep_backoff_with_network(
                    stop,
                    network_offline,
                    network_recovered_wake,
                    jittered_backoff(backoff),
                ) {
                    backoff = BACKOFF_MIN;
                } else {
                    backoff = socket::next_backoff(backoff);
                }
                continue;
            }
        };

        let conn = match api.apps_connections_open(&tokens.app_token) {
            Ok(c) => c,
            Err(e) => {
                if matches!(e, SlackApiError::Transport(_)) {
                    network_transport_nudge.store(true, Ordering::Release);
                }
                update_bridge_error(state, &format!("apps.connections.open failed: {e}"));
                log_daemon(paths, &format!("apps.connections.open failed: {e}"));
                if e.is_fatal_auth() {
                    st.fatal_auth_pause = Some(FatalAuthPause::capture(state, Some(&tokens)));
                    continue;
                }
                if sleep_backoff_with_network(
                    stop,
                    network_offline,
                    network_recovered_wake,
                    jittered_backoff(backoff),
                ) {
                    backoff = BACKOFF_MIN;
                } else {
                    backoff = socket::next_backoff(backoff);
                }
                continue;
            }
        };

        let (owner_username, owner_display_name, owner_avatar_entry) =
            match cfg.slack.owner_user_id.as_deref() {
                Some(uid) => match api.users_info(&tokens.bot_token, uid) {
                    Ok(info) => {
                        let avatar = info.avatar_url.map(|u| (uid.to_string(), u));
                        (info.username, info.display_name, avatar)
                    }
                    Err(_) => (None, None, None),
                },
                None => (None, None, None),
            };

        let (bot_display_name, bot_avatar_file) =
            sync_bot_identity(state, api, &tokens.bot_token, &auth.user_id);

        // Defer writing `connected: true`, resetting reconnect backoff, and running
        // `sync_initial` until the WebSocket handshake actually succeeds AND Slack
        // delivers `SocketFrame::Hello` (prevents 5s DNS reconnect loops and false online status).
        let mut pending_live_status = Some(SlackStatus {
            schema: STATUS_SCHEMA,
            connected: true,
            workspace_name: Some(auth.team.clone()),
            bot_user_id: Some(auth.user_id.clone()),
            bot_name: Some(auth.user.clone()),
            bot_display_name,
            bot_avatar_file,
            owner_user_id: cfg.slack.owner_user_id.clone(),
            owner_username,
            owner_display_name,
            keychain_locked: false,
            last_error: None,
            daemon_pid: Some(std::process::id()),
            updated_at_ms: None,
            ..SlackStatus::default()
        });
        let file_scopes_hint = auth_file_scopes_hint(&auth);
        let mut pending_owner_avatar = owner_avatar_entry;
        let brain_home = moss::home_dir(state);

        let mut hello_received = false;
        let mut last_status_heartbeat = Instant::now();
        let mut last_cfg_check = Instant::now();
        let mut last_avatar_sync = Instant::now();
        let mut last_taker_touch: Option<Instant> = None;
        let mut last_boot_notice_try: Option<Instant> = None;
        let mut last_sentinel_try: Option<Instant> = None;
        let mut last_step_up_try: Option<Instant> = None;
        let mut active_cfg = cfg;
        let bot_user_id = auth.user_id.clone();
        let team_id = auth.team_id.clone();

        let exit = socket::run_socket_session(
            &conn.url,
            stop,
            WATCHDOG_TIMEOUT,
            |event| match event {
                SocketEvent::Frame(frame) => {
                    if matches!(frame, SocketFrame::Hello { .. }) && !hello_received {
                        hello_received = true;
                        last_status_heartbeat = Instant::now();
                        if let Some(mut st) = pending_live_status.take() {
                            st.daemon_pid = Some(std::process::id());
                            st.updated_at_ms = Some(now_ms());
                            let live_status =
                                enrich_slack_status_with_scopes(state, st, file_scopes_hint);
                            let _ = slack::write_status(state, &live_status);
                            if let Some(name) = live_status
                                .bot_display_name
                                .as_deref()
                                .or(live_status.bot_name.as_deref())
                            {
                                let _ = crate::cmd::moss::sync_persona_identity_with_slack(
                                    state,
                                    &brain_home,
                                    name,
                                    false,
                                );
                            }
                        }
                        log_daemon(
                            paths,
                            &format!("connected to {} (@{})", auth.team, auth.user),
                        );
                        if moss_core::debug::should_record(
                            moss_core::debug::DebugLevel::Info,
                            "slack",
                        ) {
                            moss_core::debug::DebugEvent::builder(
                                moss_core::debug::DebugLevel::Info,
                                "slack",
                                "socket_connected",
                            )
                            .decision("allow")
                            .data(serde_json::json!({ "team_id": team_id }))
                            .emit();
                        }
                        let initial_brain = moss_core::brain::Brain::open(&brain_home).ok();
                        let (users_synced, channels_synced) = st.context_cache.sync_initial(
                            api,
                            &tokens.bot_token,
                            initial_brain.as_ref(),
                            &active_cfg.slack.allowed_channel_ids,
                            Instant::now(),
                        );
                        let mut avatar_entries = st.context_cache.cached_user_avatars();
                        if let Some((uid, url)) = pending_owner_avatar.take() {
                            if !avatar_entries.iter().any(|(id, _)| id == &uid) {
                                avatar_entries.insert(0, (uid, url));
                            }
                        }
                        spawn_contact_avatar_cache_sync(state, avatar_entries);
                        if users_synced > 0 || channels_synced > 0 {
                            log_daemon(
                                paths,
                                &format!(
                                    "synced Slack context ({users_synced} users, {channels_synced} channels)"
                                ),
                            );
                        }
                    }
                    let env = BridgeEnv {
                        state,
                        paths,
                        api,
                        bot_token: &tokens.bot_token,
                        cfg: &active_cfg,
                        bot_user_id: &bot_user_id,
                        team_id: &team_id,
                    };
                    handle_socket_frame_with_state(&env, &mut st, frame, Instant::now());
                    IdleAction::Continue
                }
                SocketEvent::Idle => {
                    if network_offline.load(Ordering::Relaxed) {
                        return IdleAction::Close;
                    }
                    if last_cfg_check.elapsed() >= CONFIG_RELOAD_INTERVAL {
                        last_cfg_check = Instant::now();
                        if let Ok(fresh) = Config::load_from(cfg_path) {
                            active_cfg = fresh;
                            if !active_cfg.slack.enabled {
                                return IdleAction::Close;
                            }
                        }
                        sync_backfill_epochs(
                            state,
                            &mut st.last_moss_epoch,
                            &mut st.last_worker_epochs,
                            &mut st.context_cache,
                        );
                    }
                    if !hello_received {
                        return IdleAction::Continue;
                    }
                    let now = Instant::now();
                    if now.saturating_duration_since(last_status_heartbeat)
                        >= STATUS_HEARTBEAT_INTERVAL
                    {
                        last_status_heartbeat = now;
                        touch_bridge_heartbeat(state);
                    }
                    if st
                        .last_step_up_prune
                        .is_none_or(|t| now.saturating_duration_since(t) >= STEP_UP_PRUNE_INTERVAL)
                    {
                        st.last_step_up_prune = Some(now);
                        match StepUpStore::prune_terminal(
                            state,
                            now_ms(),
                            moss_core::slack::step_up::STEP_UP_TERMINAL_RETENTION_MS,
                        ) {
                            Ok(pruned) if pruned > 0 => {
                                log_daemon(
                                    paths,
                                    &format!("pruned {pruned} expired/terminal step-up record(s)"),
                                );
                            }
                            Ok(_) => {}
                            Err(e) => {
                                log_daemon(
                                    paths,
                                    &format!("failed to prune step-up records: {e:#}"),
                                );
                            }
                        }
                    }
                    flush_due_bursts(
                        state,
                        paths,
                        api,
                        &tokens.bot_token,
                        &active_cfg,
                        &bot_user_id,
                        &mut st.context_cache,
                        &mut st.burst_state,
                        &mut st.pending_replies,
                        now,
                    );
                    let idle_brain = moss_core::brain::Brain::open(&brain_home).ok();
                    st.context_cache.tick_idle(
                        api,
                        &tokens.bot_token,
                        idle_brain.as_ref(),
                        &active_cfg.slack.allowed_channel_ids,
                        now,
                    );
                    if !network_offline.load(Ordering::Relaxed) {
                        let _ = st.context_cache.refresh_presence_if_due(
                            api,
                            &tokens.bot_token,
                            idle_brain.as_ref(),
                            active_cfg.slack.owner_user_id.as_deref(),
                            &active_cfg.slack.allowed_user_ids,
                            now,
                        );
                    }
                    if now.saturating_duration_since(last_avatar_sync)
                        >= moss_core::slack::context::USERS_SYNC_INTERVAL
                    {
                        last_avatar_sync = now;
                        spawn_contact_avatar_cache_sync(
                            state,
                            st.context_cache.cached_user_avatars(),
                        );
                    }
                    flush_moss_replies_with_context(
                        paths,
                        api,
                        &tokens.bot_token,
                        &mut st.pending_replies,
                        Some(&st.context_cache),
                        Some(&bot_user_id),
                        Some(&st.latest_dm_inbound_ts),
                    );
                    flush_progress_says(
                        state,
                        paths,
                        api,
                        &tokens.bot_token,
                        &active_cfg,
                        &mut st.owner_dm_cache,
                        &mut st.progress_say_retries,
                    );
                    if st.outbox_backoff.is_due(now) {
                        match flush_outbox(
                            state,
                            paths,
                            api,
                            &tokens.bot_token,
                            &active_cfg,
                            &mut st.owner_dm_cache,
                            &mut st.outbox_progress,
                        ) {
                            OutboxFlow::Continue => st.outbox_backoff.reset(),
                            OutboxFlow::DeferBatch { retry_after_secs } => {
                                st.outbox_backoff
                                    .record_failure(Instant::now(), retry_after_secs);
                            }
                        }
                    }
                    flush_boot_notice(
                        paths,
                        api,
                        &tokens.bot_token,
                        &active_cfg,
                        &mut st.owner_dm_cache,
                        &mut last_boot_notice_try,
                    );
                    flush_restart_sentinel(
                        state,
                        paths,
                        api,
                        &tokens.bot_token,
                        &active_cfg,
                        &mut st.owner_dm_cache,
                        &mut last_sentinel_try,
                        &mut st.last_flushed_sentinel_id,
                    );
                    flush_proactive_notices(
                        state,
                        paths,
                        api,
                        &tokens.bot_token,
                        &active_cfg,
                        &mut st.owner_dm_cache,
                        &mut st.proactive_backoff_until,
                        &mut st.acked_proactive_notices,
                    );
                    sync_asks(
                        state,
                        paths,
                        api,
                        &tokens.bot_token,
                        &active_cfg,
                        &mut st.pushed_asks,
                        &mut st.owner_dm_cache,
                        &mut last_taker_touch,
                        &mut st.asks_backoff,
                    );
                    sync_skill_proposals(
                        state,
                        paths,
                        api,
                        &tokens.bot_token,
                        &active_cfg,
                        &mut st.pushed_skills,
                        &mut st.owner_dm_cache,
                        &mut st.skills_backoff,
                    );
                    sync_evolve_proposals(
                        state,
                        paths,
                        api,
                        &tokens.bot_token,
                        &active_cfg,
                        &mut st.pushed_evolves,
                        &mut st.owner_dm_cache,
                        &mut st.evolve_backoff,
                    );
                    sync_cron_proposals(
                        state,
                        paths,
                        api,
                        &tokens.bot_token,
                        &active_cfg,
                        &mut st.pushed_crons,
                        &mut st.owner_dm_cache,
                        &mut st.cron_backoff,
                    );
                    sync_step_up_requests(
                        state,
                        paths,
                        api,
                        &tokens.bot_token,
                        &active_cfg,
                        &mut st.owner_dm_cache,
                        &mut last_step_up_try,
                    );
                    IdleAction::Continue
                }
            },
        );

        // Socket session ended or disconnected: withdraw Slack's taker heartbeat so hooks
        // do not stall waiting on a disconnected bridge.
        ask::Store::new(state).untake("slack");
        if hello_received {
            backoff = BACKOFF_MIN;
        }
        match exit {
            Ok(SessionExit::Stopped) => {
                if stop.load(Ordering::Relaxed) {
                    // Graceful daemon shutdown / upgrade restart: preserve in-flight
                    // Slack turns on disk so the restarted daemon seamlessly delivers
                    // replies or posts recovery notices instead of silently vanishing.
                    clear_all_burst_indicators(paths, api, &tokens.bot_token, &mut st.burst_state);
                    persist_pending_replies(state, &st.pending_replies);
                    update_bridge_disconnected(state, None);
                    break;
                }
                // Slack was explicitly disabled in config (`IdleAction::Close`): clear
                // all indicators and drop pending state cleanly.
                clear_all_active_indicators(
                    paths,
                    api,
                    &tokens.bot_token,
                    &mut st.burst_state,
                    &mut st.pending_replies,
                );
                persist_pending_replies(state, &st.pending_replies);
                update_bridge_disconnected(state, None);
            }
            Ok(SessionExit::Disconnect(reason)) => {
                let clean = socket::strip_ws_query_strings(&reason);
                log_daemon(paths, &format!("socket disconnect requested: {clean}"));
                moss_core::debug::DebugEvent::builder(
                    moss_core::debug::DebugLevel::Warn,
                    "slack",
                    "socket_disconnect",
                )
                .reason(clean.clone())
                .emit();
                if reason == "link_disabled" {
                    clear_all_active_indicators(
                        paths,
                        api,
                        &tokens.bot_token,
                        &mut st.burst_state,
                        &mut st.pending_replies,
                    );
                    persist_pending_replies(state, &st.pending_replies);
                    update_bridge_error(state, "Socket Mode disabled in Slack app settings");
                    st.fatal_auth_pause = Some(FatalAuthPause::capture(state, Some(&tokens)));
                } else {
                    persist_pending_replies(state, &st.pending_replies);
                    update_bridge_disconnected(state, None);
                    sleep_interruptible(stop, BACKOFF_MIN);
                }
            }
            Ok(SessionExit::WatchdogTimeout) => {
                log_daemon(paths, "socket idle watchdog timed out (120s); reconnecting");
                moss_core::debug::DebugEvent::builder(
                    moss_core::debug::DebugLevel::Warn,
                    "slack",
                    "socket_idle_watchdog_timeout",
                )
                .decision("retry")
                .reason("idle_120s")
                .emit();
                persist_pending_replies(state, &st.pending_replies);
                update_bridge_disconnected(state, None);
                sleep_interruptible(stop, BACKOFF_MIN);
            }
            Ok(SessionExit::Closed(reason)) => {
                // Transient Socket Mode drop: preserve pending_replies across the
                // quick reconnect so in-flight turns still deliver their replies!
                clear_all_burst_indicators(paths, api, &tokens.bot_token, &mut st.burst_state);
                persist_pending_replies(state, &st.pending_replies);
                let clean = socket::strip_ws_query_strings(&reason);
                log_daemon(paths, &format!("socket closed: {clean}"));
                moss_core::debug::DebugEvent::builder(
                    moss_core::debug::DebugLevel::Warn,
                    "slack",
                    "socket_closed",
                )
                .decision("retry")
                .reason(clean.clone())
                .emit();
                update_bridge_error(state, &clean);
                if sleep_backoff_with_network(
                    stop,
                    network_offline,
                    network_recovered_wake,
                    jittered_backoff(backoff),
                ) {
                    backoff = BACKOFF_MIN;
                } else {
                    backoff = socket::next_backoff(backoff);
                }
            }
            Err(err) => {
                network_transport_nudge.store(true, Ordering::Release);
                let clean = socket::strip_ws_query_strings(&err);
                log_daemon(paths, &format!("socket connect error: {clean}"));
                moss_core::debug::DebugEvent::builder(
                    moss_core::debug::DebugLevel::Error,
                    "slack",
                    "socket_connect_error",
                )
                .decision("fail")
                .reason(clean.clone())
                .emit();
                update_bridge_error(state, &clean);
                if sleep_backoff_with_network(
                    stop,
                    network_offline,
                    network_recovered_wake,
                    jittered_backoff(backoff),
                ) {
                    backoff = BACKOFF_MIN;
                } else {
                    backoff = socket::next_backoff(backoff);
                }
            }
        }
    }
    ask::Store::new(state).untake("slack");
}

pub(super) fn touch_bridge_heartbeat(state: &Path) {
    let Some(mut prev) = slack::read_status(state) else {
        return;
    };
    if !prev.connected {
        return;
    }
    prev.daemon_pid = Some(std::process::id());
    prev.updated_at_ms = Some(now_ms());
    let _ = slack::write_status(state, &prev);
}

pub(super) fn update_bridge_disconnected(state: &Path, err: Option<&str>) {
    let Some(mut prev) = slack::read_status(state) else {
        return;
    };
    prev.connected = false;
    prev.daemon_pid = Some(std::process::id());
    prev.updated_at_ms = Some(now_ms());
    prev.last_error = err.map(redact_text);
    let prev = enrich_slack_status(state, prev);
    let _ = slack::write_status(state, &prev);
}

pub(super) fn update_bridge_error(state: &Path, err: &str) {
    update_bridge_disconnected(state, Some(err));
}

pub(super) fn update_bridge_hibernating(state: &Path) {
    let mut prev = slack::read_status(state).unwrap_or(SlackStatus {
        schema: STATUS_SCHEMA,
        ..SlackStatus::default()
    });
    prev.connected = false;
    prev.daemon_pid = Some(std::process::id());
    prev.updated_at_ms = Some(now_ms());
    prev.last_error = Some("network_offline_hibernating".to_string());
    let prev = enrich_slack_status(state, prev);
    let _ = slack::write_status(state, &prev);
}
