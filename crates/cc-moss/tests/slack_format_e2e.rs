//! End-to-end tests for T1.3 (1.5s Burst Coalescing, Truthful `:eyes:` / Assistant Status
//! Lifecycle, Native Block Kit `markdown`/`table`/Marker Rendering, `invalid_blocks` Fallback,
//! `[[react:]]`, and Translated Reply Button Callbacks):
//! - `burst_merges_rapid_messages_and_caps_overflow`
//! - `status_and_eyes_cleared_before_reply_and_on_silent_or_timeout` (mutation red-signal #1)
//! - `native_blockkit_markdown_table_markers_and_invalid_blocks_fallback`
//!
//! 100% isolated: temporary `HOME` / `CC_MOSS_STATE_DIR` / `CC_MOSS_CONFIG`,
//! loopback HTTP/WS mock servers, `FileSecretStore`, `FORBID_KEYCHAIN_ENV=1`,
//! `[moss] enabled = false`, synthetic IDs only.

mod common;

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use moss_core::moss::{self, chat, home, inbox};
use moss_core::slack::blockkit;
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
const OWNER_DM_ID: &str = "D0123456789";
const CHAN_ID: &str = "C0123456789";

#[derive(Debug, Clone)]
struct RecordedRequest {
    path: String,
    content_type: String,
    body: String,
}

impl RecordedRequest {
    fn json_body(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or(Value::Null)
    }
}

struct MockSlackHttp {
    base_url: String,
    requests: Arc<Mutex<Vec<RecordedRequest>>>,
    fail_next_blocks: Arc<AtomicBool>,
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
        let fail_next_blocks = Arc::new(AtomicBool::new(false));
        let fail_bg = Arc::clone(&fail_next_blocks);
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
                        let is_json = req
                            .content_type
                            .to_ascii_lowercase()
                            .contains("application/json");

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
                                    "id": CHAN_ID,
                                    "name": "ops-demo",
                                    "is_private": false,
                                    "is_member": true,
                                    "num_members": 4,
                                    "topic": {"value": "Ops triage"},
                                    "purpose": {"value": "Ops coordination"}
                                }],
                                "response_metadata": {"next_cursor": ""}
                            }),
                            "/conversations.info" => {
                                if req.body.contains(CHAN_ID) {
                                    json!({
                                        "ok": true,
                                        "channel": {
                                            "id": CHAN_ID,
                                            "name": "ops-demo",
                                            "is_private": false,
                                            "is_member": true,
                                            "num_members": 4,
                                            "topic": {"value": "Ops triage"},
                                            "purpose": {"value": "Ops coordination"}
                                        }
                                    })
                                } else {
                                    json!({"ok": false, "error": "channel_not_found"})
                                }
                            }
                            "/conversations.members" => {
                                if req.body.contains(CHAN_ID) {
                                    json!({
                                        "ok": true,
                                        "members": [BOT_USER_ID, OWNER_ID, PEER_ID],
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
                            "/conversations.open" => json!({
                                "ok": true,
                                "channel": {"id": OWNER_DM_ID}
                            }),
                            "/reactions.add"
                            | "/reactions.remove"
                            | "/assistant.threads.setStatus" => {
                                if !is_json {
                                    json!({"ok": false, "error": "expected_json"})
                                } else {
                                    json!({"ok": true})
                                }
                            }
                            "/chat.postMessage" => {
                                let parsed: Value =
                                    serde_json::from_str(&req.body).unwrap_or(Value::Null);
                                if parsed.get("blocks").is_some()
                                    && fail_bg.swap(false, Ordering::SeqCst)
                                {
                                    json!({"ok": false, "error": "invalid_blocks"})
                                } else {
                                    let ts = format!("1733090000.{post_seq:06}");
                                    post_seq += 1;
                                    let ch = parsed
                                        .get("channel")
                                        .and_then(Value::as_str)
                                        .unwrap_or(OWNER_DM_ID);
                                    json!({"ok": true, "channel": ch, "ts": ts})
                                }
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
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });

        Self {
            base_url: format!("http://{addr}"),
            requests,
            fail_next_blocks,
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

    fn write_config(&self) {
        std::fs::write(
            self.config(),
            format!(
                "[moss]\nenabled = false\nmode = \"steward\"\n\n\
                 [slack]\nenabled = true\nowner_user_id = \"{OWNER_ID}\"\n\
                 allow_dm = true\nallowed_user_ids = [\"{PEER_ID}\"]\n\
                 allowed_channel_ids = [\"{CHAN_ID}\"]\n\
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
        let moss_home = moss::home_dir(&self.state());
        moss_core::brain::channels::upsert_channel_roles(
            &moss_home,
            CHAN_ID,
            &[PEER_ID.to_string()],
            &[],
            Some(OWNER_ID),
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
    extra_env: &[(&str, &str)],
) -> (MockSlackHttp, std::sync::mpsc::Sender<String>, DaemonGuard) {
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
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        let _ = ws.close(None);
    });

    let mock_http = MockSlackHttp::start(ws_url);
    let mut cmd = common::bin();
    cmd.env("HOME", env.home())
        .env("CC_MOSS_STATE_DIR", env.state())
        .env("CC_MOSS_CONFIG", env.config())
        .env(TEST_SECRETS_FILE_ENV, env.secrets_file())
        .env(FORBID_KEYCHAIN_ENV, "1")
        .env(
            moss_core::slack::api::TEST_API_BASE_ENV,
            &mock_http.base_url,
        );
    for (k, v) in extra_env {
        cmd.env(k, v);
    }
    let child = cmd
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
        DaemonGuard {
            child,
            ws_stop,
            ws_thread: Some(ws_thread),
        },
    )
}

fn is_top_level_dm_post(r: &RecordedRequest) -> bool {
    let body = r.json_body();
    r.path == "/chat.postMessage"
        && body["channel"] == OWNER_DM_ID
        && body.get("thread_ts").is_none_or(Value::is_null)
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

fn send_dm(
    tx_ws: &std::sync::mpsc::Sender<String>,
    env_id: &str,
    ts: &str,
    thread_ts: Option<&str>,
    text: &str,
) {
    let mut event = json!({
        "type": "message",
        "channel": OWNER_DM_ID,
        "channel_type": "im",
        "user": OWNER_ID,
        "ts": ts,
        "text": text,
    });
    if let Some(root) = thread_ts {
        event["thread_ts"] = json!(root);
    }
    tx_ws
        .send(
            json!({
                "type": "events_api",
                "envelope_id": env_id,
                "payload": {
                    "team_id": TEAM_ID,
                    "event": event,
                }
            })
            .to_string(),
        )
        .unwrap();
}

// ===========================================================================
// 1. Burst Coalescing, Distinct User Separation, 20-Item Cap, & `!stop` Cancel
// ===========================================================================

#[test]
fn burst_merges_rapid_messages_and_caps_overflow() {
    common::debug_only();
    let env = IsolatedEnv::new();
    env.write_config();
    let (mock_http, tx_ws, _guard) =
        spawn_bridge_daemon(&env, &[("CC_MOSS_SLACK_BURST_MS", "300")]);

    let owner_home = moss::home_dir(&env.state());

    // A. Same user sends 2 rapid DM messages in the same thread 40ms apart -> single merged inbox item.
    let dm_root = "1733100000.000100";
    send_dm(&tx_ws, "env-b1", dm_root, None, "first half");
    std::thread::sleep(Duration::from_millis(40));
    send_dm(
        &tx_ws,
        "env-b2",
        "1733100000.000200",
        Some(dm_root),
        "second half",
    );

    let merged = wait_until(Duration::from_secs(10), || {
        inbox::waiting(&owner_home)
            .into_iter()
            .filter_map(|(_, m)| m)
            .find(|m| m.text.contains("first half"))
    });
    assert!(
        merged.text.contains("first half\nsecond half"),
        "expected coalesced text, got: {}",
        merged.text
    );
    assert_eq!(
        inbox::count(&owner_home),
        1,
        "rapid same-user messages must coalesce into ONE inbox turn"
    );

    // Exactly one `:eyes:` added on the first message of the burst.
    let eyes_for_dm: Vec<_> = mock_http
        .snapshot()
        .into_iter()
        .filter(|r| {
            if r.path != "/reactions.add" {
                return false;
            }
            let v = r.json_body();
            v["channel"] == OWNER_DM_ID && v["name"] == "eyes"
        })
        .collect();
    assert_eq!(eyes_for_dm.len(), 1);
    assert_eq!(eyes_for_dm[0].json_body()["timestamp"], dm_root);

    // B. Distinct users posting rapidly in the SAME channel thread NEVER coalesce.
    let ch_root = "1733100100.000100";
    tx_ws
        .send(
            json!({
                "type": "events_api",
                "envelope_id": "env-ch-u1",
                "payload": {
                    "team_id": TEAM_ID,
                    "event": {
                        "type": "app_mention",
                        "channel": CHAN_ID,
                        "channel_type": "channel",
                        "user": OWNER_ID,
                        "ts": ch_root,
                        "text": format!("<@{BOT_USER_ID}> owner check")
                    }
                }
            })
            .to_string(),
        )
        .unwrap();
    std::thread::sleep(Duration::from_millis(40));
    tx_ws
        .send(
            json!({
                "type": "events_api",
                "envelope_id": "env-ch-u2",
                "payload": {
                    "team_id": TEAM_ID,
                    "event": {
                        "type": "message",
                        "channel": CHAN_ID,
                        "channel_type": "channel",
                        "user": PEER_ID,
                        "ts": "1733100100.000200",
                        "thread_ts": ch_root,
                        "text": "peer follow-up"
                    }
                }
            })
            .to_string(),
        )
        .unwrap();

    let worker_home = home::worker_home_dir(&env.state(), CHAN_ID).unwrap();
    wait_until(Duration::from_secs(10), || {
        (inbox::count(&worker_home) >= 2).then_some(())
    });
    let worker_msgs: Vec<String> = inbox::waiting(&worker_home)
        .into_iter()
        .filter_map(|(_, m)| m.map(|x| x.text))
        .collect();
    assert_eq!(worker_msgs.len(), 2);
    assert!(worker_msgs
        .iter()
        .any(|t| t.contains("owner check") && !t.contains("peer follow-up")));
    assert!(worker_msgs
        .iter()
        .any(|t| t.contains("peer follow-up") && !t.contains("owner check")));

    // C. Overflow > 20 rapid messages in one burst drops excess and emits explicit omission notice.
    let overflow_root = "1733100200.000001";
    for i in 1..=22usize {
        let ts = format!("1733100200.{i:06}");
        let thread = (i > 1).then_some(overflow_root);
        send_dm(
            &tx_ws,
            &format!("env-ov-{i}"),
            &ts,
            thread,
            &format!("burst-{i}"),
        );
        std::thread::sleep(Duration::from_millis(10));
    }

    let overflow_msg = wait_until(Duration::from_secs(10), || {
        inbox::waiting(&owner_home)
            .into_iter()
            .filter_map(|(_, m)| m)
            .find(|m| m.text.contains("burst-1\n"))
    });
    assert!(overflow_msg.text.contains("burst-20"));
    assert!(!overflow_msg.text.contains("burst-21"));
    assert!(
        overflow_msg.text.contains("2 rapid messages omitted"),
        "missing omission notice: {}",
        overflow_msg.text
    );

    // D. `!stop` arriving BEFORE burst flushes cancels the buffered burst and clears `:eyes:`.
    let stop_root = "1733100300.000100";
    tx_ws
        .send(
            json!({
                "type": "events_api",
                "envelope_id": "env-stop-msg",
                "payload": {
                    "team_id": TEAM_ID,
                    "event": {
                        "type": "app_mention",
                        "channel": CHAN_ID,
                        "channel_type": "channel",
                        "user": PEER_ID,
                        "ts": stop_root,
                        "text": format!("<@{BOT_USER_ID}> cancel before flush")
                    }
                }
            })
            .to_string(),
        )
        .unwrap();
    wait_until(Duration::from_secs(5), || {
        mock_http
            .snapshot()
            .into_iter()
            .find(|r| r.path == "/reactions.add" && r.json_body()["timestamp"] == stop_root)
    });
    tx_ws
        .send(
            json!({
                "type": "events_api",
                "envelope_id": "env-stop-cmd",
                "payload": {
                    "team_id": TEAM_ID,
                    "event": {
                        "type": "message",
                        "channel": CHAN_ID,
                        "channel_type": "channel",
                        "user": PEER_ID,
                        "ts": "1733100300.000200",
                        "thread_ts": stop_root,
                        "text": "!stop"
                    }
                }
            })
            .to_string(),
        )
        .unwrap();

    wait_until(Duration::from_secs(5), || {
        mock_http.snapshot().into_iter().find(|r| {
            r.path == "/reactions.remove"
                && r.json_body()["timestamp"] == stop_root
                && r.json_body()["name"] == "eyes"
        })
    });
    std::thread::sleep(Duration::from_millis(450));
    assert!(
        inbox::waiting(&worker_home)
            .into_iter()
            .filter_map(|(_, m)| m)
            .all(|m| !m.text.contains("cancel before flush")),
        "cancelled burst must never enter worker inbox"
    );

    drop(tx_ws);
}

#[test]
fn top_level_dm_burst_merges_without_thread_ts() {
    common::debug_only();
    let env = IsolatedEnv::new();
    env.write_config();
    let (mock_http, tx_ws, _guard) =
        spawn_bridge_daemon(&env, &[("CC_MOSS_SLACK_BURST_MS", "300")]);

    let owner_home = moss::home_dir(&env.state());

    // Two rapid top-level DM messages BOTH with NO `thread_ts` -> ONE inbox message, ONE `:eyes:`.
    let ts1 = "1733150000.000100";
    let ts2 = "1733150000.000200";
    send_dm(&tx_ws, "env-top-dm-1", ts1, None, "top level part one");
    std::thread::sleep(Duration::from_millis(40));
    send_dm(&tx_ws, "env-top-dm-2", ts2, None, "top level part two");

    let merged = wait_until(Duration::from_secs(10), || {
        inbox::waiting(&owner_home)
            .into_iter()
            .filter_map(|(_, m)| m)
            .find(|m| m.text.contains("top level part one"))
    });
    assert!(
        merged
            .text
            .contains("top level part one\ntop level part two"),
        "rapid top-level DMs without thread_ts must coalesce: {}",
        merged.text
    );
    assert_eq!(
        inbox::count(&owner_home),
        1,
        "rapid top-level DMs must coalesce into ONE inbox turn"
    );

    let eyes_for_dm: Vec<_> = mock_http
        .snapshot()
        .into_iter()
        .filter(|r| {
            if r.path != "/reactions.add" {
                return false;
            }
            let v = r.json_body();
            v["channel"] == OWNER_DM_ID && v["name"] == "eyes"
        })
        .collect();
    assert_eq!(
        eyes_for_dm.len(),
        1,
        "expected exactly ONE :eyes: reaction on the first top-level DM"
    );
    assert_eq!(eyes_for_dm[0].json_body()["timestamp"], ts1);

    // Reply anchors cleanly in-thread to `first_ts` (`ts1`).
    chat::append(
        &owner_home,
        &chat::Line {
            reply_to: Some(merged.id),
            ..chat::Line::message(
                &inbox::new_id(now_ms()),
                &rfc3339(now_ms()),
                chat::FROM_MOSS,
                "Got both parts.",
            )
        },
    )
    .unwrap();
    wait_until(Duration::from_secs(10), || {
        mock_http
            .snapshot()
            .into_iter()
            .find(|r| is_top_level_dm_post(r) && r.json_body()["text"] == "Got both parts.")
    });

    // Top-level DM `!stop` cancels a buffered top-level DM burst before it flushes.
    let stop_ts = "1733150100.000100";
    send_dm(&tx_ws, "env-top-dm-3", stop_ts, None, "cancel top-level dm");
    wait_until(Duration::from_secs(5), || {
        mock_http
            .snapshot()
            .into_iter()
            .find(|r| r.path == "/reactions.add" && r.json_body()["timestamp"] == stop_ts)
    });
    send_dm(
        &tx_ws,
        "env-top-dm-stop",
        "1733150100.000200",
        None,
        "!stop",
    );
    wait_until(Duration::from_secs(5), || {
        mock_http.snapshot().into_iter().find(|r| {
            r.path == "/reactions.remove"
                && r.json_body()["timestamp"] == stop_ts
                && r.json_body()["name"] == "eyes"
        })
    });
    std::thread::sleep(Duration::from_millis(450));
    assert!(
        inbox::waiting(&owner_home)
            .into_iter()
            .filter_map(|(_, m)| m)
            .all(|m| !m.text.contains("cancel top-level dm")),
        "cancelled top-level DM burst must never enter Owner inbox"
    );

    drop(tx_ws);
}

// ===========================================================================
// 2. Mutation Red-Signal #1: Strict Cleanup Order (Normal, React-Only, Silent, Timeout)
// ===========================================================================

#[test]
fn status_and_eyes_cleared_before_reply_and_on_silent_or_timeout() {
    common::debug_only();
    let env = IsolatedEnv::new();
    env.write_config();
    let (mock_http, tx_ws, _guard) = spawn_bridge_daemon(
        &env,
        &[
            ("CC_MOSS_SLACK_BURST_MS", "0"),
            ("CC_MOSS_SLACK_REPLY_TIMEOUT_MS", "600"),
            ("CC_MOSS_LANG", "zh"),
        ],
    );

    let owner_home = moss::home_dir(&env.state());

    // Case 1: Normal DM reply -> `:eyes:` removed AND status cleared STRICTLY BEFORE `chat.postMessage`.
    let ts1 = "1733200001.000100";
    send_dm(&tx_ws, "env-ord-1", ts1, None, "cluster status?");
    let msg_id_1 = wait_until(Duration::from_secs(10), || {
        inbox::waiting(&owner_home)
            .into_iter()
            .filter_map(|(_, m)| m)
            .find(|m| m.text.contains("cluster status?"))
            .map(|m| m.id)
    });

    // Verify immediate accept indicators (`:eyes:` + `"思考中…"`).
    wait_until(Duration::from_secs(5), || {
        let reqs = mock_http.snapshot();
        let has_eyes = reqs.iter().any(|r| {
            r.path == "/reactions.add"
                && r.json_body()["timestamp"] == ts1
                && r.json_body()["name"] == "eyes"
        });
        let has_status = reqs.iter().any(|r| {
            r.path == "/assistant.threads.setStatus"
                && r.json_body()["thread_ts"] == ts1
                && r.json_body()["status"] == "思考中…"
        });
        (has_eyes && has_status).then_some(())
    });

    // Append Moss reply.
    chat::append(
        &owner_home,
        &chat::Line {
            reply_to: Some(msg_id_1),
            ..chat::Line::message(
                &inbox::new_id(now_ms()),
                &rfc3339(now_ms()),
                chat::FROM_MOSS,
                "All pods are healthy.",
            )
        },
    )
    .unwrap();

    wait_until(Duration::from_secs(10), || {
        mock_http
            .snapshot()
            .into_iter()
            .find(|r| is_top_level_dm_post(r) && r.json_body()["text"] == "All pods are healthy.")
    });

    // Assert exact chronological ordering for ts1!
    let reqs = mock_http.snapshot();
    let idx_eyes_add = reqs
        .iter()
        .position(|r| {
            r.path == "/reactions.add"
                && r.json_body()["timestamp"] == ts1
                && r.json_body()["name"] == "eyes"
        })
        .expect("reactions.add(eyes) missing");
    let idx_status_set = reqs
        .iter()
        .position(|r| {
            r.path == "/assistant.threads.setStatus"
                && r.json_body()["thread_ts"] == ts1
                && r.json_body()["status"] == "思考中…"
        })
        .expect("assistant status set missing");
    let idx_eyes_rm = reqs
        .iter()
        .position(|r| {
            r.path == "/reactions.remove"
                && r.json_body()["timestamp"] == ts1
                && r.json_body()["name"] == "eyes"
        })
        .expect("reactions.remove(eyes) missing");
    let idx_status_clr = reqs
        .iter()
        .position(|r| {
            r.path == "/assistant.threads.setStatus"
                && r.json_body()["thread_ts"] == ts1
                && r.json_body()["status"] == ""
        })
        .expect("assistant status clear missing");
    let idx_post = reqs
        .iter()
        .position(|r| is_top_level_dm_post(r) && r.json_body()["text"] == "All pods are healthy.")
        .expect("chat.postMessage missing");

    assert!(idx_eyes_add < idx_eyes_rm, "eyes added before removed");
    assert!(idx_status_set < idx_status_clr, "status set before cleared");
    assert!(
        idx_eyes_rm < idx_post,
        "reactions.remove(eyes) MUST precede chat.postMessage: {idx_eyes_rm} vs {idx_post}"
    );
    assert!(
        idx_status_clr < idx_post,
        "assistant status clear MUST precede chat.postMessage: {idx_status_clr} vs {idx_post}"
    );

    // Case 2: `[[react:white_check_mark]]`-only reply clears eyes & status, adds checkmark, posts 0 text bubbles.
    let ts2 = "1733200002.000100";
    send_dm(&tx_ws, "env-ord-2", ts2, None, "got it thanks");
    let msg_id_2 = wait_until(Duration::from_secs(10), || {
        inbox::waiting(&owner_home)
            .into_iter()
            .filter_map(|(_, m)| m)
            .find(|m| m.text.contains("got it thanks"))
            .map(|m| m.id)
    });
    chat::append(
        &owner_home,
        &chat::Line {
            reply_to: Some(msg_id_2),
            reactions: vec!["white_check_mark".into()],
            ..chat::Line::message(
                &inbox::new_id(now_ms()),
                &rfc3339(now_ms()),
                chat::FROM_MOSS,
                "",
            )
        },
    )
    .unwrap();
    wait_until(Duration::from_secs(10), || {
        mock_http.snapshot().into_iter().find(|r| {
            r.path == "/reactions.add"
                && r.json_body()["timestamp"] == ts2
                && r.json_body()["name"] == "white_check_mark"
        })
    });
    std::thread::sleep(Duration::from_millis(200));
    let reqs2 = mock_http.snapshot();
    assert!(reqs2.iter().any(|r| {
        r.path == "/reactions.remove"
            && r.json_body()["timestamp"] == ts2
            && r.json_body()["name"] == "eyes"
    }));
    assert!(reqs2.iter().any(|r| {
        r.path == "/assistant.threads.setStatus"
            && r.json_body()["thread_ts"] == ts2
            && r.json_body()["status"] == ""
    }));
    assert!(
        reqs2
            .iter()
            .all(|r| !(r.path == "/chat.postMessage" && r.json_body()["thread_ts"] == ts2)),
        "react-only reply must NOT post a text bubble"
    );

    // Case 3: `[[silent]]` reply clears eyes & status and posts 0 text bubbles.
    let ts3 = "1733200003.000100";
    send_dm(&tx_ws, "env-ord-3", ts3, None, "fyi only");
    let msg_id_3 = wait_until(Duration::from_secs(10), || {
        inbox::waiting(&owner_home)
            .into_iter()
            .filter_map(|(_, m)| m)
            .find(|m| m.text.contains("fyi only"))
            .map(|m| m.id)
    });
    chat::append(
        &owner_home,
        &chat::Line {
            reply_to: Some(msg_id_3),
            silent: true,
            ..chat::Line::message(
                &inbox::new_id(now_ms()),
                &rfc3339(now_ms()),
                chat::FROM_MOSS,
                "silent internal acknowledgement",
            )
        },
    )
    .unwrap();
    wait_until(Duration::from_secs(10), || {
        let snap = mock_http.snapshot();
        let rm = snap.iter().any(|r| {
            r.path == "/reactions.remove"
                && r.json_body()["timestamp"] == ts3
                && r.json_body()["name"] == "eyes"
        });
        let clr = snap.iter().any(|r| {
            r.path == "/assistant.threads.setStatus"
                && r.json_body()["thread_ts"] == ts3
                && r.json_body()["status"] == ""
        });
        (rm && clr).then_some(())
    });
    std::thread::sleep(Duration::from_millis(200));
    assert!(
        mock_http
            .snapshot()
            .iter()
            .all(|r| !(r.path == "/chat.postMessage" && r.json_body()["thread_ts"] == ts3)),
        "silent reply must NOT post a text bubble"
    );

    // Case 4: Reply timeout (600ms override) clears `:eyes:` and status STRICTLY BEFORE
    // posting ONE concise L4 recovery notice (never silently vanishing!).
    let ts4 = "1733200004.000100";
    send_dm(&tx_ws, "env-ord-4", ts4, None, "will time out");
    wait_until(Duration::from_secs(5), || {
        mock_http.snapshot().into_iter().find(|r| {
            r.path == "/reactions.add"
                && r.json_body()["timestamp"] == ts4
                && r.json_body()["name"] == "eyes"
        })
    });
    // Do NOT append a reply — wait for the 600ms L4 timeout cleanup + honest notice!
    wait_until(Duration::from_secs(5), || {
        let snap = mock_http.snapshot();
        let rm = snap.iter().any(|r| {
            r.path == "/reactions.remove"
                && r.json_body()["timestamp"] == ts4
                && r.json_body()["name"] == "eyes"
        });
        let clr = snap.iter().any(|r| {
            r.path == "/assistant.threads.setStatus"
                && r.json_body()["thread_ts"] == ts4
                && r.json_body()["status"] == ""
        });
        let noticed = snap
            .iter()
            .skip(
                snap.iter()
                    .position(|r| {
                        r.path == "/reactions.add"
                            && r.json_body()["timestamp"] == ts4
                            && r.json_body()["name"] == "eyes"
                    })
                    .unwrap_or(0),
            )
            .any(is_top_level_dm_post);
        (rm && clr && noticed).then_some(())
    });
    let snap4 = mock_http.snapshot();
    let idx4_add = snap4
        .iter()
        .position(|r| r.path == "/reactions.add" && r.json_body()["timestamp"] == ts4)
        .unwrap();
    let idx4_rm = snap4
        .iter()
        .position(|r| r.path == "/reactions.remove" && r.json_body()["timestamp"] == ts4)
        .unwrap();
    let idx4_post = idx4_add
        + snap4[idx4_add..]
            .iter()
            .position(is_top_level_dm_post)
            .unwrap();
    assert!(
        idx4_rm < idx4_post,
        "L4 timeout must remove :eyes: BEFORE posting recovery notice"
    );

    drop(tx_ws);
}

#[test]
fn failed_delivery_state_clears_indicators_immediately_without_timeout() {
    common::debug_only();
    let env = IsolatedEnv::new();
    env.write_config();
    // Long 60s timeout proves cleanup is driven by the `"failed"` state line, NOT timeout!
    let (mock_http, tx_ws, _guard) = spawn_bridge_daemon(
        &env,
        &[
            ("CC_MOSS_SLACK_BURST_MS", "0"),
            ("CC_MOSS_SLACK_REPLY_TIMEOUT_MS", "60000"),
            ("CC_MOSS_LANG", "zh"),
        ],
    );

    let owner_home = moss::home_dir(&env.state());
    let ts_fail = "1733250001.000100";
    send_dm(&tx_ws, "env-fail-1", ts_fail, None, "delivery fails");
    let msg_id = wait_until(Duration::from_secs(10), || {
        inbox::waiting(&owner_home)
            .into_iter()
            .filter_map(|(_, m)| m)
            .find(|m| m.text.contains("delivery fails"))
            .map(|m| m.id)
    });
    wait_until(Duration::from_secs(5), || {
        let snap = mock_http.snapshot();
        let added = snap.iter().any(|r| {
            r.path == "/reactions.add"
                && r.json_body()["timestamp"] == ts_fail
                && r.json_body()["name"] == "eyes"
        });
        let status = snap.iter().any(|r| {
            r.path == "/assistant.threads.setStatus"
                && r.json_body()["thread_ts"] == ts_fail
                && r.json_body()["status"] == "思考中…"
        });
        (added && status).then_some(())
    });

    chat::append(
        &owner_home,
        &chat::Line::state(&msg_id, &rfc3339(now_ms()), "failed", Some("paste failed")),
    )
    .unwrap();

    wait_until(Duration::from_secs(5), || {
        let snap = mock_http.snapshot();
        let rm = snap.iter().any(|r| {
            r.path == "/reactions.remove"
                && r.json_body()["timestamp"] == ts_fail
                && r.json_body()["name"] == "eyes"
        });
        let clr = snap.iter().any(|r| {
            r.path == "/assistant.threads.setStatus"
                && r.json_body()["thread_ts"] == ts_fail
                && r.json_body()["status"] == ""
        });
        let noticed = snap.iter().any(|r| {
            is_top_level_dm_post(r)
                && r.json_body()["text"].as_str().is_some_and(|t| {
                    (t.contains("刚才没接上这条") || t.contains("Hit a snag"))
                        && !t.contains("paste failed")
                })
        });
        (rm && clr && noticed).then_some(())
    });

    drop(tx_ws);
}

// ===========================================================================
// 3. Native Block Kit Rendering, `invalid_blocks` Retry, & Button Callbacks
// ===========================================================================

#[test]
fn native_blockkit_markdown_table_markers_and_invalid_blocks_fallback() {
    common::debug_only();
    let env = IsolatedEnv::new();
    env.write_config();
    let (mock_http, tx_ws, _guard) = spawn_bridge_daemon(&env, &[("CC_MOSS_SLACK_BURST_MS", "0")]);

    let owner_home = moss::home_dir(&env.state());
    let worker_home = home::worker_home_dir(&env.state(), CHAN_ID).unwrap();

    // Part 1: Native Block Kit `markdown` + `table` + `context` (sessions) + `actions` (buttons/confirm).
    let ts1 = "1733300001.000100";
    send_dm(&tx_ws, "env-bk-1", ts1, None, "show report");
    let msg_id_1 = wait_until(Duration::from_secs(10), || {
        inbox::waiting(&owner_home)
            .into_iter()
            .filter_map(|(_, m)| m)
            .find(|m| m.text.contains("show report"))
            .map(|m| m.id)
    });

    let rich_md = "\
**Deployment Report**

| Service | State |
| --- | --- |
| api | healthy |
| worker | idle |
";
    chat::append(
        &owner_home,
        &chat::Line {
            reply_to: Some(msg_id_1),
            sessions: vec!["SLOTAPI1".into()],
            session_states: [("SLOTAPI1".to_string(), "working".to_string())].into(),
            buttons: vec!["Show details".into(), "Bring back api".into()],
            proposals: vec![chat::Proposal {
                action: "restore".into(),
                slot_id: "SLOTAPI1".into(),
                yes: vec!["Bring back api".into()],
            }],
            ..chat::Line::message("moss-reply-1", &rfc3339(now_ms()), chat::FROM_MOSS, rich_md)
        },
    )
    .unwrap();

    let posted_rich = wait_until(Duration::from_secs(10), || {
        mock_http.snapshot().into_iter().find(|r| {
            is_top_level_dm_post(r)
                && r.json_body()["text"]
                    .as_str()
                    .is_some_and(|t| t.contains("Deployment Report"))
        })
    });
    let rich_json = posted_rich.json_body();
    let blocks = rich_json["blocks"]
        .as_array()
        .expect("native Block Kit blocks array expected");
    assert!(blocks.iter().any(|b| b["type"] == "markdown"), "{blocks:?}");
    let tables: Vec<_> = blocks.iter().filter(|b| b["type"] == "table").collect();
    assert_eq!(tables.len(), 1, "expected exactly 1 native table block");
    assert_eq!(tables[0]["rows"].as_array().unwrap().len(), 3);
    let ctx = blocks
        .iter()
        .find(|b| b["type"] == "context")
        .expect("sessions context block expected");
    assert!(ctx["elements"][0]["text"]
        .as_str()
        .unwrap()
        .contains("SLOTAPI1"));
    let actions = blocks
        .iter()
        .find(|b| b["type"] == "actions")
        .expect("buttons actions block expected");
    let elems = actions["elements"].as_array().unwrap();
    assert_eq!(elems.len(), 2);
    assert_eq!(
        elems[0]["action_id"],
        format!("{}0", blockkit::ACTION_REPLY_BTN_PREFIX)
    );
    assert_eq!(
        elems[1]["action_id"],
        format!("{}1", blockkit::ACTION_REPLY_CONFIRM_PREFIX)
    );
    assert_eq!(elems[1]["style"], "primary");
    let confirm_btn_action_id = elems[1]["action_id"].as_str().unwrap().to_string();
    let confirm_btn_value = elems[1]["value"].as_str().unwrap().to_string();

    // Part 2: `invalid_blocks` error triggers automatic legacy `mrkdwn` retry with `blocks: None`.
    mock_http.fail_next_blocks.store(true, Ordering::SeqCst);
    let ts2 = "1733300002.000100";
    send_dm(&tx_ws, "env-bk-2", ts2, None, "trigger fallback");
    let msg_id_2 = wait_until(Duration::from_secs(10), || {
        inbox::waiting(&owner_home)
            .into_iter()
            .filter_map(|(_, m)| m)
            .find(|m| m.text.contains("trigger fallback"))
            .map(|m| m.id)
    });
    chat::append(
        &owner_home,
        &chat::Line {
            reply_to: Some(msg_id_2),
            ..chat::Line::message(
                "moss-reply-2",
                &rfc3339(now_ms()),
                chat::FROM_MOSS,
                "# Build Report\n\n**Status**: green — [CI](https://ci.example.com/9)",
            )
        },
    )
    .unwrap();

    wait_until(Duration::from_secs(10), || {
        let posts: Vec<_> = mock_http
            .snapshot()
            .into_iter()
            .filter(|r| {
                is_top_level_dm_post(r)
                    && r.json_body()["text"]
                        .as_str()
                        .is_some_and(|t| t.contains("Build Report"))
            })
            .collect();
        (posts.len() >= 2).then_some(posts)
    });
    let fallback_posts: Vec<_> = mock_http
        .snapshot()
        .into_iter()
        .filter(|r| {
            is_top_level_dm_post(r)
                && r.json_body()["text"]
                    .as_str()
                    .is_some_and(|t| t.contains("Build Report"))
        })
        .collect();
    assert_eq!(fallback_posts.len(), 2);
    assert!(
        fallback_posts[0].json_body().get("blocks").is_some(),
        "first attempt must send native Block Kit blocks"
    );
    let retry_body = fallback_posts[1].json_body();
    assert!(
        retry_body.get("blocks").is_none(),
        "fallback retry must omit blocks: {retry_body}"
    );
    let retry_text = retry_body["text"].as_str().unwrap();
    assert!(retry_text.contains("*Build Report*"), "{retry_text}");
    assert!(
        retry_text.contains("*Status*: green — <https://ci.example.com/9|CI>"),
        "{retry_text}"
    );

    // Part 3: Clicking a translated reply button routes back cleanly; non-owner confirm is DENIED!
    // 3a. Non-owner clicking a `moss_reply_confirm:` button -> DENIED fail-closed.
    tx_ws
        .send(
            json!({
                "type": "interactive",
                "envelope_id": "env-click-deny",
                "payload": {
                    "type": "block_actions",
                    "user": { "id": PEER_ID },
                    "channel": { "id": CHAN_ID },
                    "message": { "ts": "1733300010.000200", "thread_ts": "1733300010.000100" },
                    "actions": [{
                        "action_id": format!("{}0", blockkit::ACTION_REPLY_CONFIRM_PREFIX),
                        "value": json!({
                            "label": "Delete api",
                            "chat_key": format!("slack:{TEAM_ID}:{CHAN_ID}:1733300010.000100"),
                            "confirm": true,
                            "proposal_id": "m-99"
                        }).to_string()
                    }]
                }
            })
            .to_string(),
        )
        .unwrap();
    std::thread::sleep(Duration::from_millis(250));
    assert_eq!(
        inbox::count(&worker_home),
        0,
        "non-owner confirm button click MUST be denied"
    );

    // 3b. Peer clicking a regular `moss_reply_btn:` button in allowed channel -> routes to channel worker!
    tx_ws
        .send(
            json!({
                "type": "interactive",
                "envelope_id": "env-click-chan",
                "payload": {
                    "type": "block_actions",
                    "user": { "id": PEER_ID },
                    "channel": { "id": CHAN_ID },
                    "message": { "ts": "1733300010.000200", "thread_ts": "1733300010.000100" },
                    "actions": [{
                        "action_id": format!("{}0", blockkit::ACTION_REPLY_BTN_PREFIX),
                        "value": json!({
                            "label": "Show pod logs",
                            "chat_key": format!("slack:{TEAM_ID}:{CHAN_ID}:1733300010.000100"),
                            "confirm": false
                        }).to_string()
                    }]
                }
            })
            .to_string(),
        )
        .unwrap();
    let chan_btn_msg = wait_until(Duration::from_secs(10), || {
        inbox::waiting(&worker_home)
            .into_iter()
            .filter_map(|(_, m)| m)
            .find(|m| m.text.contains("Show pod logs"))
    });
    assert_eq!(chan_btn_msg.from, chat::FROM_SLACK_CHANNEL);

    // 3c. Owner clicking the confirm button from Part 1 in Owner DM -> routes to OwnerMain as FROM_SLACK_OWNER (never FROM_YOU).
    tx_ws
        .send(
            json!({
                "type": "interactive",
                "envelope_id": "env-click-owner",
                "payload": {
                    "type": "block_actions",
                    "user": { "id": OWNER_ID },
                    "channel": { "id": OWNER_DM_ID },
                    "message": { "ts": "1733090000.000001", "thread_ts": ts1 },
                    "actions": [{
                        "action_id": confirm_btn_action_id,
                        "value": confirm_btn_value
                    }]
                }
            })
            .to_string(),
        )
        .unwrap();
    let owner_btn_msg = wait_until(Duration::from_secs(10), || {
        inbox::waiting(&owner_home)
            .into_iter()
            .filter_map(|(_, m)| m)
            .find(|m| m.text.contains("Bring back api"))
    });
    assert_eq!(owner_btn_msg.from, chat::FROM_SLACK_OWNER);
    assert_ne!(owner_btn_msg.from, chat::FROM_YOU);

    // 3d. Externally shared Slack Connect channel button click MUST be denied fail-closed.
    tx_ws
        .send(
            json!({
                "type": "interactive",
                "envelope_id": "env-click-ext-shared",
                "payload": {
                    "type": "block_actions",
                    "is_ext_shared_channel": true,
                    "user": { "id": OWNER_ID },
                    "channel": { "id": CHAN_ID },
                    "message": { "ts": "1733300020.000200", "thread_ts": "1733300020.000100" },
                    "actions": [{
                        "action_id": format!("{}0", blockkit::ACTION_REPLY_BTN_PREFIX),
                        "value": json!({
                            "label": "Must be blocked ext shared",
                            "chat_key": format!("slack:{TEAM_ID}:{CHAN_ID}:1733300020.000100"),
                            "confirm": false
                        }).to_string()
                    }]
                }
            })
            .to_string(),
        )
        .unwrap();
    std::thread::sleep(Duration::from_millis(250));
    assert!(
        inbox::waiting(&worker_home)
            .into_iter()
            .filter_map(|(_, m)| m)
            .all(|m| !m.text.contains("Must be blocked ext shared")),
        "externally shared channel reply button click MUST be denied fail-closed"
    );

    drop(tx_ws);
}

#[test]
fn sla_l0_to_l3_intermediate_feedback_edits_in_place_then_delivers_final_reply() {
    common::debug_only();
    let env = IsolatedEnv::new();
    env.write_config();
    let (mock_http, tx_ws, _guard) = spawn_bridge_daemon(
        &env,
        &[
            ("CC_MOSS_SLACK_BURST_MS", "0"),
            ("CC_MOSS_SLACK_SLA_L1_MS", "150"),
            ("CC_MOSS_SLACK_SLA_L2_MS", "350"),
            ("CC_MOSS_SLACK_SLA_L3_MS", "700"),
            ("CC_MOSS_SLACK_SLA_STALL_MS", "15000"),
            ("CC_MOSS_SLACK_REPLY_TIMEOUT_MS", "30000"),
            ("CC_MOSS_LANG", "zh"),
        ],
    );

    let owner_home = moss::home_dir(&env.state());
    let ts_sla = "1733400001.000100";
    send_dm(&tx_ws, "env-sla-1", ts_sla, None, "run deep check");
    let msg_id = wait_until(Duration::from_secs(10), || {
        inbox::waiting(&owner_home)
            .into_iter()
            .filter_map(|(_, m)| m)
            .find(|m| m.text.contains("run deep check"))
            .map(|m| m.id)
    });

    // Simulate Moss actively running a `Bash` tool check (real telemetry in turn-progress.json).
    let now = now_ms();
    moss_core::moss::progress::write(
        &owner_home,
        &moss_core::moss::progress::TurnProgress {
            schema: moss_core::moss::progress::PROGRESS_SCHEMA,
            updated_at_ms: now,
            active_msg_id: msg_id.clone(),
            phase: moss_core::moss::progress::TurnPhase::Tool,
            tool_name: Some("Bash".into()),
            dispatched_at_ms: now,
            last_progress_at_ms: now + 500,
            error_hint: None,
            custom_status: None,
            agent_progress_at_ms: None,
            agent_say_at_ms: None,
        },
    )
    .unwrap();

    // 1. L1 native Agent loading bar shifts to understated tool phase with rotating `loading_messages`
    //    (ZERO canned fake-human chat bubbles!).
    wait_until(Duration::from_secs(5), || {
        mock_http.snapshot().into_iter().find(|r| {
            r.path == "/assistant.threads.setStatus"
                && r.json_body()["thread_ts"] == ts_sla
                && r.json_body()["status"]
                    .as_str()
                    .is_some_and(|s| s.contains("查一下现状"))
                && r.json_body()["loading_messages"]
                    .as_array()
                    .is_some_and(|arr| !arr.is_empty())
        })
    });

    // 2. Agent updates custom native loading status (as `cc-moss moss progress --status` does).
    moss_core::moss::progress::write(
        &owner_home,
        &moss_core::moss::progress::TurnProgress {
            schema: moss_core::moss::progress::PROGRESS_SCHEMA,
            updated_at_ms: now + 600,
            active_msg_id: msg_id.clone(),
            phase: moss_core::moss::progress::TurnPhase::Tool,
            tool_name: Some("Bash".into()),
            dispatched_at_ms: now,
            last_progress_at_ms: now + 600,
            error_hint: None,
            custom_status: Some("核对服务状态中…".into()),
            agent_progress_at_ms: Some(now + 600),
            agent_say_at_ms: None,
        },
    )
    .unwrap();
    wait_until(Duration::from_secs(5), || {
        mock_http.snapshot().into_iter().find(|r| {
            r.path == "/assistant.threads.setStatus"
                && r.json_body()["thread_ts"] == ts_sla
                && r.json_body()["status"] == "核对服务状态中…"
        })
    });

    // Ensure ZERO canned check-in bubble was posted in DM during active execution.
    let mid_posts: Vec<_> = mock_http
        .snapshot()
        .into_iter()
        .filter(is_top_level_dm_post)
        .collect();
    assert!(
        mid_posts.is_empty(),
        "DM with native loading bar must never post canned filler bubbles: {mid_posts:?}"
    );

    // 3. Final reply arrives -> clears `:eyes:` + status, then posts ONLY the clean final reply!
    moss_core::moss::progress::clear(&owner_home);
    chat::append(
        &owner_home,
        &chat::Line {
            reply_to: Some(msg_id),
            ..chat::Line::message(
                &inbox::new_id(now_ms()),
                &rfc3339(now_ms()),
                chat::FROM_MOSS,
                "Deep check finished: all green.",
            )
        },
    )
    .unwrap();

    wait_until(Duration::from_secs(10), || {
        mock_http.snapshot().into_iter().find(|r| {
            is_top_level_dm_post(r)
                && r.json_body()["text"]
                    .as_str()
                    .is_some_and(|s| s.contains("Deep check finished"))
        })
    });

    let snap = mock_http.snapshot();
    let thread_posts: Vec<_> = snap.iter().filter(|r| is_top_level_dm_post(r)).collect();
    assert_eq!(
        thread_posts.len(),
        1,
        "DM thread must contain ONLY the real final reply (zero robotic check-in clutter): {thread_posts:?}"
    );
    assert!(
        snap.iter().any(|r| {
            r.path == "/reactions.remove"
                && r.json_body()["timestamp"] == ts_sla
                && r.json_body()["name"] == "eyes"
        }),
        "final reply must clear :eyes:"
    );

    drop(tx_ws);
}
