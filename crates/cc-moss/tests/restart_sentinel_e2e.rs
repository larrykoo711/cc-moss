//! Isolated end-to-end tests for T3.3 `restart-sentinel` safe self-restart,
//! drained Moss-only restart without killing companion sessions, original-thread
//! Slack receipt delivery, and sentinel cleanup.
//!
//! 100% isolated: temporary `HOME` / `CC_MOSS_STATE_DIR`, unique test-only tmux
//! socket cleaned up in `Drop`, loopback mock HTTP/WS Slack servers, and
//! file-backed `SecretStore`. Zero real Keychain, zero real Slack, zero live tmux.

mod common;

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::{ls_json, World};
use moss_core::daemon::sentinel::{
    self, DebounceDecision, RestartSentinel, SentinelKind, SentinelPhase,
    DEFAULT_DRAIN_TIMEOUT_SECS, SENTINEL_SCHEMA,
};
use moss_core::slack::keychain::{
    self, FileSecretStore, SlackTokens, FORBID_KEYCHAIN_ENV, TEST_SECRETS_FILE_ENV,
};
use moss_core::slot::now_ms;
use serde_json::{json, Value};
use tungstenite::Message;

const BOT_TOKEN: &str = concat!("xox", "b-1234567890-abcdef1234567890");
const APP_TOKEN: &str = concat!("xap", "p-1-A01234567-1234567890-abcdef123456");
const OWNER_ID: &str = "U0123456789";
const BOT_USER_ID: &str = "U0BOT12345";
const DM_CHANNEL_ID: &str = "D0123456789";
const CHAN_ALPHA_ID: &str = "C0123456789";
const ORIGINAL_THREAD_TS: &str = "1733000777.000100";
const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Clone)]
struct RecordedRequest {
    path: String,
    body: String,
}

struct MockSlackHttp {
    base_url: String,
    requests: Arc<Mutex<Vec<RecordedRequest>>>,
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl MockSlackHttp {
    fn start(ws_url: String) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let reqs_bg = Arc::clone(&requests);
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);

        let handle = std::thread::spawn(move || {
            let mut post_seq = 1u64;
            while !stop_bg.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                        let Some(req) = read_http_request(&mut stream) else {
                            continue;
                        };
                        reqs_bg.lock().unwrap().push(req.clone());
                        let resp_body = match req.path.as_str() {
                            "/auth.test" => json!({
                                "ok": true,
                                "team_id": "T01234567",
                                "team": "demo-workspace",
                                "user_id": BOT_USER_ID,
                                "user": "moss",
                                "bot_id": "B01234567"
                            }),
                            "/apps.connections.open" => json!({
                                "ok": true,
                                "url": ws_url
                            }),
                            "/conversations.open" => json!({
                                "ok": true,
                                "channel": { "id": DM_CHANNEL_ID }
                            }),
                            "/users.info" => json!({
                                "ok": true,
                                "user": {
                                    "id": OWNER_ID,
                                    "name": "alice",
                                    "real_name": "Alice Demo",
                                    "profile": {
                                        "display_name": "Alice",
                                        "real_name": "Alice Demo"
                                    }
                                }
                            }),
                            "/users.list" => json!({
                                "ok": true,
                                "members": [],
                                "response_metadata": { "next_cursor": "" }
                            }),
                            "/conversations.list" => json!({
                                "ok": true,
                                "channels": [{
                                    "id": CHAN_ALPHA_ID,
                                    "name": "ops",
                                    "is_channel": true,
                                    "is_private": false,
                                    "is_member": true,
                                    "is_archived": false,
                                    "num_members": 2,
                                    "topic": { "value": "" },
                                    "purpose": { "value": "" }
                                }],
                                "response_metadata": { "next_cursor": "" }
                            }),
                            "/conversations.members" => json!({
                                "ok": true,
                                "members": [BOT_USER_ID, OWNER_ID],
                                "response_metadata": { "next_cursor": "" }
                            }),
                            "/conversations.info" => json!({
                                "ok": true,
                                "channel": {
                                    "id": CHAN_ALPHA_ID,
                                    "name": "ops",
                                    "is_member": true,
                                    "topic": { "value": "" },
                                    "purpose": { "value": "" }
                                }
                            }),
                            "/chat.postMessage" => {
                                let ts = format!("1733000900.{post_seq:06}");
                                post_seq += 1;
                                let parsed: Value =
                                    serde_json::from_str(&req.body).unwrap_or(Value::Null);
                                let ch = parsed
                                    .get("channel")
                                    .and_then(Value::as_str)
                                    .unwrap_or(DM_CHANNEL_ID);
                                json!({
                                    "ok": true,
                                    "channel": ch,
                                    "ts": ts
                                })
                            }
                            _ => json!({"ok": false, "error": "unknown_method"}),
                        };

                        let body_str = resp_body.to_string();
                        let raw_resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            body_str.len(),
                            body_str
                        );
                        let _ = stream.write_all(raw_resp.as_bytes());
                        let _ = stream.flush();
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(15));
                    }
                    Err(_) => break,
                }
            }
        });

        Self {
            base_url: format!("http://{addr}"),
            requests,
            stop,
            handle: Some(handle),
        }
    }

    fn snapshot(&self) -> Vec<RecordedRequest> {
        self.requests.lock().unwrap().clone()
    }
}

impl Drop for MockSlackHttp {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn read_http_request(stream: &mut std::net::TcpStream) -> Option<RecordedRequest> {
    let mut raw = Vec::new();
    let mut chunk = [0u8; 4096];
    let header_end = loop {
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 {
            return None;
        }
        raw.extend_from_slice(&chunk[..n]);
        if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos + 4;
        }
    };
    let head = String::from_utf8_lossy(&raw[..header_end]).into_owned();
    let req_line = head.lines().next()?;
    let path = req_line.split_whitespace().nth(1)?.to_string();
    let mut content_len: usize = 0;
    for line in head.lines().skip(1) {
        if let Some((k, v)) = line.split_once(':') {
            if k.eq_ignore_ascii_case("content-length") {
                content_len = v.trim().parse().unwrap_or(0);
            }
        }
    }
    while raw.len() < header_end + content_len {
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 {
            break;
        }
        raw.extend_from_slice(&chunk[..n]);
    }
    let body = String::from_utf8_lossy(&raw[header_end..raw.len().min(header_end + content_len)])
        .into_owned();
    Some(RecordedRequest { path, body })
}

struct DaemonGuard(Child);

impl Drop for DaemonGuard {
    fn drop(&mut self) {
        unsafe {
            libc::kill(self.0.id() as libc::pid_t, libc::SIGTERM);
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if let Ok(Some(_)) = self.0.try_wait() {
                return;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn wait_until<T>(what: &str, timeout: Duration, mut f: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(v) = f() {
            return v;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(40));
    }
}

struct SlackEnv {
    dir: tempfile::TempDir,
}

impl SlackEnv {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
        }
    }

    fn home(&self) -> PathBuf {
        self.dir.path().join("home")
    }

    fn state(&self) -> PathBuf {
        self.dir.path().join("state")
    }

    fn config(&self) -> PathBuf {
        self.dir.path().join("config/cc-moss/config.toml")
    }

    fn secrets_file(&self) -> PathBuf {
        self.dir.path().join("secrets.json")
    }

    fn cmd(&self, api_base: &str) -> Command {
        let mut c = common::bin();
        c.env("HOME", self.home())
            .env("CC_MOSS_STATE_DIR", self.state())
            .env("CC_MOSS_CONFIG", self.config())
            .env(TEST_SECRETS_FILE_ENV, self.secrets_file())
            .env(FORBID_KEYCHAIN_ENV, "1")
            .env(moss_core::slack::api::TEST_API_BASE_ENV, api_base);
        c
    }
}

#[test]
fn sentinel_delivers_receipt_to_original_thread_and_clears_file() {
    common::debug_only();

    let ws_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let ws_addr = ws_listener.local_addr().unwrap();
    let ws_url = format!("ws://{ws_addr}");

    let mock_http = MockSlackHttp::start(ws_url);
    let env = SlackEnv::new();

    std::fs::create_dir_all(env.config().parent().unwrap()).unwrap();
    std::fs::write(
        env.config(),
        format!(
            "[moss]\nenabled = false\n\n[slack]\nenabled = true\nowner_user_id = \"{OWNER_ID}\"\nallow_dm = true\nallowed_channel_ids = [\"{CHAN_ALPHA_ID}\"]\n"
        ),
    )
    .unwrap();

    let store = FileSecretStore::new(env.secrets_file());
    keychain::save_tokens(
        &store,
        &SlackTokens {
            bot_token: BOT_TOKEN.into(),
            app_token: APP_TOKEN.into(),
        },
    )
    .unwrap();

    // Seed a completed (`Restarted`) sentinel targeting the original Slack thread.
    let s = RestartSentinel {
        schema: SENTINEL_SCHEMA,
        id: sentinel::new_id(),
        kind: SentinelKind::Upgrade,
        channel_id: Some(CHAN_ALPHA_ID.into()),
        thread_ts: Some(ORIGINAL_THREAD_TS.into()),
        reason: "apply release update".into(),
        from_version: "0.3.16".into(),
        requested_at_ms: now_ms(),
        drain_timeout_secs: DEFAULT_DRAIN_TIMEOUT_SECS,
        phase: SentinelPhase::Restarted,
    };
    sentinel::write_sentinel(&env.state(), &s).unwrap();
    assert!(sentinel::sentinel_path(&env.state()).exists());

    let ws_stop = Arc::new(AtomicBool::new(false));
    let ws_stop_bg = Arc::clone(&ws_stop);
    let ws_thread = std::thread::spawn(move || {
        let (stream, _) = ws_listener.accept().unwrap();
        let mut ws = tungstenite::accept(stream).unwrap();
        ws.send(Message::Text(
            r#"{"type":"hello","num_connections":1}"#.into(),
        ))
        .unwrap();
        while !ws_stop_bg.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(40));
        }
        let _ = ws.close(None);
    });

    let child = env
        .cmd(&mock_http.base_url)
        .args(["daemon", "run"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn cc-moss daemon run");
    let _daemon = DaemonGuard(child);

    // 1. Receipt lands on the exact original (channel, thread_ts) with version transition.
    let receipt_body = wait_until(
        "restart sentinel Slack receipt",
        Duration::from_secs(12),
        || {
            mock_http.snapshot().into_iter().find_map(|r| {
                if r.path != "/chat.postMessage" {
                    return None;
                }
                let v: Value = serde_json::from_str(&r.body).ok()?;
                if v["channel"] == CHAN_ALPHA_ID && v["thread_ts"] == ORIGINAL_THREAD_TS {
                    Some(v)
                } else {
                    None
                }
            })
        },
    );
    let text = receipt_body["text"].as_str().unwrap_or_default();
    assert!(
        text.contains(CURRENT_VERSION),
        "receipt must include current version ({CURRENT_VERSION}): {text}"
    );
    assert!(
        !text.contains("Reason:") && !text.contains("Status:"),
        "receipt must use warm colleague copy rather than raw telemetry: {text}"
    );

    // 2. Sentinel file is deleted immediately after successful delivery.
    wait_until(
        "restart-sentinel.json deletion",
        Duration::from_secs(5),
        || (!sentinel::sentinel_path(&env.state()).exists()).then_some(()),
    );

    // 3. Subsequent idle ticks must NEVER post duplicate receipts.
    std::thread::sleep(Duration::from_millis(600));
    let total_posts = mock_http
        .snapshot()
        .into_iter()
        .filter(|r| r.path == "/chat.postMessage")
        .count();
    assert_eq!(
        total_posts, 1,
        "restart sentinel receipt must be delivered exactly once"
    );

    ws_stop.store(true, Ordering::Relaxed);
    drop(_daemon);
    let _ = ws_thread.join();
}

fn moss_cmd(w: &World) -> Command {
    let mut cmd = w.cc_moss();
    cmd.env("CC_MOSS_MOSS_SOCKET", &w.socket)
        .env("CC_MOSS_MOSS_CHECK_MS", "200")
        .env("CC_MOSS_MOSS_STEPS_MS", "300,600")
        .env("CC_MOSS_DAEMON_HEARTBEAT_MS", "500")
        .env("CC_MOSS_SENTINEL_DRAIN_MS", "250");
    cmd
}

fn running_moss(w: &World, not: Option<&str>) -> Option<Value> {
    ls_json(&w.state(), false)["sessions"]
        .as_array()?
        .iter()
        .find(|s| {
            s["role"] == "moss"
                && s["status"] == "running"
                && not.is_none_or(|old| s["session_id"] != old)
        })
        .cloned()
}

fn moss_status(w: &World) -> Value {
    let out = moss_cmd(w)
        .args(["moss", "status", "--json"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    serde_json::from_slice(&out.stdout).expect("moss status --json")
}

fn has_tmux_session(socket: &str, name: &str) -> bool {
    let target = format!("={name}");
    Command::new("tmux")
        .args([
            "-L",
            socket,
            "-f",
            "/dev/null",
            "has-session",
            "-t",
            &target,
        ])
        .output()
        .is_ok_and(|o| o.status.success())
}

fn session_pane_pid(socket: &str, name: &str) -> Option<i32> {
    let target = format!("={name}");
    let out = Command::new("tmux")
        .args([
            "-L",
            socket,
            "-f",
            "/dev/null",
            "list-panes",
            "-t",
            &target,
            "-F",
            "#{pane_pid}",
        ])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .next()?
        .trim()
        .parse::<i32>()
        .ok()
}

#[test]
fn sentinel_drain_restarts_only_moss_without_killing_companion_sessions() {
    common::debug_only();

    let w = World::new("sentinel-drain");

    // Start the real daemon against the isolated tmux socket & state dir.
    let child = moss_cmd(&w)
        .args(["daemon", "run"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn cc-moss daemon run");
    let _daemon = DaemonGuard(child);

    // Wait for initial Moss to boot and register.
    let first_moss = wait_until("initial Moss to come up", Duration::from_secs(30), || {
        running_moss(&w, None)
    });
    let old_sid = first_moss["session_id"].as_str().unwrap().to_string();
    wait_until(
        "initial Moss status recorded",
        Duration::from_secs(15),
        || (moss_status(&w)["session_id"] == old_sid.as_str()).then_some(()),
    );

    // Create a dummy companion user session (NOT tagged `@cc-moss-role=moss`)
    // on the same isolated test tmux server alongside Moss.
    let companion = "companion-work";
    let mk = Command::new("tmux")
        .args([
            "-L",
            &w.socket,
            "-f",
            "/dev/null",
            "new-session",
            "-d",
            "-s",
            companion,
            "sleep",
            "60",
        ])
        .output()
        .expect("spawn companion tmux session");
    assert!(
        mk.status.success(),
        "failed to spawn companion session: {mk:?}"
    );
    assert!(has_tmux_session(&w.socket, companion));
    let companion_pid =
        session_pane_pid(&w.socket, companion).expect("companion session must have a pane pid");

    // Write a Pending restart sentinel (same atomic format as `moss restart --handoff`).
    let pending = RestartSentinel {
        schema: SENTINEL_SCHEMA,
        id: sentinel::new_id(),
        kind: SentinelKind::MossRestart,
        channel_id: Some(CHAN_ALPHA_ID.into()),
        thread_ts: Some(ORIGINAL_THREAD_TS.into()),
        reason: "safe moss-only drain restart".into(),
        from_version: CURRENT_VERSION.into(),
        requested_at_ms: now_ms(),
        drain_timeout_secs: DEFAULT_DRAIN_TIMEOUT_SECS,
        phase: SentinelPhase::Pending,
    };
    sentinel::write_sentinel(&w.state(), &pending).unwrap();

    // Wait for daemon Looker::tick to drain, restart Moss, and mark sentinel Restarted.
    let completed = wait_until(
        "sentinel phase to reach Restarted",
        Duration::from_secs(30),
        || {
            sentinel::read_sentinel(&w.state())
                .ok()
                .flatten()
                .filter(|s| s.phase == SentinelPhase::Restarted)
        },
    );
    assert_eq!(completed.id, pending.id);

    // Confirm a brand-new Moss session replaced the old one.
    let restarted_moss = wait_until(
        "fresh Moss after sentinel restart",
        Duration::from_secs(30),
        || running_moss(&w, Some(&old_sid)),
    );
    let new_sid = restarted_moss["session_id"].as_str().unwrap();
    assert_ne!(new_sid, old_sid);

    // Confirm debounce timestamp was recorded.
    assert!(
        matches!(
            sentinel::check_debounce(&w.state(), now_ms()).unwrap(),
            DebounceDecision::Cooldown { .. }
        ),
        "completed sentinel restart must record a debounce timestamp"
    );

    // CRITICAL: companion non-Moss session and its process MUST remain 100% alive!
    assert!(
        has_tmux_session(&w.socket, companion),
        "sentinel Moss restart must NEVER kill companion non-Moss tmux sessions"
    );
    assert_eq!(
        session_pane_pid(&w.socket, companion),
        Some(companion_pid),
        "companion session pane PID changed or disappeared during Moss restart"
    );
    let pid_alive = unsafe { libc::kill(companion_pid, 0) } == 0;
    assert!(
        pid_alive,
        "companion session process (pid {companion_pid}) was killed during Moss restart"
    );

    // Verify daemon log captured the drain + completion transition.
    let daemon_log =
        std::fs::read_to_string(w.state().join("daemon/daemon.log")).unwrap_or_default();
    assert!(
        daemon_log.contains("moss: sentinel restart requested; draining in-flight turn"),
        "{daemon_log}"
    );
    assert!(
        daemon_log.contains("moss: sentinel restart complete; ready for Slack receipt"),
        "{daemon_log}"
    );

    // Daemon drops before World (World::drop cleans up the isolated tmux server).
    drop(_daemon);
}

#[test]
fn cli_restart_handoff_and_update_schedule_write_sentinels_and_enforce_debounce() {
    let env = SlackEnv::new();
    std::fs::create_dir_all(env.home()).unwrap();
    std::fs::create_dir_all(env.state()).unwrap();
    std::fs::create_dir_all(env.config().parent().unwrap()).unwrap();
    std::fs::write(env.config(), "[moss]\nenabled = false\n").unwrap();

    let base_cmd = || {
        let mut c = common::bin();
        c.env("HOME", env.home())
            .env("CC_MOSS_STATE_DIR", env.state())
            .env("CC_MOSS_CONFIG", env.config())
            .env(FORBID_KEYCHAIN_ENV, "1")
            .env_remove("CC_MOSS_ROLE")
            .env_remove("CC_MOSS_BRAIN_SCOPE");
        c
    };

    // 1. `cc-moss moss restart --handoff` writes a Pending MossRestart sentinel.
    let handoff = base_cmd()
        .args([
            "moss",
            "restart",
            "--handoff",
            "--channel",
            CHAN_ALPHA_ID,
            "--thread",
            ORIGINAL_THREAD_TS,
            "--reason",
            "config reload",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        handoff.status.success(),
        "moss restart --handoff failed: {}",
        String::from_utf8_lossy(&handoff.stderr)
    );
    let handoff_json: Value = serde_json::from_slice(&handoff.stdout).unwrap();
    assert_eq!(handoff_json["kind"], "moss_restart");
    assert_eq!(handoff_json["phase"], "pending");
    assert_eq!(handoff_json["channel_id"], CHAN_ALPHA_ID);
    assert_eq!(handoff_json["thread_ts"], ORIGINAL_THREAD_TS);
    let saved_restart = sentinel::read_sentinel(&env.state())
        .unwrap()
        .expect("restart sentinel must be written");
    assert_eq!(saved_restart.kind, SentinelKind::MossRestart);
    assert_eq!(saved_restart.phase, SentinelPhase::Pending);
    assert_eq!(saved_restart.reason, "config reload");

    // 2. `cc-moss update --schedule --json` writes a Pending Upgrade sentinel.
    sentinel::clear_sentinel(&env.state()).unwrap();
    let sched = base_cmd()
        .args(["update", "--schedule", "--reason", "apply patch", "--json"])
        .output()
        .unwrap();
    assert!(
        sched.status.success(),
        "update --schedule failed: {}",
        String::from_utf8_lossy(&sched.stderr)
    );
    let sched_json: Value = serde_json::from_slice(&sched.stdout).unwrap();
    assert_eq!(sched_json["kind"], "upgrade");
    assert_eq!(sched_json["phase"], "pending");
    let saved_upgrade = sentinel::read_sentinel(&env.state())
        .unwrap()
        .expect("upgrade sentinel must be written");
    assert_eq!(saved_upgrade.kind, SentinelKind::Upgrade);
    assert_eq!(saved_upgrade.phase, SentinelPhase::Pending);
    assert_eq!(saved_upgrade.reason, "apply patch");

    // 3. Debounce cooldown blocks both CLI commands immediately after a recorded attempt.
    sentinel::record_restart_attempt(&env.state(), now_ms()).unwrap();
    let cd_restart = base_cmd()
        .args(["moss", "restart", "--handoff", "--json"])
        .output()
        .unwrap();
    assert!(
        !cd_restart.status.success(),
        "moss restart --handoff must fail during debounce cooldown"
    );
    let cd_update = base_cmd()
        .args(["update", "--schedule", "--json"])
        .output()
        .unwrap();
    assert!(
        !cd_update.status.success(),
        "update --schedule must fail during debounce cooldown"
    );

    // 4. Plane B channel worker cwd is refused on handoff/schedule AND bare moss/update commands
    //    even with env vars removed.
    let worker_cwd = env.state().join("moss/workers").join(CHAN_ALPHA_ID);
    std::fs::create_dir_all(&worker_cwd).unwrap();
    for args in [
        &["moss", "restart", "--handoff"][..],
        &["moss", "restart"][..],
        &["moss", "start"][..],
        &["moss", "stop"][..],
        &["update", "--schedule"][..],
        &["update", "--check"][..],
        &["update"][..],
    ] {
        let out = base_cmd()
            .current_dir(&worker_cwd)
            .args(args)
            .output()
            .unwrap();
        assert!(
            !out.status.success(),
            "Plane B worker cwd must be blocked from `{args:?}` (stdout: {}, stderr: {})",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }
    // Also verify `CC_MOSS_ROLE=moss-worker` blocks bare `moss restart` and `update --check`.
    for args in [&["moss", "restart"][..], &["update", "--check"][..]] {
        let out = base_cmd()
            .env("CC_MOSS_ROLE", "moss-worker")
            .args(args)
            .output()
            .unwrap();
        assert!(
            !out.status.success(),
            "CC_MOSS_ROLE=moss-worker must be blocked from `{args:?}`"
        );
    }
}
