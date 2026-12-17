//! End-to-end tests for T1.2 (Slack Organization Roster, Channel Topic/Roles,
//! and First-Entry Thread History — Zero Re-auth):
//! - Paginated `users.list` lossless sync preserving human-curated `role`, `notes`,
//!   and `## Private Notes`, while skipping bots, deleted accounts, and `USLACKBOT`
//! - "Respond first, enrich profile second" lazy `users.info` lookup never blocking
//!   inbound dispatch latency
//! - Channel `#name`, `Topic`, `Purpose`, `roles/<cid>.md`, and first-entry 20-message
//!   `conversations.replies` backfill with strict cross-channel isolation
//! - `channel_topic` live cache updates and `member_joined_channel` `join_intro` gating
//! - Phase 2 manifest OAuth scope invariant (17 sorted bot scopes in `manifest.rs`)
//!
//! 100% isolated: temporary `HOME` / `CC_MOSS_STATE_DIR` / `CC_MOSS_CONFIG`,
//! loopback HTTP/WS mock servers, `FileSecretStore`, `[moss] enabled = false`.

mod common;

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use moss_core::brain::{Brain, CallerScope, ContactUpdate};
use moss_core::moss::{self, inbox};
use moss_core::slack::keychain::{
    self, FileSecretStore, SlackTokens, FORBID_KEYCHAIN_ENV, TEST_SECRETS_FILE_ENV,
};
use moss_core::slack::manifest;
use serde_json::{json, Value};
use tungstenite::Message;

const BOT_TOKEN: &str = concat!("xox", "b-1234567890-abcdef1234567890");
const APP_TOKEN: &str = concat!("xap", "p-1-A01234567-1234567890-abcdef123456");
const TEAM_ID: &str = "T0123456789";
const BOT_USER_ID: &str = "U0BOT12345";
const OWNER_ID: &str = "U0123456789";
const PEER_ID: &str = "U0222222222";
const LAZY_USER_ID: &str = "U0333333333";
const CHAN_ALPHA_ID: &str = "C0123456789";
const CHAN_BETA_ID: &str = "C0999999999";
const CHAN_UNLISTED_ID: &str = "C0888888888";

#[derive(Debug, Clone)]
struct RecordedRequest {
    path: String,
    content_type: String,
    body: String,
}

#[derive(Debug, Clone)]
struct MockChannelState {
    name: String,
    topic: String,
    purpose: String,
    is_private: bool,
    num_members: u64,
}

struct MockSlackState {
    channels: HashMap<String, MockChannelState>,
    replies: HashMap<(String, String), Vec<Value>>,
    lazy_user_delay: Duration,
}

struct MockSlackHttp {
    base_url: String,
    requests: Arc<Mutex<Vec<RecordedRequest>>>,
    state: Arc<Mutex<MockSlackState>>,
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl MockSlackHttp {
    fn start(ws_url: String, initial_state: MockSlackState) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let reqs_bg = Arc::clone(&requests);
        let state = Arc::new(Mutex::new(initial_state));
        let state_bg = Arc::clone(&state);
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
                        let is_form = req
                            .content_type
                            .to_ascii_lowercase()
                            .contains("application/x-www-form-urlencoded");
                        let params = parse_form_body(&req.body);

                        let resp_body = match req.path.as_str() {
                            "/auth.test" => {
                                if !is_form {
                                    json!({"ok": false, "error": "expected_form"})
                                } else {
                                    json!({
                                        "ok": true,
                                        "team_id": TEAM_ID,
                                        "team": "demo-workspace",
                                        "user_id": BOT_USER_ID,
                                        "user": "moss",
                                        "bot_id": "B01234567"
                                    })
                                }
                            }
                            "/apps.connections.open" => {
                                if !is_form {
                                    json!({"ok": false, "error": "expected_form"})
                                } else {
                                    json!({"ok": true, "url": ws_url})
                                }
                            }
                            "/users.list" => {
                                if !is_form {
                                    json!({"ok": false, "error": "expected_form"})
                                } else if params.get("cursor").map(String::as_str) == Some("page2")
                                {
                                    json!({
                                        "ok": true,
                                        "members": [
                                            {
                                                "id": PEER_ID,
                                                "name": "bob",
                                                "deleted": false,
                                                "is_bot": false,
                                                "tz": "America/New_York",
                                                "real_name": "Bob Demo",
                                                "profile": {
                                                    "display_name": "Bob",
                                                    "real_name": "Bob Demo",
                                                    "title": "Backend Engineer"
                                                }
                                            },
                                            {
                                                "id": "U0999999999",
                                                "name": "former_member",
                                                "deleted": true,
                                                "is_bot": false,
                                                "profile": {"display_name": "Former"}
                                            }
                                        ],
                                        "response_metadata": {"next_cursor": ""}
                                    })
                                } else {
                                    json!({
                                        "ok": true,
                                        "members": [
                                            {
                                                "id": OWNER_ID,
                                                "name": "alice_synced",
                                                "deleted": false,
                                                "is_bot": false,
                                                "tz": "Asia/Tokyo",
                                                "real_name": "Alice Lin",
                                                "profile": {
                                                    "display_name": "Alice Lin",
                                                    "real_name": "Alice Lin",
                                                    "title": "Slack Title Should Not Overwrite"
                                                }
                                            },
                                            {
                                                "id": "U0BOT999999",
                                                "name": "deploy_bot",
                                                "deleted": false,
                                                "is_bot": true,
                                                "profile": {"display_name": "Deploy Bot"}
                                            },
                                            {
                                                "id": "USLACKBOT",
                                                "name": "slackbot",
                                                "deleted": false,
                                                "is_bot": false,
                                                "profile": {"display_name": "Slackbot"}
                                            }
                                        ],
                                        "response_metadata": {"next_cursor": "page2"}
                                    })
                                }
                            }
                            "/users.info" => {
                                if !is_form {
                                    json!({"ok": false, "error": "expected_form"})
                                } else {
                                    let uid = params.get("user").cloned().unwrap_or_default();
                                    if uid == LAZY_USER_ID {
                                        let delay = state_bg.lock().unwrap().lazy_user_delay;
                                        if !delay.is_zero() {
                                            std::thread::sleep(delay);
                                        }
                                        json!({
                                            "ok": true,
                                            "user": {
                                                "id": LAZY_USER_ID,
                                                "name": "charlie",
                                                "real_name": "Charlie Park",
                                                "profile": {
                                                    "display_name": "Charlie Park",
                                                    "real_name": "Charlie Park"
                                                }
                                            }
                                        })
                                    } else if uid == OWNER_ID {
                                        json!({
                                            "ok": true,
                                            "user": {
                                                "id": OWNER_ID,
                                                "name": "alice_synced",
                                                "real_name": "Alice Lin",
                                                "profile": {
                                                    "display_name": "Alice Lin",
                                                    "real_name": "Alice Lin"
                                                }
                                            }
                                        })
                                    } else {
                                        json!({"ok": false, "error": "user_not_found"})
                                    }
                                }
                            }
                            "/conversations.list" => {
                                if !is_form {
                                    json!({"ok": false, "error": "expected_form"})
                                } else {
                                    let st = state_bg.lock().unwrap();
                                    let list: Vec<Value> = st
                                        .channels
                                        .iter()
                                        .map(|(cid, c)| {
                                            json!({
                                                "id": cid,
                                                "name": c.name,
                                                "is_private": c.is_private,
                                                "is_member": true,
                                                "num_members": c.num_members,
                                                "topic": {"value": c.topic},
                                                "purpose": {"value": c.purpose}
                                            })
                                        })
                                        .collect();
                                    json!({
                                        "ok": true,
                                        "channels": list,
                                        "response_metadata": {"next_cursor": ""}
                                    })
                                }
                            }
                            "/conversations.info" => {
                                if !is_form {
                                    json!({"ok": false, "error": "expected_form"})
                                } else {
                                    let cid = params.get("channel").cloned().unwrap_or_default();
                                    let st = state_bg.lock().unwrap();
                                    if let Some(c) = st.channels.get(&cid) {
                                        json!({
                                            "ok": true,
                                            "channel": {
                                                "id": cid,
                                                "name": c.name,
                                                "is_private": c.is_private,
                                                "is_member": true,
                                                "num_members": c.num_members,
                                                "topic": {"value": c.topic},
                                                "purpose": {"value": c.purpose}
                                            }
                                        })
                                    } else {
                                        json!({"ok": false, "error": "channel_not_found"})
                                    }
                                }
                            }
                            "/conversations.members" => {
                                if !is_form {
                                    json!({"ok": false, "error": "expected_form"})
                                } else {
                                    let cid = params.get("channel").cloned().unwrap_or_default();
                                    let in_known =
                                        state_bg.lock().unwrap().channels.contains_key(&cid);
                                    let members = if in_known {
                                        vec![BOT_USER_ID, OWNER_ID, PEER_ID, LAZY_USER_ID]
                                    } else {
                                        // Channel without Owner present: unified RBAC stays silent.
                                        vec![BOT_USER_ID, PEER_ID]
                                    };
                                    json!({
                                        "ok": true,
                                        "members": members,
                                        "response_metadata": {"next_cursor": ""}
                                    })
                                }
                            }
                            "/conversations.replies" => {
                                if !is_form {
                                    json!({"ok": false, "error": "expected_form"})
                                } else {
                                    let cid = params.get("channel").cloned().unwrap_or_default();
                                    let ts = params.get("ts").cloned().unwrap_or_default();
                                    let st = state_bg.lock().unwrap();
                                    let msgs =
                                        st.replies.get(&(cid, ts)).cloned().unwrap_or_default();
                                    json!({
                                        "ok": true,
                                        "messages": msgs
                                    })
                                }
                            }
                            "/conversations.history" => {
                                if !is_form {
                                    json!({"ok": false, "error": "expected_form"})
                                } else {
                                    json!({
                                        "ok": true,
                                        "messages": [],
                                        "has_more": false
                                    })
                                }
                            }
                            "/chat.postMessage" => {
                                let ts = format!("1733009000.{post_seq:06}");
                                post_seq += 1;
                                let parsed: Value =
                                    serde_json::from_str(&req.body).unwrap_or(Value::Null);
                                let ch = parsed
                                    .get("channel")
                                    .and_then(Value::as_str)
                                    .unwrap_or(CHAN_ALPHA_ID);
                                json!({"ok": true, "channel": ch, "ts": ts})
                            }
                            "/chat.update"
                            | "/views.open"
                            | "/reactions.add"
                            | "/reactions.remove"
                            | "/assistant.threads.setStatus" => json!({"ok": true}),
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
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });

        Self {
            base_url: format!("http://{addr}"),
            requests,
            state,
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
    let mut content_type = String::new();
    for line in head.lines().skip(1) {
        if let Some((k, v)) = line.split_once(':') {
            if k.eq_ignore_ascii_case("content-length") {
                content_len = v.trim().parse().unwrap_or(0);
            } else if k.eq_ignore_ascii_case("content-type") {
                content_type = v.trim().to_string();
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
    Some(RecordedRequest {
        path,
        content_type,
        body,
    })
}

fn parse_form_body(body: &str) -> HashMap<String, String> {
    body.split('&')
        .filter_map(|pair| {
            let (k, v) = pair.split_once('=')?;
            Some((k.to_string(), v.to_string()))
        })
        .collect()
}

struct IsolatedEnv {
    dir: tempfile::TempDir,
}

impl IsolatedEnv {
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

    fn write_config(&self, allowed_channels: &[&str], join_intro: Option<bool>) {
        let chans: Vec<String> = allowed_channels
            .iter()
            .map(|c| format!("\"{c}\""))
            .collect();
        let intro_line = match join_intro {
            Some(v) => format!("join_intro = {v}\n"),
            None => String::new(),
        };
        std::fs::write(
            self.config(),
            format!(
                "[moss]\nenabled = false\nmode = \"steward\"\n\n\
                 [slack]\nenabled = true\nowner_user_id = \"{OWNER_ID}\"\n\
                 allow_dm = true\nallowed_user_ids = [\"{PEER_ID}\", \"{LAZY_USER_ID}\"]\n\
                 allowed_channel_ids = [{}]\n\
                 forward_ask = false\n{intro_line}",
                chans.join(", ")
            ),
        )
        .unwrap();
        let moss_home = moss::home_dir(&self.state());
        for c in allowed_channels {
            moss_core::brain::channels::upsert_channel_roles(
                &moss_home,
                c,
                &[PEER_ID.to_string(), LAZY_USER_ID.to_string()],
                &[],
                Some(OWNER_ID),
            )
            .unwrap();
        }
        let store = FileSecretStore::new(self.secrets_file());
        keychain::save_tokens(
            &store,
            &SlackTokens {
                bot_token: BOT_TOKEN.into(),
                app_token: APP_TOKEN.into(),
            },
        )
        .unwrap();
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
    env: &IsolatedEnv,
    mock_state: MockSlackState,
) -> (
    MockSlackHttp,
    std::sync::mpsc::Sender<String>,
    Arc<AtomicBool>,
    DaemonGuard,
) {
    let ws_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let _ = ws_listener.set_nonblocking(true);
    let ws_addr = ws_listener.local_addr().unwrap();
    let ws_url = format!("ws://{ws_addr}");

    let (tx_ws, rx_ws) = std::sync::mpsc::channel::<String>();
    let ws_connected = Arc::new(AtomicBool::new(false));
    let ws_connected_bg = Arc::clone(&ws_connected);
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
        ws_connected_bg.store(true, Ordering::Relaxed);
        let _ = ws.send(Message::Text(
            r#"{"type":"hello","num_connections":1}"#.into(),
        ));
        while !ws_stop_bg.load(Ordering::Relaxed) {
            match rx_ws.recv_timeout(Duration::from_millis(50)) {
                Ok(frame_text) => {
                    if ws.send(Message::Text(frame_text)).is_err() {
                        break;
                    }
                    let _ = ws.read();
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        let _ = ws.close(None);
    });

    let mock_http = MockSlackHttp::start(ws_url, mock_state);

    let child = common::bin()
        .env("HOME", env.home())
        .env("CC_MOSS_STATE_DIR", env.state())
        .env("CC_MOSS_CONFIG", env.config())
        .env(TEST_SECRETS_FILE_ENV, env.secrets_file())
        .env(FORBID_KEYCHAIN_ENV, "1")
        .env(
            moss_core::slack::api::TEST_API_BASE_ENV,
            &mock_http.base_url,
        )
        .env("CC_MOSS_SLACK_BURST_MS", "0")
        .args(["daemon", "run"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();

    wait_until(Duration::from_secs(10), || {
        ws_connected.load(Ordering::Relaxed).then_some(())
    });

    (
        mock_http,
        tx_ws,
        ws_connected,
        DaemonGuard {
            child,
            ws_stop,
            ws_thread: Some(ws_thread),
        },
    )
}

fn wait_until<T, F: FnMut() -> Option<T>>(timeout: Duration, mut f: F) -> T {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(v) = f() {
            return v;
        }
        assert!(Instant::now() < deadline, "timed out after {timeout:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn default_channels() -> HashMap<String, MockChannelState> {
    let mut channels = HashMap::new();
    channels.insert(
        CHAN_ALPHA_ID.into(),
        MockChannelState {
            name: "ops-prod".into(),
            topic: "Q4 Prod Stability ALPHA_TOPIC".into(),
            purpose: "Production ops triage ALPHA_PURPOSE".into(),
            is_private: false,
            num_members: 18,
        },
    );
    channels.insert(
        CHAN_BETA_ID.into(),
        MockChannelState {
            name: "launch-beta".into(),
            topic: "Confidential Beta BETA_TOPIC".into(),
            purpose: "Launch readiness BETA_PURPOSE".into(),
            is_private: false,
            num_members: 6,
        },
    );
    channels
}

// ===========================================================================
// Mutation Red-Signal 2 + Lazy Enrichment ("先响应、后建档")
// ===========================================================================

#[test]
fn roster_sync_is_lossless_for_curated_and_private_notes() {
    let env = IsolatedEnv::new();
    env.write_config(&[CHAN_ALPHA_ID], Some(false));

    let brain = Brain::open(&moss::home_dir(&env.state())).unwrap();
    brain.init().unwrap();
    brain
        .upsert_contact(&ContactUpdate {
            user_id: OWNER_ID.into(),
            username: Some("alice_old".into()),
            display_name: Some("Alice".into()),
            role: Some("Curated Principal SRE".into()),
            timezone: Some("UTC".into()),
            preferences: Some("Prefers 3-bullet summaries".into()),
            notes: Some("Leads core platform reliability.".into()),
            private_notes: Some("Owner private 1:1 note PRIVATE_COACHING_XYZ.".into()),
            ..Default::default()
        })
        .unwrap();

    // Delay `/users.info` for unknown speaker `LAZY_USER_ID` so we can prove
    // inbound dispatch NEVER blocks waiting on `users.info`.
    let mock_state = MockSlackState {
        channels: default_channels(),
        replies: HashMap::new(),
        lazy_user_delay: Duration::from_millis(600),
    };
    let (mock_http, tx_ws, _ws_connected, _guard) = spawn_bridge_daemon(&env, mock_state);

    // 1. Wait for paginated `users.list` sync to create Bob's contact card.
    wait_until(Duration::from_secs(10), || {
        brain
            .get_contact(PEER_ID, &CallerScope::OwnerPrivate)
            .ok()
            .flatten()
    });

    // Verify all `users.list` calls used form encoding and paginated to page2.
    let reqs = mock_http.snapshot();
    let users_list_reqs: Vec<&RecordedRequest> =
        reqs.iter().filter(|r| r.path == "/users.list").collect();
    assert!(
        users_list_reqs.len() >= 2,
        "expected paginated users.list calls, got: {users_list_reqs:?}"
    );
    for r in &users_list_reqs {
        assert!(
            r.content_type
                .to_ascii_lowercase()
                .contains("application/x-www-form-urlencoded"),
            "{r:?}"
        );
    }
    assert!(users_list_reqs
        .iter()
        .any(|r| r.body.contains("cursor=page2")));

    // 2. Curated Alice card MUST keep role, preferences, notes, AND ## Private Notes untouched!
    let alice = brain
        .get_contact(OWNER_ID, &CallerScope::OwnerPrivate)
        .unwrap()
        .unwrap();
    assert_eq!(alice.username.as_deref(), Some("alice_synced"));
    assert_eq!(alice.display_name.as_deref(), Some("Alice Lin"));
    assert_eq!(alice.timezone.as_deref(), Some("Asia/Tokyo"));
    assert_eq!(
        alice.role.as_deref(),
        Some("Curated Principal SRE"),
        "roster sync MUST NOT overwrite human-curated role!"
    );
    assert_eq!(
        alice.preferences.as_deref(),
        Some("Prefers 3-bullet summaries")
    );
    assert_eq!(
        alice.notes.as_deref(),
        Some("Leads core platform reliability.")
    );
    assert_eq!(
        alice.private_notes.as_deref(),
        Some("Owner private 1:1 note PRIVATE_COACHING_XYZ.")
    );

    // Brand-new Bob gets Slack title as initial role; bots/deleted/USLACKBOT are skipped.
    let bob = brain
        .get_contact(PEER_ID, &CallerScope::OwnerPrivate)
        .unwrap()
        .unwrap();
    assert_eq!(bob.username.as_deref(), Some("bob"));
    assert_eq!(bob.role.as_deref(), Some("Backend Engineer"));
    assert_eq!(bob.timezone.as_deref(), Some("America/New_York"));
    assert!(brain
        .get_contact("U0BOT999999", &CallerScope::OwnerPrivate)
        .unwrap()
        .is_none());
    assert!(brain
        .get_contact("USLACKBOT", &CallerScope::OwnerPrivate)
        .unwrap()
        .is_none());
    assert!(brain
        .get_contact("U0999999999", &CallerScope::OwnerPrivate)
        .unwrap()
        .is_none());

    // 3. Lazy enrichment ("先响应、后建档"): unknown user LAZY_USER_ID dispatches immediately
    //    without waiting 600ms for `users.info`, then gets enriched on `SocketEvent::Idle`.
    let worker_home = moss::home::worker_home_dir(&env.state(), CHAN_ALPHA_ID).unwrap();
    let t_send = Instant::now();
    tx_ws
        .send(
            json!({
                "type": "events_api",
                "envelope_id": "env-lazy-1",
                "payload": {
                    "team_id": TEAM_ID,
                    "event": {
                        "type": "app_mention",
                        "channel": CHAN_ALPHA_ID,
                        "channel_type": "channel",
                        "user": LAZY_USER_ID,
                        "ts": "1733001001.000100",
                        "text": "<@U0BOT12345> quick check first"
                    }
                }
            })
            .to_string(),
        )
        .unwrap();

    let first_msg = wait_until(Duration::from_secs(5), || {
        inbox::waiting(&worker_home)
            .into_iter()
            .filter_map(|(_, m)| m)
            .find(|m| m.text.contains("quick check first"))
    });
    let dispatch_elapsed = t_send.elapsed();
    assert!(
        dispatch_elapsed < Duration::from_millis(500),
        "inbound dispatch blocked on slow 600ms users.info ({dispatch_elapsed:?})"
    );
    assert!(
        first_msg.text.contains(&format!("user:{LAZY_USER_ID}")),
        "first message should dispatch immediately with raw ID: {}",
        first_msg.text
    );

    // Wait for Idle tick to drain lazy `users.info` enrichment into `contacts/`.
    let charlie = wait_until(Duration::from_secs(10), || {
        brain
            .get_contact(LAZY_USER_ID, &CallerScope::OwnerPrivate)
            .ok()
            .flatten()
            .filter(|c| c.username.as_deref() == Some("charlie"))
    });
    assert_eq!(charlie.display_name.as_deref(), Some("Charlie Park"));

    // Next message from Charlie now carries his enriched human label immediately!
    tx_ws
        .send(
            json!({
                "type": "events_api",
                "envelope_id": "env-lazy-2",
                "payload": {
                    "team_id": TEAM_ID,
                    "event": {
                        "type": "app_mention",
                        "channel": CHAN_ALPHA_ID,
                        "channel_type": "channel",
                        "user": LAZY_USER_ID,
                        "ts": "1733001002.000100",
                        "text": "<@U0BOT12345> second check after enrich"
                    }
                }
            })
            .to_string(),
        )
        .unwrap();

    let second_msg = wait_until(Duration::from_secs(5), || {
        inbox::waiting(&worker_home)
            .into_iter()
            .filter_map(|(_, m)| m)
            .find(|m| m.text.contains("second check after enrich"))
    });
    assert!(
        second_msg
            .text
            .contains(&format!("Charlie Park (@charlie) [{LAZY_USER_ID}]")),
        "second message must include enriched speaker label: {}",
        second_msg.text
    );

    drop(tx_ws);
}

// ===========================================================================
// Mutation Red-Signal 3: Topic, Roles & Thread History Without Cross-Channel Leak
// ===========================================================================

#[test]
fn channel_context_injects_topic_role_and_thread_history_without_cross_channel_leak() {
    let env = IsolatedEnv::new();
    env.write_config(&[CHAN_ALPHA_ID, CHAN_BETA_ID], Some(false));

    let brain = Brain::open(&moss::home_dir(&env.state())).unwrap();
    brain.init().unwrap();
    brain
        .set_channel_role(
            CHAN_ALPHA_ID,
            "Act as concise SRE responder for ops-prod. ROLE_ALPHA_UNIQUE",
        )
        .unwrap();
    brain
        .set_channel_role(
            CHAN_BETA_ID,
            "Act as confidential launch planner for launch-beta. ROLE_BETA_UNIQUE",
        )
        .unwrap();

    // Build a 22-message prior thread + current message to verify 20-msg cap & secret redaction.
    let thread_root = "1733005000.000100";
    let current_ts = "1733005000.000230";
    let mut thread_msgs = Vec::new();
    for i in 1..=22u32 {
        let ts = format!("1733005000.{:06}", 100 + i);
        let text = if i == 21 {
            concat!(
                "Token leaked xox",
                "b-9999999999-leaksecret12345 in pod log"
            )
            .to_string()
        } else {
            format!("Prior thread message #{i:02}")
        };
        thread_msgs.push(json!({
            "ts": ts,
            "user": if i % 2 == 0 { PEER_ID } else { OWNER_ID },
            "text": text
        }));
    }
    // Include current inbound message in mock replies to prove it is excluded from backfill.
    thread_msgs.push(json!({
        "ts": current_ts,
        "user": PEER_ID,
        "text": "<@U0BOT12345> summarize the 502 spike"
    }));

    let mut replies = HashMap::new();
    replies.insert((CHAN_ALPHA_ID.into(), thread_root.into()), thread_msgs);

    let mock_state = MockSlackState {
        channels: default_channels(),
        replies,
        lazy_user_delay: Duration::ZERO,
    };
    let (mock_http, tx_ws, _ws_connected, _guard) = spawn_bridge_daemon(&env, mock_state);

    // Wait for initial channel sync to persist both `channels/<cid>.md` files.
    wait_until(Duration::from_secs(10), || {
        let a = brain
            .get_channel_meta(CHAN_ALPHA_ID, &CallerScope::Channel(CHAN_ALPHA_ID.into()))
            .ok()
            .flatten()
            .filter(|m| m.is_member == Some(true) && m.topic.is_some());
        let b = brain
            .get_channel_meta(CHAN_BETA_ID, &CallerScope::Channel(CHAN_BETA_ID.into()))
            .ok()
            .flatten()
            .filter(|m| m.is_member == Some(true) && m.topic.is_some());
        a.zip(b)
    });

    // 1. Mid-thread @mention in ALPHA channel -> must inject #ops-prod, Topic, Purpose,
    //    ALPHA role, Bob's human label, and <=20 prior messages (with redaction & zero BETA leak).
    tx_ws
        .send(
            json!({
                "type": "events_api",
                "envelope_id": "env-alpha-mid",
                "payload": {
                    "team_id": TEAM_ID,
                    "event": {
                        "type": "app_mention",
                        "channel": CHAN_ALPHA_ID,
                        "channel_type": "channel",
                        "user": PEER_ID,
                        "ts": current_ts,
                        "thread_ts": thread_root,
                        "text": "<@U0BOT12345> summarize the 502 spike"
                    }
                }
            })
            .to_string(),
        )
        .unwrap();

    let alpha_home = moss::home::worker_home_dir(&env.state(), CHAN_ALPHA_ID).unwrap();
    let alpha_msg = wait_until(Duration::from_secs(10), || {
        inbox::waiting(&alpha_home)
            .into_iter()
            .filter_map(|(_, m)| m)
            .find(|m| m.text.contains("summarize the 502 spike"))
    });

    let t = &alpha_msg.text;
    assert!(
        t.contains(&format!("channel:{CHAN_ALPHA_ID} (#ops-prod)")),
        "{t}"
    );
    assert!(t.contains(&format!("Bob (@bob) [{PEER_ID}]")), "{t}");
    assert!(t.contains("Topic: Q4 Prod Stability ALPHA_TOPIC"), "{t}");
    assert!(
        t.contains("Purpose: Production ops triage ALPHA_PURPOSE"),
        "{t}"
    );
    assert!(
        t.contains("Channel Role:\nAct as concise SRE responder for ops-prod. ROLE_ALPHA_UNIQUE"),
        "{t}"
    );
    assert!(t.contains("[Thread History ("), "{t}");
    assert!(t.contains("Alice Lin: "), "{t}");
    assert!(t.contains("Prior thread message #22"), "{t}");
    assert!(
        !t.contains("leaksecret12345"),
        "secret leaked into prompt: {t}"
    );
    assert!(t.contains("[REDACTED]"), "{t}");
    // Prior message #01 was pushed out by the 20-message cap (23 msgs -> last 20 -> #04..#22 + current excluded = 19).
    assert!(
        !t.contains("Prior thread message #01"),
        "history must be capped at 20 messages: {t}"
    );
    // Current message must NOT be duplicated inside `[Thread History]`.
    assert_eq!(
        t.matches("summarize the 502 spike").count(),
        1,
        "current inbound text must not appear twice: {t}"
    );
    // ZERO cross-channel leak from BETA!
    for forbidden in [
        "ROLE_BETA_UNIQUE",
        "BETA_TOPIC",
        "BETA_PURPOSE",
        "#launch-beta",
    ] {
        assert!(
            !t.contains(forbidden),
            "ALPHA prompt leaked BETA `{forbidden}`: {t}"
        );
    }

    // Verify `conversations.replies` used form encoding and T8.5 head-tail fetch limit=40.
    let replies_reqs: Vec<RecordedRequest> = mock_http
        .snapshot()
        .into_iter()
        .filter(|r| r.path == "/conversations.replies")
        .collect();
    assert_eq!(replies_reqs.len(), 1);
    assert!(replies_reqs[0]
        .content_type
        .to_ascii_lowercase()
        .contains("application/x-www-form-urlencoded"));
    assert!(replies_reqs[0].body.contains("limit=40"));

    // 2. Follow-up in the SAME active thread (no @mention) -> must NOT re-fetch replies!
    tx_ws
        .send(
            json!({
                "type": "events_api",
                "envelope_id": "env-alpha-followup",
                "payload": {
                    "team_id": TEAM_ID,
                    "event": {
                        "type": "message",
                        "channel": CHAN_ALPHA_ID,
                        "channel_type": "channel",
                        "user": PEER_ID,
                        "ts": "1733005000.000240",
                        "thread_ts": thread_root,
                        "text": "any update on pod restarts?"
                    }
                }
            })
            .to_string(),
        )
        .unwrap();

    let followup_msg = wait_until(Duration::from_secs(10), || {
        inbox::waiting(&alpha_home)
            .into_iter()
            .filter_map(|(_, m)| m)
            .find(|m| m.text.contains("any update on pod restarts?"))
    });
    assert!(
        !followup_msg.text.contains("[Thread History ("),
        "follow-up in active thread must not re-inject history: {}",
        followup_msg.text
    );
    let replies_count_after = mock_http
        .snapshot()
        .into_iter()
        .filter(|r| r.path == "/conversations.replies")
        .count();
    assert_eq!(
        replies_count_after, 1,
        "conversations.replies must only run on first thread entry"
    );

    // 3. Mention in BETA channel -> receives ONLY BETA topic/role, ZERO ALPHA leak!
    tx_ws
        .send(
            json!({
                "type": "events_api",
                "envelope_id": "env-beta-1",
                "payload": {
                    "team_id": TEAM_ID,
                    "event": {
                        "type": "app_mention",
                        "channel": CHAN_BETA_ID,
                        "channel_type": "channel",
                        "user": OWNER_ID,
                        "ts": "1733006000.000100",
                        "text": "<@U0BOT12345> checklist ready?"
                    }
                }
            })
            .to_string(),
        )
        .unwrap();

    let beta_home = moss::home::worker_home_dir(&env.state(), CHAN_BETA_ID).unwrap();
    let beta_msg = wait_until(Duration::from_secs(10), || {
        inbox::waiting(&beta_home)
            .into_iter()
            .filter_map(|(_, m)| m)
            .find(|m| m.text.contains("checklist ready?"))
    });
    let bt = &beta_msg.text;
    assert!(
        bt.contains(&format!("channel:{CHAN_BETA_ID} (#launch-beta)")),
        "{bt}"
    );
    assert!(bt.contains("Topic: Confidential Beta BETA_TOPIC"), "{bt}");
    assert!(
        bt.contains("Purpose: Launch readiness BETA_PURPOSE"),
        "{bt}"
    );
    assert!(bt.contains("ROLE_BETA_UNIQUE"), "{bt}");
    for forbidden in [
        "ROLE_ALPHA_UNIQUE",
        "ALPHA_TOPIC",
        "ALPHA_PURPOSE",
        "#ops-prod",
    ] {
        assert!(
            !bt.contains(forbidden),
            "BETA prompt leaked ALPHA `{forbidden}`: {bt}"
        );
    }

    drop(tx_ws);
}

// ===========================================================================
// Topic Change Events + `join_intro` Config Gating
// ===========================================================================

#[test]
fn topic_change_event_updates_channel_cache_and_join_intro_respects_config() {
    // Part A: `join_intro` omitted (defaults to false) -> no intro post; `channel_topic` updates disk cache without forwarding.
    {
        let env = IsolatedEnv::new();
        env.write_config(&[CHAN_ALPHA_ID], None);
        let brain = Brain::open(&moss::home_dir(&env.state())).unwrap();
        brain.init().unwrap();

        let mock_state = MockSlackState {
            channels: default_channels(),
            replies: HashMap::new(),
            lazy_user_delay: Duration::ZERO,
        };
        let (mock_http, tx_ws, _ws_connected, _guard) = spawn_bridge_daemon(&env, mock_state);

        // Wait for initial sync.
        wait_until(Duration::from_secs(10), || {
            brain
                .get_channel_meta(CHAN_ALPHA_ID, &CallerScope::Channel(CHAN_ALPHA_ID.into()))
                .ok()
                .flatten()
                .filter(|m| m.is_member == Some(true) && m.topic.is_some())
        });

        // Bot joins whitelisted channel while `join_intro = false` -> MUST NOT post intro!
        tx_ws
            .send(
                json!({
                    "type": "events_api",
                    "envelope_id": "env-join-disabled",
                    "payload": {
                        "team_id": TEAM_ID,
                        "event": {
                            "type": "member_joined_channel",
                            "user": BOT_USER_ID,
                            "channel": CHAN_ALPHA_ID,
                            "channel_type": "C"
                        }
                    }
                })
                .to_string(),
            )
            .unwrap();

        // Update topic in mock server, then send `channel_topic` event.
        mock_http
            .state
            .lock()
            .unwrap()
            .channels
            .get_mut(CHAN_ALPHA_ID)
            .unwrap()
            .topic = "Updated Incident Topic v9".into();

        tx_ws
            .send(
                json!({
                    "type": "events_api",
                    "envelope_id": "env-topic-update",
                    "payload": {
                        "team_id": TEAM_ID,
                        "event": {
                            "type": "message",
                            "subtype": "channel_topic",
                            "channel": CHAN_ALPHA_ID,
                            "channel_type": "channel",
                            "user": OWNER_ID,
                            "topic": "Updated Incident Topic v9",
                            "text": "<@U0123456789> set the channel topic: Updated Incident Topic v9",
                            "ts": "1733007000.000100"
                        }
                    }
                })
                .to_string(),
            )
            .unwrap();

        // Wait for `channels/C0123456789.md` to reflect the updated topic.
        let updated = wait_until(Duration::from_secs(10), || {
            brain
                .get_channel_meta(CHAN_ALPHA_ID, &CallerScope::Channel(CHAN_ALPHA_ID.into()))
                .ok()
                .flatten()
                .filter(|m| m.topic.as_deref() == Some("Updated Incident Topic v9"))
        });
        assert_eq!(updated.name, "ops-prod");

        // Verify `channel_topic` was NOT forwarded as a chat message and `join_intro=false` posted nothing!
        let worker_home = moss::home::worker_home_dir(&env.state(), CHAN_ALPHA_ID).unwrap();
        assert_eq!(
            inbox::count(&worker_home),
            0,
            "channel_topic must never enqueue as a Moss prompt"
        );
        let posts: Vec<RecordedRequest> = mock_http
            .snapshot()
            .into_iter()
            .filter(|r| r.path == "/chat.postMessage")
            .collect();
        assert!(
            posts.is_empty(),
            "join_intro=false must not post an intro message: {posts:?}"
        );

        drop(tx_ws);
    }

    // Part B: `join_intro = true` -> posts brief intro ONLY for bot on whitelisted channel.
    {
        let env = IsolatedEnv::new();
        env.write_config(&[CHAN_ALPHA_ID], Some(true));

        let mock_state = MockSlackState {
            channels: default_channels(),
            replies: HashMap::new(),
            lazy_user_delay: Duration::ZERO,
        };
        let (mock_http, tx_ws, _ws_connected, _guard) = spawn_bridge_daemon(&env, mock_state);

        // 1. Unwhitelisted channel -> must NOT post intro!
        tx_ws
            .send(
                json!({
                    "type": "events_api",
                    "envelope_id": "env-join-unlisted",
                    "payload": {
                        "team_id": TEAM_ID,
                        "event": {
                            "type": "member_joined_channel",
                            "user": BOT_USER_ID,
                            "channel": CHAN_UNLISTED_ID,
                            "channel_type": "C"
                        }
                    }
                })
                .to_string(),
            )
            .unwrap();

        // 2. Non-bot user joining whitelisted channel -> must NOT post intro!
        tx_ws
            .send(
                json!({
                    "type": "events_api",
                    "envelope_id": "env-join-other-user",
                    "payload": {
                        "team_id": TEAM_ID,
                        "event": {
                            "type": "member_joined_channel",
                            "user": PEER_ID,
                            "channel": CHAN_ALPHA_ID,
                            "channel_type": "C"
                        }
                    }
                })
                .to_string(),
            )
            .unwrap();

        // 3. Bot joining whitelisted channel -> MUST post exactly one brief intro!
        tx_ws
            .send(
                json!({
                    "type": "events_api",
                    "envelope_id": "env-join-allowed",
                    "payload": {
                        "team_id": TEAM_ID,
                        "event": {
                            "type": "member_joined_channel",
                            "user": BOT_USER_ID,
                            "channel": CHAN_ALPHA_ID,
                            "channel_type": "C"
                        }
                    }
                })
                .to_string(),
            )
            .unwrap();

        let intro_post = wait_until(Duration::from_secs(10), || {
            mock_http
                .snapshot()
                .into_iter()
                .find(|r| r.path == "/chat.postMessage")
        });
        let parsed: Value = serde_json::from_str(&intro_post.body).unwrap();
        assert_eq!(parsed["channel"], CHAN_ALPHA_ID);
        assert!(parsed.get("thread_ts").is_none());
        let intro_text = parsed["text"].as_str().unwrap();
        assert!(intro_text.contains("Moss"), "{intro_text}");

        // Verify still only 1 post (unlisted & non-bot joins produced zero posts).
        std::thread::sleep(Duration::from_millis(200));
        let all_posts: Vec<RecordedRequest> = mock_http
            .snapshot()
            .into_iter()
            .filter(|r| r.path == "/chat.postMessage")
            .collect();
        assert_eq!(
            all_posts.len(),
            1,
            "expected exactly 1 join intro: {all_posts:?}"
        );

        drop(tx_ws);
    }
}

// ===========================================================================
// Phase 2 Manifest Scope Invariant: 18 sorted bot scopes (P1 14 + files/canvas 3 + reactions:read)
// ===========================================================================

#[test]
fn manifest_includes_phase2_oauth_scopes_and_preserves_existing() {
    let v = manifest::manifest_value();
    let scopes: Vec<&str> = v["oauth_config"]["scopes"]["bot"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert_eq!(
        scopes.len(),
        18,
        "Phase 2 manifest must contain exact 18 bot scopes (14 P1 + files/canvas 3 + reactions:read): {scopes:?}"
    );
    assert!(
        scopes.windows(2).all(|w| w[0] < w[1]),
        "manifest bot scopes must be sorted alphabetically: {scopes:?}"
    );
    for required in [
        "users:read",
        "channels:read",
        "groups:read",
        "channels:history",
        "groups:history",
        "im:history",
        "canvases:write",
        "files:read",
        "files:write",
        "reactions:read",
    ] {
        assert!(
            scopes.contains(&required),
            "required scope `{required}` must be present in manifest"
        );
    }
}
