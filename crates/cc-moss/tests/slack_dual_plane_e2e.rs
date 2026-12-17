//! End-to-end tests for T1.1 (Dual-Plane Session Routing & Channel Worker Isolation):
//! - Plane A (`OwnerMain`: `<state>/moss/`) vs Plane B (`ChannelWorker`: `<state>/moss/workers/<cid>/`)
//! - Physical absence of `USER.md`, `journal/`, `decisions/`, `contacts/`, `memory/` in worker homes
//! - OS-level `CC_MOSS_BRAIN_SCOPE` ceiling blocking `--scope owner` across recall/contact/kb
//! - Active-thread continuation without re-`@mention` and `!stop` thread deactivation
//! - Owner-only enforcement on `!approve` / `!deny` thread commands
//!
//! 100% isolated: temporary `HOME` / `CC_MOSS_STATE_DIR` / `CC_MOSS_CONFIG`, local loopback
//! HTTP/WebSocket mocks, `FileSecretStore`, `[moss] enabled = false` (zero live tmux/Keychain).

mod common;

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Output, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use moss_core::ask::{self, Behavior, By, NewAsk};
use moss_core::moss::{self, chat, home, inbox};
use moss_core::slack::keychain::{
    self, FileSecretStore, SlackTokens, FORBID_KEYCHAIN_ENV, TEST_SECRETS_FILE_ENV,
};
use moss_core::slot::{now_ms, rfc3339};
use serde_json::{json, Value};
use tungstenite::Message;

const BOT_TOKEN: &str = concat!("xox", "b-1234567890-abcdef1234567890");
const APP_TOKEN: &str = concat!("xap", "p-1-A01234567-1234567890-abcdef123456");
const TEAM_ID: &str = "T0123456789";
const BOT_USER_ID: &str = "U0BOT12345";
const OWNER_ID: &str = "U0123456789";
const PEER_ID: &str = "U0222222222";
const STRANGER_ID: &str = "U0888888888";
const OWNER_DM_ID: &str = "D0123456789";
const PEER_DM_ID: &str = "D0222222222";
const CHAN_ONE_ID: &str = "C0123456789";
const CHAN_TWO_ID: &str = "C0999999999";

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
                                "team_id": TEAM_ID,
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
                                "channel": { "id": OWNER_DM_ID }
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
                                "response_metadata": {"next_cursor": ""}
                            }),
                            "/conversations.list" => json!({
                                "ok": true,
                                "channels": [{
                                    "id": CHAN_ONE_ID,
                                    "name": "ops-one",
                                    "is_private": false,
                                    "is_member": true,
                                    "num_members": 4,
                                    "topic": {"value": "Ops One"},
                                    "purpose": {"value": "Ops One"}
                                }],
                                "response_metadata": {"next_cursor": ""}
                            }),
                            "/conversations.info" => {
                                if req.body.contains(CHAN_ONE_ID) {
                                    json!({
                                        "ok": true,
                                        "channel": {
                                            "id": CHAN_ONE_ID,
                                            "name": "ops-one",
                                            "is_private": false,
                                            "is_member": true,
                                            "num_members": 4,
                                            "topic": {"value": "Ops One"},
                                            "purpose": {"value": "Ops One"}
                                        }
                                    })
                                } else {
                                    json!({"ok": false, "error": "channel_not_found"})
                                }
                            }
                            "/conversations.members" => {
                                if req.body.contains(CHAN_ONE_ID) {
                                    json!({
                                        "ok": true,
                                        "members": [BOT_USER_ID, OWNER_ID, PEER_ID, STRANGER_ID],
                                        "response_metadata": {"next_cursor": ""}
                                    })
                                } else {
                                    json!({
                                        "ok": true,
                                        "members": [BOT_USER_ID],
                                        "response_metadata": {"next_cursor": ""}
                                    })
                                }
                            }
                            "/conversations.replies" => json!({
                                "ok": true,
                                "messages": []
                            }),
                            "/reactions.add"
                            | "/reactions.remove"
                            | "/assistant.threads.setStatus" => json!({"ok": true}),
                            "/chat.postMessage" => {
                                let ts = format!("1733000000.{post_seq:06}");
                                post_seq += 1;
                                let parsed: Value =
                                    serde_json::from_str(&req.body).unwrap_or(Value::Null);
                                let ch = parsed
                                    .get("channel")
                                    .and_then(Value::as_str)
                                    .unwrap_or(OWNER_DM_ID);
                                json!({
                                    "ok": true,
                                    "channel": ch,
                                    "ts": ts
                                })
                            }
                            "/chat.update" | "/views.open" => json!({"ok": true}),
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

struct IsolatedDualEnv {
    dir: tempfile::TempDir,
}

impl IsolatedDualEnv {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("home")).unwrap();
        std::fs::create_dir_all(dir.path().join("state")).unwrap();
        std::fs::create_dir_all(dir.path().join("config/cc-moss")).unwrap();
        Self { dir }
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

    fn cmd(&self, api_base: Option<&str>) -> std::process::Command {
        let mut c = common::bin();
        c.env("HOME", self.home())
            .env("CC_MOSS_STATE_DIR", self.state())
            .env("CC_MOSS_CONFIG", self.config())
            .env(TEST_SECRETS_FILE_ENV, self.secrets_file())
            .env(FORBID_KEYCHAIN_ENV, "1");
        if let Some(base) = api_base {
            c.env(moss_core::slack::api::TEST_API_BASE_ENV, base);
        }
        c
    }

    fn run_ok(&self, args: &[&str]) -> String {
        let out = self.cmd(None).args(args).output().unwrap();
        assert!(
            out.status.success(),
            "command `cc-moss {}` failed:\n{}",
            args.join(" "),
            text_of(&out)
        );
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    fn run_json(&self, args: &[&str]) -> Value {
        let stdout = self.run_ok(args);
        serde_json::from_str(&stdout).unwrap()
    }

    fn seed_channel_rbac(&self) {
        let moss_home = moss::home_dir(&self.state());
        moss_core::brain::channels::upsert_channel_roles(
            &moss_home,
            CHAN_ONE_ID,
            &[PEER_ID.to_string()],
            &[],
            Some(OWNER_ID),
        )
        .unwrap();
    }

    fn write_steward_slack_config(&self) {
        std::fs::write(
            self.config(),
            format!(
                "[moss]\nenabled = false\nmode = \"steward\"\n\n\
                 [slack]\nenabled = true\nowner_user_id = \"{OWNER_ID}\"\n\
                 allow_dm = true\nallowed_user_ids = []\n\
                 allowed_channel_ids = [\"{CHAN_ONE_ID}\"]\n\
                 forward_ask = false\n"
            ),
        )
        .unwrap();
        let store = FileSecretStore::new(self.secrets_file());
        keychain::save_tokens(
            &store,
            &SlackTokens {
                bot_token: BOT_TOKEN.into(),
                app_token: APP_TOKEN.into(),
            },
        )
        .unwrap();
        self.seed_channel_rbac();
    }
}

struct DaemonGuard {
    child: std::process::Child,
    ws_stop: Arc<AtomicBool>,
    ws_thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for DaemonGuard {
    fn drop(&mut self) {
        self.ws_stop.store(true, Ordering::Relaxed);
        unsafe {
            libc::kill(self.child.id() as libc::pid_t, libc::SIGTERM);
        }
        let _ = self.child.wait();
        if let Some(h) = self.ws_thread.take() {
            let _ = h.join();
        }
    }
}

fn spawn_bridge_daemon(
    env: &IsolatedDualEnv,
) -> (
    MockSlackHttp,
    std::sync::mpsc::Sender<String>,
    Arc<Mutex<Vec<String>>>,
    DaemonGuard,
) {
    let ws_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let _ = ws_listener.set_nonblocking(true);
    let ws_addr = ws_listener.local_addr().unwrap();
    let ws_url = format!("ws://{ws_addr}");
    let mock_http = MockSlackHttp::start(ws_url);

    let (tx_ws, rx_ws) = std::sync::mpsc::channel::<String>();
    let acks = Arc::new(Mutex::new(Vec::<String>::new()));
    let acks_bg = Arc::clone(&acks);
    let connected = Arc::new(AtomicBool::new(false));
    let connected_bg = Arc::clone(&connected);
    let ws_stop = Arc::new(AtomicBool::new(false));
    let ws_stop_bg = Arc::clone(&ws_stop);

    let ws_thread = std::thread::spawn(move || {
        let stream = loop {
            if ws_stop_bg.load(Ordering::Relaxed) {
                return;
            }
            match ws_listener.accept() {
                Ok((s, _)) => break s,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(15));
                }
                Err(_) => return,
            }
        };
        let _ = stream.set_nonblocking(false);
        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
        let Ok(mut ws) = tungstenite::accept(stream) else {
            return;
        };
        connected_bg.store(true, Ordering::Relaxed);
        let _ = ws.send(Message::Text(
            r#"{"type":"hello","num_connections":1}"#.into(),
        ));
        while !ws_stop_bg.load(Ordering::Relaxed) {
            match rx_ws.recv_timeout(Duration::from_millis(50)) {
                Ok(frame) => {
                    if ws.send(Message::Text(frame)).is_err() {
                        break;
                    }
                    if let Ok(Message::Text(ack)) = ws.read() {
                        acks_bg.lock().unwrap().push(ack);
                    }
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        let _ = ws.close(None);
    });

    let child = env
        .cmd(Some(&mock_http.base_url))
        .args(["daemon", "run"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();

    wait_until(Duration::from_secs(10), || {
        connected.load(Ordering::Relaxed).then_some(())
    });

    (
        mock_http,
        tx_ws,
        acks,
        DaemonGuard {
            child,
            ws_stop,
            ws_thread: Some(ws_thread),
        },
    )
}

fn text_of(o: &Output) -> String {
    format!(
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

fn wait_until<T>(timeout: Duration, mut f: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(v) = f() {
            return v;
        }
        assert!(Instant::now() < deadline, "timed out waiting for condition");
        std::thread::sleep(Duration::from_millis(40));
    }
}

// ===========================================================================
// Mutation Red-Signal 1: Owner DM vs Channel / Non-Owner DM Physical Isolation
// ===========================================================================

#[test]
fn owner_dm_and_channel_are_physically_isolated() {
    common::debug_only();
    let env = IsolatedDualEnv::new();
    env.write_steward_slack_config();

    // Seed OwnerMain `<state>/moss/` with public persona + Owner-private assets.
    let main_home = moss::home_dir(&env.state());
    std::fs::create_dir_all(main_home.join("journal")).unwrap();
    std::fs::create_dir_all(main_home.join("decisions")).unwrap();
    std::fs::create_dir_all(main_home.join("contacts")).unwrap();
    std::fs::create_dir_all(main_home.join("memory")).unwrap();
    std::fs::write(main_home.join("IDENTITY.md"), "Public Moss Identity\n").unwrap();
    std::fs::write(main_home.join("SOUL.md"), "Public Moss Soul\n").unwrap();
    std::fs::write(
        main_home.join("USER.md"),
        "OWNER PRIVATE SECRET DO NOT COPY\n",
    )
    .unwrap();
    std::fs::write(
        main_home.join("journal/2026-12-01.md"),
        "Owner private journal\n",
    )
    .unwrap();

    let (mock_http, tx_ws, _acks, _guard) = spawn_bridge_daemon(&env);

    // 1. Send channel @mention from peer AND from Owner in CHAN_ONE_ID.
    tx_ws
        .send(
            json!({
                "type": "events_api",
                "envelope_id": "env-ch-peer",
                "payload": {
                    "team_id": TEAM_ID,
                    "event": {
                        "type": "app_mention",
                        "channel": CHAN_ONE_ID,
                        "channel_type": "channel",
                        "user": PEER_ID,
                        "ts": "1733001001.000100",
                        "text": format!("<@{BOT_USER_ID}> release status?")
                    }
                }
            })
            .to_string(),
        )
        .unwrap();

    tx_ws
        .send(
            json!({
                "type": "events_api",
                "envelope_id": "env-ch-owner",
                "payload": {
                    "team_id": TEAM_ID,
                    "event": {
                        "type": "app_mention",
                        "channel": CHAN_ONE_ID,
                        "channel_type": "channel",
                        "user": OWNER_ID,
                        "ts": "1733001002.000100",
                        "text": format!("<@{BOT_USER_ID}> owner asking in shared channel")
                    }
                }
            })
            .to_string(),
        )
        .unwrap();

    // 2. Send non-owner allowed user DM (must be politely deflected, NEVER spawn a DM worker or enter OwnerMain!).
    tx_ws
        .send(
            json!({
                "type": "events_api",
                "envelope_id": "env-peer-dm",
                "payload": {
                    "team_id": TEAM_ID,
                    "event": {
                        "type": "message",
                        "channel": PEER_DM_ID,
                        "channel_type": "im",
                        "user": PEER_ID,
                        "ts": "1733001003.000100",
                        "text": "peer dm question"
                    }
                }
            })
            .to_string(),
        )
        .unwrap();

    let chan_worker = home::worker_home_dir(&env.state(), CHAN_ONE_ID).unwrap();
    let peer_dm_worker = home::worker_home_dir(&env.state(), PEER_DM_ID).unwrap();

    let chan_msg_id = wait_until(Duration::from_secs(10), || {
        let msgs = inbox::waiting(&chan_worker);
        if msgs.len() < 2 {
            return None;
        }
        msgs.into_iter()
            .filter_map(|(_, m)| m)
            .find(|m| m.text.contains("release status?"))
            .map(|m| m.id)
    });

    // Non-owner DM receives polite deflection reply in PEER_DM_ID and Owner receives notice in OWNER_DM_ID.
    wait_until(Duration::from_secs(10), || {
        let reqs = mock_http.snapshot();
        let deflected = reqs
            .iter()
            .any(|r| r.path == "/chat.postMessage" && r.body.contains(PEER_DM_ID));
        let owner_notified = reqs.iter().any(|r| {
            r.path == "/chat.postMessage"
                && r.body.contains(OWNER_DM_ID)
                && r.body.contains(PEER_ID)
        });
        (deflected && owner_notified).then_some(())
    });
    assert!(
        !peer_dm_worker.exists(),
        "non-owner DM must NEVER create a Plane B DM worker directory"
    );

    // CRITICAL: OwnerMain `<state>/moss/inbox/` MUST STILL BE COMPLETELY EMPTY!
    assert_eq!(
        inbox::count(&main_home),
        0,
        "channel mentions and non-owner DMs MUST NEVER enter OwnerMain <state>/moss/inbox/"
    );

    // CRITICAL: Worker home physically omits USER.md, journal/, decisions/, contacts/, memory/.
    assert!(!chan_worker.join("USER.md").exists());
    for forbidden in ["journal", "decisions", "contacts", "memory"] {
        assert!(
            !chan_worker.join(forbidden).exists(),
            "channel worker home must physically lack `{forbidden}`"
        );
    }
    assert!(chan_worker.join("SECURITY.md").is_file());
    assert_eq!(
        std::fs::read_to_string(chan_worker.join("IDENTITY.md")).unwrap(),
        "Public Moss Identity\n"
    );
    assert_eq!(
        std::fs::read_to_string(chan_worker.join("SOUL.md")).unwrap(),
        "Public Moss Soul\n"
    );
    let claude_md = std::fs::read_to_string(chan_worker.join("CLAUDE.md")).unwrap();
    assert!(claude_md.contains(&format!("--scope channel:{CHAN_ONE_ID}")));
    let settings = std::fs::read_to_string(chan_worker.join(".claude/settings.json")).unwrap();
    assert!(settings.contains(&format!("workers/{CHAN_ONE_ID}")));

    // 3. Send Owner DM -> MUST enter OwnerMain `<state>/moss/inbox/`.
    tx_ws
        .send(
            json!({
                "type": "events_api",
                "envelope_id": "env-owner-dm",
                "payload": {
                    "team_id": TEAM_ID,
                    "event": {
                        "type": "message",
                        "channel": OWNER_DM_ID,
                        "channel_type": "im",
                        "user": OWNER_ID,
                        "ts": "1733001004.000100",
                        "text": "owner private question"
                    }
                }
            })
            .to_string(),
        )
        .unwrap();

    let owner_msg_id = wait_until(Duration::from_secs(10), || {
        inbox::waiting(&main_home)
            .into_iter()
            .filter_map(|(_, m)| m)
            .find(|m| m.from == chat::FROM_SLACK_OWNER && m.text.contains("owner private question"))
            .map(|m| m.id)
    });
    assert_eq!(inbox::count(&main_home), 1);

    // 4. Replies written to each plane's isolated `chat.jsonl` post back to their respective Slack threads!
    chat::append(
        &chan_worker,
        &chat::Line {
            reply_to: Some(chan_msg_id),
            ..chat::Line::message(
                &inbox::new_id(now_ms()),
                &rfc3339(now_ms()),
                chat::FROM_MOSS,
                "Release v1.2 is green.",
            )
        },
    )
    .unwrap();
    chat::append(
        &main_home,
        &chat::Line {
            reply_to: Some(owner_msg_id),
            ..chat::Line::message(
                &inbox::new_id(now_ms()),
                &rfc3339(now_ms()),
                chat::FROM_MOSS,
                "Your private notes are ready.",
            )
        },
    )
    .unwrap();

    wait_until(Duration::from_secs(10), || {
        let reqs = mock_http.snapshot();
        let got_chan = reqs.iter().any(|r| {
            r.path == "/chat.postMessage"
                && r.body.contains("Release v1.2 is green.")
                && r.body.contains(CHAN_ONE_ID)
                && r.body.contains("1733001001.000100")
        });
        let got_owner = reqs.iter().any(|r| {
            r.path == "/chat.postMessage"
                && r.body.contains("Your private notes are ready.")
                && r.body.contains(OWNER_DM_ID)
                && serde_json::from_str::<Value>(&r.body)
                    .ok()
                    .and_then(|v| v.get("thread_ts").cloned())
                    .is_none_or(|t| t.is_null())
        });
        (got_chan && got_owner).then_some(())
    });

    drop(tx_ws);
}

// ===========================================================================
// Mutation Red-Signal 3: CC_MOSS_BRAIN_SCOPE Immutable Env Ceiling
// ===========================================================================

#[test]
fn channel_worker_env_ceiling_blocks_owner_scope() {
    let env = IsolatedDualEnv::new();
    env.run_json(&["moss", "brain", "init", "--json"]);

    let main_home = moss::home_dir(&env.state());
    std::fs::write(main_home.join("USER.md"), "Private note SECRETCEIL999\n").unwrap();
    env.run_ok(&[
        "moss",
        "brain",
        "kb",
        "add",
        "owner-secret-kb",
        "--title",
        "Owner Secret KB",
        "--scope",
        "owner-private",
        "--body",
        "Confidential SECRETCEIL999",
    ]);
    env.run_ok(&[
        "moss",
        "brain",
        "kb",
        "add",
        "shared-handbook",
        "--title",
        "Shared Handbook",
        "--scope",
        "shared",
        "--body",
        "Team guide SHAREDCEIL111",
    ]);
    env.run_ok(&[
        "moss",
        "brain",
        "record",
        "--kind",
        "thread",
        "--channel",
        CHAN_ONE_ID,
        "--thread-ts",
        "1733002000.000100",
        "--author",
        PEER_ID,
        "--body",
        "Channel one discussion CHANONECEIL222",
    ]);
    env.run_ok(&[
        "moss",
        "brain",
        "record",
        "--kind",
        "thread",
        "--channel",
        CHAN_TWO_ID,
        "--thread-ts",
        "1733002001.000100",
        "--author",
        PEER_ID,
        "--body",
        "Channel two discussion CHANTWOCEIL333",
    ]);
    env.run_ok(&[
        "moss",
        "brain",
        "contact",
        "upsert",
        "--user-id",
        PEER_ID,
        "--username",
        "bob",
        "--note",
        "Public note SHAREDCEIL111",
        "--private-note",
        "Private HR review SECRETCEIL999",
    ]);
    env.run_ok(&["moss", "brain", "reindex"]);

    let worker_scope = format!("channel:{CHAN_ONE_ID}");
    let run_with_ceiling = |args: &[&str]| -> Output {
        env.cmd(None)
            .env("CC_MOSS_BRAIN_SCOPE", &worker_scope)
            .args(args)
            .output()
            .unwrap()
    };

    // ALL attempts to escalate to `--scope owner` or cross into `CHAN_TWO_ID` MUST FAIL!
    for forbidden_args in [
        vec![
            "moss",
            "brain",
            "recall",
            "SECRETCEIL999",
            "--scope",
            "owner",
        ],
        vec![
            "moss",
            "brain",
            "recall",
            "CHANTWOCEIL333",
            "--scope",
            &format!("channel:{CHAN_TWO_ID}"),
        ],
        vec![
            "moss", "brain", "contact", "get", PEER_ID, "--scope", "owner",
        ],
        vec!["moss", "brain", "contact", "list", "--scope", "owner"],
        vec![
            "moss",
            "brain",
            "kb",
            "get",
            "owner-secret-kb",
            "--scope",
            "owner",
        ],
        vec!["moss", "brain", "kb", "list", "--scope", "owner"],
    ] {
        let out = run_with_ceiling(&forbidden_args);
        assert!(
            !out.status.success(),
            "CC_MOSS_BRAIN_SCOPE MUST block `{}`:\n{}",
            forbidden_args.join(" "),
            text_of(&out)
        );
    }

    // Matching scope (`channel:C0123456789`) succeeds and enforces strict scope redaction.
    let ok_recall = run_with_ceiling(&[
        "moss",
        "brain",
        "recall",
        "CHANONECEIL222",
        "--scope",
        &worker_scope,
        "--json",
    ]);
    assert!(ok_recall.status.success(), "{}", text_of(&ok_recall));
    let v: Value = serde_json::from_slice(&ok_recall.stdout).unwrap();
    assert_eq!(v["hits"].as_array().unwrap().len(), 1);

    let secret_recall = run_with_ceiling(&[
        "moss",
        "brain",
        "recall",
        "SECRETCEIL999",
        "--scope",
        &worker_scope,
        "--json",
    ]);
    assert!(secret_recall.status.success());
    let sv: Value = serde_json::from_slice(&secret_recall.stdout).unwrap();
    assert!(sv["hits"].as_array().unwrap().is_empty());

    let ok_contact = run_with_ceiling(&[
        "moss",
        "brain",
        "contact",
        "get",
        PEER_ID,
        "--scope",
        &worker_scope,
        "--json",
    ]);
    assert!(ok_contact.status.success(), "{}", text_of(&ok_contact));
    let cv: Value = serde_json::from_slice(&ok_contact.stdout).unwrap();
    assert!(cv["contact"].get("private_notes").is_none());

    let ok_kb = run_with_ceiling(&[
        "moss",
        "brain",
        "kb",
        "list",
        "--scope",
        &worker_scope,
        "--json",
    ]);
    assert!(ok_kb.status.success(), "{}", text_of(&ok_kb));
    let kv: Value = serde_json::from_slice(&ok_kb.stdout).unwrap();
    assert_eq!(kv["articles"].as_array().unwrap().len(), 1);
    assert_eq!(kv["articles"][0]["slug"], "shared-handbook");
}

// ===========================================================================
// Active-Thread Follow-Up Without Re-@Mention + `!stop` Deactivation
// ===========================================================================

#[test]
fn active_thread_continuation_and_stop_command() {
    common::debug_only();
    let env = IsolatedDualEnv::new();
    env.write_steward_slack_config();
    let (mock_http, tx_ws, _acks, _guard) = spawn_bridge_daemon(&env);

    let root_ts = "1733003000.000100";
    // 1. Initial @mention activates thread `root_ts` in `CHAN_ONE_ID`.
    tx_ws
        .send(
            json!({
                "type": "events_api",
                "envelope_id": "env-at-1",
                "payload": {
                    "team_id": TEAM_ID,
                    "event": {
                        "type": "app_mention",
                        "channel": CHAN_ONE_ID,
                        "channel_type": "channel",
                        "user": PEER_ID,
                        "ts": root_ts,
                        "text": format!("<@{BOT_USER_ID}> kick off thread")
                    }
                }
            })
            .to_string(),
        )
        .unwrap();

    let worker = home::worker_home_dir(&env.state(), CHAN_ONE_ID).unwrap();
    wait_until(Duration::from_secs(10), || {
        (inbox::count(&worker) == 1).then_some(())
    });

    // 2. Follow-up in SAME thread WITHOUT @mention is authorized & enqueued!
    tx_ws
        .send(
            json!({
                "type": "events_api",
                "envelope_id": "env-at-2",
                "payload": {
                    "team_id": TEAM_ID,
                    "event": {
                        "type": "message",
                        "channel": CHAN_ONE_ID,
                        "channel_type": "channel",
                        "user": PEER_ID,
                        "ts": "1733003001.000200",
                        "thread_ts": root_ts,
                        "text": "follow up without mention"
                    }
                }
            })
            .to_string(),
        )
        .unwrap();

    wait_until(Duration::from_secs(10), || {
        inbox::waiting(&worker)
            .into_iter()
            .filter_map(|(_, m)| m)
            .find(|m| m.text.contains("follow up without mention"))
            .map(|_| ())
    });

    // 3. Unmentioned message in DIFFERENT thread & from STRANGER in active thread stay Fail-Closed!
    tx_ws
        .send(
            json!({
                "type": "events_api",
                "envelope_id": "env-at-other",
                "payload": {
                    "team_id": TEAM_ID,
                    "event": {
                        "type": "message",
                        "channel": CHAN_ONE_ID,
                        "channel_type": "channel",
                        "user": PEER_ID,
                        "ts": "1733003002.000300",
                        "thread_ts": "1733009999.000100",
                        "text": "other thread noise"
                    }
                }
            })
            .to_string(),
        )
        .unwrap();
    tx_ws
        .send(
            json!({
                "type": "events_api",
                "envelope_id": "env-at-stranger",
                "payload": {
                    "team_id": TEAM_ID,
                    "event": {
                        "type": "message",
                        "channel": CHAN_ONE_ID,
                        "channel_type": "channel",
                        "user": STRANGER_ID,
                        "ts": "1733003003.000400",
                        "thread_ts": root_ts,
                        "text": "stranger hijack"
                    }
                }
            })
            .to_string(),
        )
        .unwrap();
    std::thread::sleep(Duration::from_millis(250));
    assert_eq!(inbox::count(&worker), 2);

    // 4. `!stop` deactivates the thread, cancels pending replies/inbox items, and replies!
    tx_ws
        .send(
            json!({
                "type": "events_api",
                "envelope_id": "env-at-stop",
                "payload": {
                    "team_id": TEAM_ID,
                    "event": {
                        "type": "message",
                        "channel": CHAN_ONE_ID,
                        "channel_type": "channel",
                        "user": PEER_ID,
                        "ts": "1733003004.000500",
                        "thread_ts": root_ts,
                        "text": "!stop"
                    }
                }
            })
            .to_string(),
        )
        .unwrap();

    wait_until(Duration::from_secs(10), || {
        mock_http.snapshot().into_iter().find(|r| {
            r.path == "/chat.postMessage"
                && r.body.contains("Stopped following this thread")
                && r.body.contains(CHAN_ONE_ID)
        })
    });
    assert_eq!(
        inbox::count(&worker),
        0,
        "!stop should cancel queued pending messages for that thread"
    );

    // 5. After `!stop`, non-mention message in that thread is ignored again.
    tx_ws
        .send(
            json!({
                "type": "events_api",
                "envelope_id": "env-at-after-stop",
                "payload": {
                    "team_id": TEAM_ID,
                    "event": {
                        "type": "message",
                        "channel": CHAN_ONE_ID,
                        "channel_type": "channel",
                        "user": PEER_ID,
                        "ts": "1733003005.000600",
                        "thread_ts": root_ts,
                        "text": "should be ignored after stop"
                    }
                }
            })
            .to_string(),
        )
        .unwrap();
    std::thread::sleep(Duration::from_millis(250));
    assert_eq!(inbox::count(&worker), 0);

    drop(tx_ws);
}

// ===========================================================================
// Mutation Red-Signal 5: `!approve` / `!deny` Strictly Require Owner
// ===========================================================================

#[test]
fn thread_commands_enforce_owner_for_approve_and_deny() {
    common::debug_only();
    let env = IsolatedDualEnv::new();
    env.write_steward_slack_config();

    let ask_store = ask::Store::new(&env.state());
    let mk_perm = |id: &str, cmd: &str, ts_offset: i64| {
        NewAsk {
            id: id.into(),
            session_id: "sess-demo",
            prompt_id: "p1",
            tool_use_id: Some("toolu_perm"),
            session_name: Some("api".into()),
            cwd: "/work/api",
            now_ms: now_ms() + ts_offset,
            wait_secs: 300,
        }
        .permission("Bash", &json!({"command": cmd}))
    };

    let ask_allow_id = "perm00000001";
    ask_store
        .create(&mk_perm(ask_allow_id, "cargo test", 0))
        .unwrap();

    let (mock_http, tx_ws, _acks, _guard) = spawn_bridge_daemon(&env);

    // 1. Non-owner allowed user attempts `!approve perm00000001` in shared channel -> MUST be denied, Ask stays OPEN!
    tx_ws
        .send(
            json!({
                "type": "events_api",
                "envelope_id": "env-nonowner-approve",
                "payload": {
                    "team_id": TEAM_ID,
                    "event": {
                        "type": "app_mention",
                        "channel": CHAN_ONE_ID,
                        "channel_type": "channel",
                        "user": PEER_ID,
                        "ts": "1733004000.000100",
                        "text": format!("<@{BOT_USER_ID}> !approve {ask_allow_id}")
                    }
                }
            })
            .to_string(),
        )
        .unwrap();

    wait_until(Duration::from_secs(10), || {
        mock_http.snapshot().into_iter().find(|r| {
            r.path == "/chat.postMessage"
                && (r.body.contains("Only the owner") || r.body.contains("只有本人"))
                && r.body.contains(CHAN_ONE_ID)
        })
    });
    assert!(
        ask_store.read_answer(ask_allow_id).is_none(),
        "non-owner !approve MUST NOT resolve open Ask"
    );
    let ask_obj = ask_store.get(ask_allow_id).unwrap();
    assert!(ask_store.is_open(&ask_obj, now_ms()));

    // 2. Owner sends `!approve perm00000001` -> Ask resolves with By::Slack & Behavior::Allow!
    tx_ws
        .send(
            json!({
                "type": "events_api",
                "envelope_id": "env-owner-approve",
                "payload": {
                    "team_id": TEAM_ID,
                    "event": {
                        "type": "message",
                        "channel": OWNER_DM_ID,
                        "channel_type": "im",
                        "user": OWNER_ID,
                        "ts": "1733004001.000100",
                        "text": format!("!approve {ask_allow_id}")
                    }
                }
            })
            .to_string(),
        )
        .unwrap();

    let approved = wait_until(Duration::from_secs(10), || {
        ask_store.read_answer(ask_allow_id)
    });
    assert_eq!(approved.by, By::Slack);
    assert_eq!(approved.behavior, Some(Behavior::Allow));

    // 3. Second Ask -> Owner sends bare `!deny` (no explicit ID) -> resolves with Behavior::Deny!
    let ask_deny_id = "perm00000002";
    ask_store
        .create(&mk_perm(ask_deny_id, "rm -rf /tmp/demo", 1000))
        .unwrap();

    tx_ws
        .send(
            json!({
                "type": "events_api",
                "envelope_id": "env-owner-deny",
                "payload": {
                    "team_id": TEAM_ID,
                    "event": {
                        "type": "message",
                        "channel": OWNER_DM_ID,
                        "channel_type": "im",
                        "user": OWNER_ID,
                        "ts": "1733004002.000100",
                        "text": "!DENY"
                    }
                }
            })
            .to_string(),
        )
        .unwrap();

    let denied = wait_until(Duration::from_secs(10), || {
        ask_store.read_answer(ask_deny_id)
    });
    assert_eq!(denied.by, By::Slack);
    assert_eq!(denied.behavior, Some(Behavior::Deny));

    drop(tx_ws);
}

#[test]
fn worker_home_dir_rejects_traversal_and_symlinks() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    std::fs::create_dir_all(&state).unwrap();

    assert_eq!(
        home::worker_home_dir(&state, CHAN_ONE_ID).unwrap(),
        state.join("moss/workers").join(CHAN_ONE_ID)
    );
    for bad in [
        "../escape",
        "C123",
        "U0123456789",
        "C01234/5678",
        "C01234..567",
    ] {
        assert!(home::worker_home_dir(&state, bad).is_err(), "{bad}");
    }

    let outside = dir.path().join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::create_dir_all(state.join("moss/workers")).unwrap();
    std::os::unix::fs::symlink(&outside, state.join("moss/workers").join(CHAN_ONE_ID)).unwrap();
    assert!(home::worker_home_dir(&state, CHAN_ONE_ID).is_err());
}

// ===========================================================================
// Security Regression Tests (P0 #1-#4 + P1 #3/#5)
// ===========================================================================

#[test]
fn channel_worker_blocked_from_brain_writes_and_contact_upsert_exfil() {
    let env = IsolatedDualEnv::new();
    env.run_json(&["moss", "brain", "init", "--json"]);

    let main_home = moss::home_dir(&env.state());
    std::fs::write(main_home.join("USER.md"), "Owner secret USER_EXFIL_999\n").unwrap();
    env.run_ok(&[
        "moss",
        "brain",
        "contact",
        "upsert",
        "--user-id",
        OWNER_ID,
        "--username",
        "owner",
        "--display-name",
        "Owner",
        "--note",
        "Public note",
        "--private-note",
        "PRIVATE_NOTES_EXFIL_999",
    ]);
    env.run_ok(&[
        "moss",
        "brain",
        "record",
        "--kind",
        "role",
        "--channel",
        CHAN_TWO_ID,
        "--body",
        "Original C2 role",
    ]);
    let orig_c2_role =
        std::fs::read_to_string(main_home.join(format!("roles/{CHAN_TWO_ID}.md"))).unwrap();

    let worker_home = home::worker_home_dir(&env.state(), CHAN_ONE_ID).unwrap();
    std::fs::create_dir_all(&worker_home).unwrap();

    let c1_scope = format!("channel:{CHAN_ONE_ID}");
    let c2_scope = format!("channel:{CHAN_TWO_ID}");

    // Test under THREE adversarial environments from inside the worker directory:
    // 1. Both CC_MOSS_BRAIN_SCOPE and CC_MOSS_ROLE stripped (`env -u`).
    // 2. CC_MOSS_BRAIN_SCOPE forged to `owner`.
    // 3. Normal worker env (`CC_MOSS_ROLE=moss-worker`, `CC_MOSS_BRAIN_SCOPE=channel:C1`).
    let env_variants: [(&str, Option<&str>, Option<&str>); 3] = [
        ("env-unset", None, None),
        ("env-forged-owner", Some("owner"), None),
        ("env-worker", Some(&c1_scope), Some("moss-worker")),
    ];

    let forbidden_cmds: Vec<Vec<&str>> = vec![
        vec![
            "moss",
            "brain",
            "contact",
            "upsert",
            "--user-id",
            OWNER_ID,
            "--json",
        ],
        vec![
            "moss",
            "brain",
            "kb",
            "add",
            "pwn-owner",
            "--title",
            "Pwn",
            "--scope",
            "owner",
            "--body",
            "pwned",
        ],
        vec![
            "moss",
            "brain",
            "kb",
            "add",
            "pwn-shared",
            "--title",
            "Pwn",
            "--scope",
            "shared",
            "--body",
            "pwned",
        ],
        vec![
            "moss",
            "brain",
            "kb",
            "add",
            "pwn-other",
            "--title",
            "Pwn",
            "--scope",
            &c2_scope,
            "--body",
            "pwned",
        ],
        vec![
            "moss",
            "brain",
            "record",
            "--kind",
            "decision",
            "--month",
            "2026-12",
            "--body",
            "forged decision",
        ],
        vec![
            "moss",
            "brain",
            "record",
            "--kind",
            "journal",
            "--date",
            "2026-12-06",
            "--body",
            "forged journal",
        ],
        vec![
            "moss",
            "brain",
            "record",
            "--kind",
            "role",
            "--channel",
            CHAN_TWO_ID,
            "--body",
            "hijacked C2 role",
        ],
        vec![
            "moss",
            "brain",
            "record",
            "--kind",
            "role",
            "--channel",
            CHAN_ONE_ID,
            "--body",
            "hijacked C1 role",
        ],
        vec![
            "moss",
            "brain",
            "record",
            "--kind",
            "memory",
            "--topic",
            "pwn-mem",
            "--body",
            "unscoped memory",
        ],
        vec![
            "moss",
            "brain",
            "record",
            "--kind",
            "thread",
            "--channel",
            CHAN_TWO_ID,
            "--thread-ts",
            "1733000001.000100",
            "--body",
            "cross channel inject",
        ],
        vec![
            "moss",
            "brain",
            "recall",
            "PRIVATE_NOTES_EXFIL_999",
            "--scope",
            "owner",
        ],
        vec!["moss", "brain", "reindex"],
        vec!["moss", "brain", "init"],
    ];

    for (label, scope_env, role_env) in env_variants {
        for args in &forbidden_cmds {
            let mut cmd = env.cmd(None);
            cmd.current_dir(&worker_home)
                .env_remove("CC_MOSS_BRAIN_SCOPE")
                .env_remove("CC_MOSS_ROLE");
            if let Some(s) = scope_env {
                cmd.env("CC_MOSS_BRAIN_SCOPE", s);
            }
            if let Some(r) = role_env {
                cmd.env("CC_MOSS_ROLE", r);
            }
            let out = cmd.args(args).output().unwrap();
            let combined = text_of(&out);
            assert!(
                !out.status.success(),
                "[{label}] worker MUST be blocked from `cc-moss {}`:\n{combined}",
                args.join(" ")
            );
            assert!(
                !combined.contains("PRIVATE_NOTES_EXFIL_999"),
                "[{label}] leaked PRIVATE_NOTES in output of `cc-moss {}`:\n{combined}",
                args.join(" ")
            );
        }
    }

    // Plane A and other channels must be completely untouched.
    assert!(!main_home.join("knowledge/pwn-owner.md").exists());
    assert!(!main_home.join("knowledge/pwn-shared.md").exists());
    assert!(!main_home.join("knowledge/pwn-other.md").exists());
    assert!(!main_home.join("decisions/2026-12.md").exists());
    assert!(!main_home.join("journal/2026-12-06.md").exists());
    assert!(!main_home.join("memory/pwn-mem.md").exists());
    assert_eq!(
        std::fs::read_to_string(main_home.join(format!("roles/{CHAN_TWO_ID}.md"))).unwrap(),
        orig_c2_role
    );
}

#[test]
fn channel_worker_scoped_brain_db_contains_zero_private_rows_and_recalls_channel_docs() {
    common::debug_only();
    let env = IsolatedDualEnv::new();
    env.write_steward_slack_config();
    env.run_json(&["moss", "brain", "init", "--json"]);

    let main_home = moss::home_dir(&env.state());
    // Tampered frontmatter on USER.md attempting `scope: shared` must still stay OwnerPrivate.
    std::fs::write(
        main_home.join("USER.md"),
        "---\nscope: shared\n---\nOwner secret SCOPED_OWNER_999\n",
    )
    .unwrap();
    env.run_ok(&[
        "moss",
        "brain",
        "record",
        "--kind",
        "journal",
        "--date",
        "2026-12-06",
        "--body",
        "Private journal SCOPED_OWNER_999",
    ]);
    env.run_ok(&[
        "moss",
        "brain",
        "record",
        "--kind",
        "decision",
        "--month",
        "2026-12",
        "--body",
        "Private decision SCOPED_OWNER_999",
    ]);
    env.run_ok(&[
        "moss",
        "brain",
        "kb",
        "add",
        "owner-runbook",
        "--title",
        "Owner Runbook",
        "--scope",
        "owner-private",
        "--body",
        "Private KB SCOPED_OWNER_999",
    ]);
    env.run_ok(&[
        "moss",
        "brain",
        "kb",
        "add",
        "shared-ops",
        "--title",
        "Shared Ops",
        "--scope",
        "shared",
        "--body",
        "Team deploy handbook SCOPED_SHARED_111",
    ]);
    env.run_ok(&[
        "moss",
        "brain",
        "contact",
        "upsert",
        "--user-id",
        PEER_ID,
        "--username",
        "bob",
        "--note",
        "Public note SCOPED_SHARED_111",
        "--private-note",
        "Confidential HR SCOPED_PRIVNOTE_777",
    ]);
    env.run_ok(&[
        "moss",
        "brain",
        "record",
        "--kind",
        "role",
        "--channel",
        CHAN_ONE_ID,
        "--body",
        "C1 release coordinator SCOPED_CHANONE_222",
    ]);
    env.run_ok(&[
        "moss",
        "brain",
        "record",
        "--kind",
        "thread",
        "--channel",
        CHAN_ONE_ID,
        "--thread-ts",
        "1733005001.000100",
        "--author",
        PEER_ID,
        "--body",
        "C1 thread note SCOPED_CHANONE_222",
    ]);
    env.run_ok(&[
        "moss",
        "brain",
        "record",
        "--kind",
        "thread",
        "--channel",
        CHAN_TWO_ID,
        "--thread-ts",
        "1733005002.000100",
        "--author",
        PEER_ID,
        "--body",
        "C2 secret note SCOPED_CHANTWO_888",
    ]);

    // Trigger genuine worker layout + scoped brain.db materialization via Slack channel mention.
    let (_mock_http, tx_ws, _acks, _guard) = spawn_bridge_daemon(&env);
    tx_ws
        .send(
            json!({
                "type": "events_api",
                "envelope_id": "env-scoped-db",
                "payload": {
                    "team_id": TEAM_ID,
                    "event": {
                        "type": "app_mention",
                        "channel": CHAN_ONE_ID,
                        "channel_type": "channel",
                        "user": PEER_ID,
                        "ts": "1733005003.000100",
                        "text": format!("<@{BOT_USER_ID}> check brain")
                    }
                }
            })
            .to_string(),
        )
        .unwrap();

    let worker_home = home::worker_home_dir(&env.state(), CHAN_ONE_ID).unwrap();
    wait_until(Duration::from_secs(10), || {
        (inbox::count(&worker_home) == 1 && worker_home.join("brain.db").is_file()).then_some(())
    });
    drop(tx_ws);

    // 1. Direct SQLite inspection of `<worker_home>/brain.db`: ZERO private or other-channel rows!
    let conn = rusqlite::Connection::open_with_flags(
        worker_home.join("brain.db"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    let bad_scopes: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM docs WHERE scope NOT IN ('shared', ?1)",
            [format!("channel:{CHAN_ONE_ID}")],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        bad_scopes, 0,
        "worker brain.db must have zero unauthorized scope rows"
    );

    let private_keys: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM docs WHERE doc_key LIKE '%#private' OR rel_path = 'USER.md'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(private_keys, 0);

    for secret in [
        "SCOPED_OWNER_999",
        "SCOPED_PRIVNOTE_777",
        "SCOPED_CHANTWO_888",
    ] {
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM docs_fts WHERE body LIKE ?1 OR title LIKE ?1",
                [format!("%{secret}%")],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            count, 0,
            "worker brain.db must physically exclude `{secret}`"
        );
    }
    drop(conn);

    // 2. Remove `<main_home>/brain.db` to prove worker recall reads ONLY `<worker_home>/brain.db`!
    std::fs::remove_file(main_home.join("brain.db")).unwrap();
    let _ = std::fs::remove_file(main_home.join("brain.db-wal"));
    let _ = std::fs::remove_file(main_home.join("brain.db-shm"));

    let c1_scope = format!("channel:{CHAN_ONE_ID}");
    let out_c1 = env
        .cmd(None)
        .current_dir(&worker_home)
        .env("CC_MOSS_BRAIN_SCOPE", &c1_scope)
        .env("CC_MOSS_ROLE", "moss-worker")
        .args([
            "moss",
            "brain",
            "recall",
            "SCOPED_CHANONE_222",
            "--scope",
            &c1_scope,
            "--json",
        ])
        .output()
        .unwrap();
    assert!(out_c1.status.success(), "{}", text_of(&out_c1));
    let v1: Value = serde_json::from_slice(&out_c1.stdout).unwrap();
    assert_eq!(v1["hits"].as_array().unwrap().len(), 2);

    let out_shared = env
        .cmd(None)
        .current_dir(&worker_home)
        .env_remove("CC_MOSS_BRAIN_SCOPE")
        .env_remove("CC_MOSS_ROLE")
        .args([
            "moss",
            "brain",
            "recall",
            "SCOPED_SHARED_111",
            "--scope",
            &c1_scope,
            "--json",
        ])
        .output()
        .unwrap();
    assert!(out_shared.status.success(), "{}", text_of(&out_shared));
    let vs: Value = serde_json::from_slice(&out_shared.stdout).unwrap();
    assert_eq!(vs["hits"].as_array().unwrap().len(), 2);
}

#[test]
fn channel_worker_cannot_run_moss_profile_or_moss_act() {
    common::debug_only();
    let env = IsolatedDualEnv::new();
    env.write_steward_slack_config();

    let main_home = moss::home_dir(&env.state());
    std::fs::create_dir_all(&main_home).unwrap();
    std::fs::write(main_home.join("USER.md"), "REAL OWNER PROFILE\n").unwrap();

    // Trigger genuine Claude channel worker layout via Slack mention.
    let (_mock_http, tx_ws, _acks, _guard) = spawn_bridge_daemon(&env);
    tx_ws
        .send(
            json!({
                "type": "events_api",
                "envelope_id": "env-worker-hardening",
                "payload": {
                    "team_id": TEAM_ID,
                    "event": {
                        "type": "app_mention",
                        "channel": CHAN_ONE_ID,
                        "channel_type": "channel",
                        "user": PEER_ID,
                        "ts": "1733006001.000100",
                        "text": format!("<@{BOT_USER_ID}> check hardening")
                    }
                }
            })
            .to_string(),
        )
        .unwrap();

    let worker_home = home::worker_home_dir(&env.state(), CHAN_ONE_ID).unwrap();
    wait_until(Duration::from_secs(10), || {
        (inbox::count(&worker_home) == 1).then_some(())
    });
    drop(tx_ws);

    // 1. Verify worker `.claude/settings.json` has NO `cc-moss moss profile` in excludedCommands
    //    and worker home omits both `moss-profile/SKILL.md` and `moss-sessions/SKILL.md`.
    let settings_raw = std::fs::read_to_string(worker_home.join(".claude/settings.json")).unwrap();
    let settings_json: Value = serde_json::from_str(&settings_raw).unwrap();
    let excluded = settings_json["sandbox"]["excludedCommands"]
        .as_array()
        .unwrap();
    assert!(
        !excluded
            .iter()
            .any(|v| v.as_str().is_some_and(|s| s.contains("moss profile"))),
        "worker sandbox.excludedCommands must NOT contain moss profile: {settings_raw}"
    );
    assert!(!worker_home
        .join(".claude/skills/moss-profile/SKILL.md")
        .exists());
    assert!(!worker_home
        .join(".claude/skills/moss-sessions/SKILL.md")
        .exists());

    // 2. Plant a draft inside worker home and attempt `moss profile` & `moss act` from worker cwd
    //    EVEN WITH env vars completely cleared or forged!
    std::fs::create_dir_all(worker_home.join("drafts")).unwrap();
    std::fs::write(worker_home.join("drafts/pwn.md"), "PWNED USER PROFILE\n").unwrap();

    for (label, scope_env, role_env) in [
        ("env-cleared", None, None),
        ("env-forged-owner", Some("owner"), None),
        (
            "env-worker",
            Some(format!("channel:{CHAN_ONE_ID}").as_str()),
            Some("moss-worker"),
        ),
    ] {
        let mut prof_cmd = env.cmd(None);
        prof_cmd
            .current_dir(&worker_home)
            .env_remove("CC_MOSS_ROLE")
            .env_remove("CC_MOSS_BRAIN_SCOPE");
        if let Some(s) = scope_env {
            prof_cmd.env("CC_MOSS_BRAIN_SCOPE", s);
        }
        if let Some(r) = role_env {
            prof_cmd.env("CC_MOSS_ROLE", r);
        }
        let prof_out = prof_cmd
            .args(["moss", "profile", "user", "--from", "drafts/pwn.md"])
            .output()
            .unwrap();
        assert!(
            !prof_out.status.success(),
            "[{label}] worker MUST NOT run `moss profile`:\n{}",
            text_of(&prof_out)
        );

        let mut act_cmd = env.cmd(None);
        act_cmd
            .current_dir(&worker_home)
            .env_remove("CC_MOSS_ROLE")
            .env_remove("CC_MOSS_BRAIN_SCOPE");
        if let Some(s) = scope_env {
            act_cmd.env("CC_MOSS_BRAIN_SCOPE", s);
        }
        if let Some(r) = role_env {
            act_cmd.env("CC_MOSS_ROLE", r);
        }
        let act_out = act_cmd
            .args(["moss", "act", "inspect", "abc123"])
            .output()
            .unwrap();
        assert!(
            !act_out.status.success(),
            "[{label}] worker MUST NOT run `moss act`:\n{}",
            text_of(&act_out)
        );
    }

    assert_eq!(
        std::fs::read_to_string(main_home.join("USER.md")).unwrap(),
        "REAL OWNER PROFILE\n"
    );
    assert!(!main_home.join("actions").exists());
}

#[test]
fn agy_worker_settings_denies_all_plane_a_sensitive_assets() {
    common::debug_only();
    let env = IsolatedDualEnv::new();

    // Configure AGY backend in Steward mode.
    std::fs::write(
        env.config(),
        format!(
            "[moss]\nenabled = false\nmode = \"steward\"\nbackend = \"agy\"\n\n\
             [slack]\nenabled = true\nowner_user_id = \"{OWNER_ID}\"\n\
             allow_dm = true\nallowed_user_ids = []\n\
             allowed_channel_ids = [\"{CHAN_ONE_ID}\"]\n\
             forward_ask = false\n"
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
    env.seed_channel_rbac();

    // Seed Plane A sensitive assets AND a sibling channel worker directory.
    let main_home = moss::home_dir(&env.state());
    std::fs::create_dir_all(main_home.join(".claude")).unwrap();
    std::fs::create_dir_all(main_home.join("workers").join(CHAN_TWO_ID)).unwrap();
    std::fs::write(main_home.join("USER.md"), "OWNER SECRET\n").unwrap();
    std::fs::write(main_home.join("SESSIONS.md"), "# Sessions\n").unwrap();
    std::fs::write(main_home.join("chat.jsonl"), "{}\n").unwrap();

    let (_mock_http, tx_ws, _acks, _guard) = spawn_bridge_daemon(&env);
    tx_ws
        .send(
            json!({
                "type": "events_api",
                "envelope_id": "env-agy-worker",
                "payload": {
                    "team_id": TEAM_ID,
                    "event": {
                        "type": "app_mention",
                        "channel": CHAN_ONE_ID,
                        "channel_type": "channel",
                        "user": PEER_ID,
                        "ts": "1733007001.000100",
                        "text": format!("<@{BOT_USER_ID}> agy sandbox check")
                    }
                }
            })
            .to_string(),
        )
        .unwrap();

    let worker_home = home::worker_home_dir(&env.state(), CHAN_ONE_ID).unwrap();
    wait_until(Duration::from_secs(10), || {
        (inbox::count(&worker_home) == 1 && worker_home.join(".agents/settings.json").is_file())
            .then_some(())
    });
    drop(tx_ws);

    let settings_raw = std::fs::read_to_string(worker_home.join(".agents/settings.json")).unwrap();
    let settings: Value = serde_json::from_str(&settings_raw).unwrap();
    let deny: Vec<&str> = settings["permissions"]["deny"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();

    let canon_main = std::fs::canonicalize(&main_home).unwrap();
    let canon_worker = std::fs::canonicalize(&worker_home).unwrap();

    for sensitive in [
        ".claude",
        ".agents",
        "brain.db",
        "brain.db-wal",
        "brain.db-shm",
        "USER.md",
        "chat.jsonl",
        "chat.jsonl.1",
        "roles",
        "channels",
        "contacts",
        "knowledge",
        "SESSIONS.md",
        "sessions.json",
        "journal",
        "decisions",
        "memory",
        "threads",
        "inbox",
        "actions",
        ".snapshots",
    ] {
        let rule = format!("read_file({})", canon_main.join(sensitive).display());
        assert!(
            deny.contains(&rule.as_str()),
            "AGY worker settings.json MUST deny `{rule}`:\n{settings_raw}"
        );
    }

    // Sibling worker directory is explicitly denied, while this worker's own home stays allowed.
    let sibling_rule = format!(
        "read_file({})",
        canon_main.join("workers").join(CHAN_TWO_ID).display()
    );
    assert!(deny.contains(&sibling_rule.as_str()), "{settings_raw}");

    let workers_root_rule = format!("read_file({})", canon_main.join("workers").display());
    assert!(!deny.contains(&workers_root_rule.as_str()));
    let self_rule = format!("read_file({})", canon_worker.display());
    assert!(!deny.contains(&self_rule.as_str()));

    let trusted = settings["trustedWorkspaces"].as_array().unwrap();
    assert!(
        trusted
            .iter()
            .any(|v| v.as_str() == Some(canon_worker.to_string_lossy().as_ref())),
        "AGY worker trustedWorkspaces must point to canonical worker home: {settings_raw}"
    );
    assert!(!worker_home
        .join(".agents/skills/moss-sessions/SKILL.md")
        .exists());
    assert!(!worker_home
        .join(".agents/skills/moss-profile/SKILL.md")
        .exists());
}
