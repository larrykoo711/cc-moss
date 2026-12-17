//! End-to-end tests for T2.1 (Modern 3-Step Slack External File Upload,
//! Atomic Outbox, and Plane-Isolated Inbound Media Inbox):
//! - Outbox 3-step external upload (`files.getUploadURLExternal` form+Bearer ->
//!   raw POST to presigned URL with ZERO `Authorization` header ->
//!   `files.completeUploadExternal` JSON+Bearer with single `channel_id` & `thread_ts`)
//!   and `results.jsonl` settlement preventing double uploads
//! - Graceful `missing_scope` degradation with Reinstall hint (never crashes or retries infinitely)
//! - Symlink escape rejection, raw `.svg` rejection, and cross-channel worker exfiltration block
//! - Plane-isolated inbound media downloads (`<state>/moss/media-inbox/` for OwnerMain vs
//!   `<state>/moss/workers/<cid>/media-inbox/` for channel workers), empty-text `file_share`
//!   delivery, and graceful degradation on >10 MiB or `missing_scope` attachments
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

use moss_core::moss::{self, inbox};
use moss_core::slack::files::{
    self, OutboxDeliveryMode, OutboxItem, OutboxStageRequest, OutboxStatus, OUTBOX_SCHEMA,
};
use moss_core::slack::keychain::{
    self, FileSecretStore, SlackTokens, FORBID_KEYCHAIN_ENV, TEST_SECRETS_FILE_ENV,
};
use serde_json::{json, Value};
use tungstenite::Message;

const BOT_TOKEN: &str = concat!("xox", "b-1234567890-abcdef1234567890");
const APP_TOKEN: &str = concat!("xap", "p-1-A01234567-1234567890-abcdef123456");
const TEAM_ID: &str = "T0123456789";
const BOT_USER_ID: &str = "U0BOT12345";
const OWNER_ID: &str = "U0123456789";
const OWNER_DM_ID: &str = "D0123456789";
const PEER_ID: &str = "U0222222222";
const CHAN_ALLOWED_ID: &str = "C0123456789";
const CHAN_OTHER_ID: &str = "C0999999999";

#[derive(Debug, Clone)]
struct RecordedRequest {
    method: String,
    path: String,
    content_type: String,
    authorization: String,
    body_bytes: Vec<u8>,
}

impl RecordedRequest {
    fn body_text(&self) -> String {
        String::from_utf8_lossy(&self.body_bytes).into_owned()
    }
}

#[derive(Clone)]
enum MockDownload {
    Ok {
        content_type: String,
        bytes: Vec<u8>,
    },
    Status {
        status_line: String,
        content_type: String,
        body: Vec<u8>,
    },
}

#[derive(Default)]
struct MockSlackState {
    fail_get_upload_url_error: Option<String>,
    downloads: HashMap<String, MockDownload>,
}

struct MockSlackHttp {
    base_url: String,
    requests: Arc<Mutex<Vec<RecordedRequest>>>,
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl MockSlackHttp {
    fn start(ws_url: String, initial_state: MockSlackState) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap();
        let base_url = format!("http://{addr}");
        let base_bg = base_url.clone();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let reqs_bg = Arc::clone(&requests);
        let state = Arc::new(Mutex::new(initial_state));
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);

        let handle = std::thread::spawn(move || {
            let mut upload_seq = 1u64;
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

                        if req.path.starts_with("/external-upload/") {
                            let resp = "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 2\r\nConnection: close\r\n\r\nOK";
                            let _ = stream.write_all(resp.as_bytes());
                            let _ = stream.flush();
                            continue;
                        }

                        if let Some(dl) = state.lock().unwrap().downloads.get(&req.path).cloned() {
                            match dl {
                                MockDownload::Ok {
                                    content_type,
                                    bytes,
                                } => {
                                    let head = format!(
                                        "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                        bytes.len()
                                    );
                                    let _ = stream.write_all(head.as_bytes());
                                    let _ = stream.write_all(&bytes);
                                    let _ = stream.flush();
                                }
                                MockDownload::Status {
                                    status_line,
                                    content_type,
                                    body,
                                } => {
                                    let head = format!(
                                        "{status_line}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                        body.len()
                                    );
                                    let _ = stream.write_all(head.as_bytes());
                                    let _ = stream.write_all(&body);
                                    let _ = stream.flush();
                                }
                            }
                            continue;
                        }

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
                            "/conversations.open" => {
                                if !is_form {
                                    json!({"ok": false, "error": "expected_form"})
                                } else {
                                    json!({"ok": true, "channel": {"id": OWNER_DM_ID}})
                                }
                            }
                            "/users.info" => {
                                json!({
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
                                })
                            }
                            "/users.list" => {
                                json!({
                                    "ok": true,
                                    "members": [],
                                    "response_metadata": {"next_cursor": ""}
                                })
                            }
                            "/conversations.list" => {
                                json!({
                                    "ok": true,
                                    "channels": [{
                                        "id": CHAN_ALLOWED_ID,
                                        "name": "ops-prod",
                                        "is_private": false,
                                        "is_member": true,
                                        "num_members": 4,
                                        "topic": {"value": "Ops"},
                                        "purpose": {"value": "Ops"}
                                    }],
                                    "response_metadata": {"next_cursor": ""}
                                })
                            }
                            "/conversations.info" => {
                                if req.body_text().contains(CHAN_ALLOWED_ID) {
                                    json!({
                                        "ok": true,
                                        "channel": {
                                            "id": CHAN_ALLOWED_ID,
                                            "name": "ops-prod",
                                            "is_private": false,
                                            "is_member": true,
                                            "num_members": 4,
                                            "topic": {"value": "Ops"},
                                            "purpose": {"value": "Ops"}
                                        }
                                    })
                                } else {
                                    json!({"ok": false, "error": "channel_not_found"})
                                }
                            }
                            "/conversations.members" => {
                                if req.body_text().contains(CHAN_ALLOWED_ID) {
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
                            "/conversations.replies" => {
                                json!({"ok": true, "messages": []})
                            }
                            "/files.getUploadURLExternal" => {
                                if !is_form {
                                    json!({"ok": false, "error": "expected_form"})
                                } else if let Some(err) =
                                    state.lock().unwrap().fail_get_upload_url_error.clone()
                                {
                                    json!({"ok": false, "error": err})
                                } else {
                                    let fid = format!("F0UPLOAD{upload_seq:03}");
                                    let url = format!("{base_bg}/external-upload/{fid}");
                                    upload_seq += 1;
                                    json!({
                                        "ok": true,
                                        "upload_url": url,
                                        "file_id": fid
                                    })
                                }
                            }
                            "/files.completeUploadExternal" => {
                                let parsed: Value =
                                    serde_json::from_slice(&req.body_bytes).unwrap_or(Value::Null);
                                let files_arr = parsed
                                    .get("files")
                                    .and_then(Value::as_array)
                                    .cloned()
                                    .unwrap_or_default();
                                json!({
                                    "ok": true,
                                    "files": files_arr
                                })
                            }
                            "/chat.postMessage" => {
                                let ts = format!("1733009000.{post_seq:06}");
                                post_seq += 1;
                                let parsed: Value =
                                    serde_json::from_slice(&req.body_bytes).unwrap_or(Value::Null);
                                let ch = parsed
                                    .get("channel")
                                    .and_then(Value::as_str)
                                    .unwrap_or(OWNER_DM_ID);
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
            base_url,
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
    let mut parts = req_line.split_whitespace();
    let method = parts.next()?.to_string();
    let path = parts.next()?.to_string();
    let mut content_len: usize = 0;
    let mut content_type = String::new();
    let mut authorization = String::new();
    for line in head.lines().skip(1) {
        if let Some((k, v)) = line.split_once(':') {
            if k.eq_ignore_ascii_case("content-length") {
                content_len = v.trim().parse().unwrap_or(0);
            } else if k.eq_ignore_ascii_case("content-type") {
                content_type = v.trim().to_string();
            } else if k.eq_ignore_ascii_case("authorization") {
                authorization = v.trim().to_string();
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
    let body_bytes = raw[header_end..raw.len().min(header_end + content_len)].to_vec();
    Some(RecordedRequest {
        method,
        path,
        content_type,
        authorization,
        body_bytes,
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
                 allowed_channel_ids = [\"{CHAN_ALLOWED_ID}\"]\n\
                 forward_ask = false\njoin_intro = false\n"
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
            CHAN_ALLOWED_ID,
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
    mock_state: MockSlackState,
) -> (MockSlackHttp, std::sync::mpsc::Sender<String>, DaemonGuard) {
    common::debug_only();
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

// ===========================================================================
// 1. Modern 3-Step Outbox Upload (ZERO Bearer on presigned URL + Dedup)
// ===========================================================================

#[test]
fn outbox_three_step_upload_omits_auth_on_presigned_url_and_records_result() {
    let env = IsolatedEnv::new();
    env.write_config();

    let main_home = moss::home_dir(&env.state());
    let md_bytes = b"# Release Report\nAll checks passed.\n";
    let staged = files::stage_outbox_bytes(
        &main_home,
        "release-report.md",
        md_bytes,
        OutboxStageRequest {
            channel_id: OWNER_DM_ID.into(),
            thread_ts: Some("1733000100.000100".into()),
            title: "Release Report".into(),
            initial_comment: Some("Attached the full report.".into()),
            snippet_type: Some("markdown".into()),
            mode: OutboxDeliveryMode::FileUpload,
            ..Default::default()
        },
    )
    .unwrap();

    let (mock_http, tx_ws, _guard) = spawn_bridge_daemon(&env, MockSlackState::default());

    let result = wait_until(Duration::from_secs(10), || {
        files::read_outbox_results(&main_home)
            .into_iter()
            .find(|r| r.id == staged.id)
    });
    assert_eq!(result.status, OutboxStatus::Sent);
    let slack_fid = result.slack_file_id.as_deref().unwrap();
    assert!(slack_fid.starts_with("F0UPLOAD"), "{result:?}");

    // Wait across several Idle ticks to verify idempotent settlement (no double upload).
    std::thread::sleep(Duration::from_millis(350));

    let reqs = mock_http.snapshot();
    let step1: Vec<&RecordedRequest> = reqs
        .iter()
        .filter(|r| r.path == "/files.getUploadURLExternal")
        .collect();
    let step2: Vec<&RecordedRequest> = reqs
        .iter()
        .filter(|r| r.path.starts_with("/external-upload/"))
        .collect();
    let step3: Vec<&RecordedRequest> = reqs
        .iter()
        .filter(|r| r.path == "/files.completeUploadExternal")
        .collect();

    assert_eq!(step1.len(), 1, "must not double-upload: {step1:?}");
    assert_eq!(step2.len(), 1, "{step2:?}");
    assert_eq!(step3.len(), 1, "{step3:?}");

    // Step 1: form-urlencoded + Bearer.
    assert!(
        step1[0]
            .content_type
            .to_ascii_lowercase()
            .contains("application/x-www-form-urlencoded"),
        "{:?}",
        step1[0]
    );
    assert_eq!(step1[0].authorization, format!("Bearer {BOT_TOKEN}"));
    assert!(step1[0].body_text().contains("filename=release-report.md"));
    assert!(step1[0].body_text().contains("snippet_type=markdown"));

    // Step 2: raw POST bytes with ZERO Authorization header!
    assert_eq!(step2[0].method, "POST");
    assert!(
        step2[0].authorization.is_empty(),
        "presigned external upload URL MUST NOT receive Authorization header: {:?}",
        step2[0]
    );
    assert!(
        step2[0]
            .content_type
            .to_ascii_lowercase()
            .contains("application/octet-stream"),
        "{:?}",
        step2[0]
    );
    assert_eq!(step2[0].body_bytes, md_bytes);

    // Step 3: JSON + Bearer, single channel_id, thread_ts, initial_comment, NO blocks.
    assert!(
        step3[0]
            .content_type
            .to_ascii_lowercase()
            .contains("application/json"),
        "{:?}",
        step3[0]
    );
    assert_eq!(step3[0].authorization, format!("Bearer {BOT_TOKEN}"));
    let parsed3: Value = serde_json::from_slice(&step3[0].body_bytes).unwrap();
    assert_eq!(parsed3["channel_id"], OWNER_DM_ID);
    assert_eq!(parsed3["thread_ts"], "1733000100.000100");
    assert_eq!(parsed3["initial_comment"], "Attached the full report.");
    assert!(parsed3.get("blocks").is_none());
    assert_eq!(parsed3["files"][0]["id"], slack_fid);
    assert_eq!(parsed3["files"][0]["title"], "Release Report");

    // Legitimate Plane B channel worker outbox targeting its OWN allowed channel also succeeds.
    let worker_home = moss::home::worker_home_dir(&env.state(), CHAN_ALLOWED_ID).unwrap();
    let worker_staged = files::stage_outbox_bytes(
        &worker_home,
        "channel-note.txt",
        b"channel-scoped upload",
        OutboxStageRequest {
            channel_id: CHAN_ALLOWED_ID.into(),
            thread_ts: Some("1733000150.000100".into()),
            title: "Channel Note".into(),
            ..Default::default()
        },
    )
    .unwrap();
    let worker_res = wait_until(Duration::from_secs(10), || {
        files::read_outbox_results(&worker_home)
            .into_iter()
            .find(|r| r.id == worker_staged.id)
    });
    assert_eq!(worker_res.status, OutboxStatus::Sent);

    drop(tx_ws);
}

// ===========================================================================
// 2. Mutation Red-Signal #5: missing_scope Degrades Gracefully
// ===========================================================================

#[test]
fn missing_scope_degrades_gracefully_with_reinstall_hint() {
    let env = IsolatedEnv::new();
    env.write_config();

    let main_home = moss::home_dir(&env.state());
    let staged = files::stage_outbox_bytes(
        &main_home,
        "summary.md",
        b"# Summary\nNeeds files:write.\n",
        OutboxStageRequest {
            channel_id: OWNER_DM_ID.into(),
            thread_ts: Some("1733000200.000100".into()),
            title: "Summary".into(),
            ..Default::default()
        },
    )
    .unwrap();

    let mock_state = MockSlackState {
        fail_get_upload_url_error: Some("missing_scope".into()),
        downloads: HashMap::new(),
    };
    let (mock_http, tx_ws, _guard) = spawn_bridge_daemon(&env, mock_state);

    let result = wait_until(Duration::from_secs(10), || {
        files::read_outbox_results(&main_home)
            .into_iter()
            .find(|r| r.id == staged.id)
    });
    assert_eq!(result.status, OutboxStatus::MissingScope);

    // Fallback Reinstall hint posted to target channel & thread.
    let hint_post = wait_until(Duration::from_secs(5), || {
        mock_http
            .snapshot()
            .into_iter()
            .find(|r| r.path == "/chat.postMessage")
    });
    let parsed: Value = serde_json::from_slice(&hint_post.body_bytes).unwrap();
    assert_eq!(parsed["channel"], OWNER_DM_ID);
    assert_eq!(parsed["thread_ts"], "1733000200.000100");
    let text = parsed["text"].as_str().unwrap();
    assert!(
        text.contains("reinstall") || text.contains("重新安装"),
        "missing reinstall guidance: {text}"
    );
    assert!(
        !text.contains("files:write"),
        "raw OAuth scope jargon must not leak to Slack: {text}"
    );

    // Bridge stays alive and continues delivering normal messages without retry-looping.
    tx_ws
        .send(
            json!({
                "type": "events_api",
                "envelope_id": "env-alive-1",
                "payload": {
                    "team_id": TEAM_ID,
                    "event": {
                        "type": "message",
                        "channel": OWNER_DM_ID,
                        "channel_type": "im",
                        "user": OWNER_ID,
                        "ts": "1733000201.000100",
                        "text": "still alive after missing_scope"
                    }
                }
            })
            .to_string(),
        )
        .unwrap();

    wait_until(Duration::from_secs(5), || {
        inbox::waiting(&main_home)
            .into_iter()
            .filter_map(|(_, m)| m)
            .find(|m| m.text.contains("still alive after missing_scope"))
    });

    std::thread::sleep(Duration::from_millis(300));
    let get_url_calls = mock_http
        .snapshot()
        .into_iter()
        .filter(|r| r.path == "/files.getUploadURLExternal")
        .count();
    assert_eq!(
        get_url_calls, 1,
        "missing_scope must settle once and never retry-loop"
    );

    drop(tx_ws);
}

// ===========================================================================
// 3. Symlink Escape, Raw .svg, & Cross-Channel Worker Exfiltration Rejected
// ===========================================================================

#[test]
fn outbox_rejects_symlink_escape_and_cross_channel_worker_exfil() {
    let env = IsolatedEnv::new();
    env.write_config();

    let main_home = moss::home_dir(&env.state());
    let worker_home = moss::home::worker_home_dir(&env.state(), CHAN_ALLOWED_ID).unwrap();

    // A. Plant a symlink inside Plane A outbox/files/ pointing to an external secret file.
    let outside_secret = env.dir.path().join("outside-secret.txt");
    std::fs::write(&outside_secret, b"TOP_SECRET_OUTSIDE").unwrap();
    let main_files_dir = files::outbox_files_dir(&main_home);
    std::fs::create_dir_all(&main_files_dir).unwrap();
    std::os::unix::fs::symlink(&outside_secret, main_files_dir.join("escape.txt")).unwrap();
    let symlink_item = OutboxItem {
        schema: OUTBOX_SCHEMA,
        id: "OBX_SYMLINK_ESCAPE".into(),
        created_at: "2026-12-06T00:00:00Z".into(),
        channel_id: OWNER_DM_ID.into(),
        thread_ts: None,
        title: "Escape".into(),
        filename: "escape.txt".into(),
        rel_path: "files/escape.txt".into(),
        preview_rel_path: None,
        initial_comment: None,
        teaser: None,
        snippet_type: None,
        mode: OutboxDeliveryMode::FileUpload,
    };
    let manifest_line = format!("{}\n", serde_json::to_string(&symlink_item).unwrap());
    std::fs::write(files::outbox_manifest_path(&main_home), manifest_line).unwrap();

    // B. Stage a raw .svg in Plane A outbox (must be rejected cleanly).
    let svg_item = files::stage_outbox_bytes(
        &main_home,
        "diagram.svg",
        b"<svg xmlns='http://www.w3.org/2000/svg'></svg>",
        OutboxStageRequest {
            channel_id: OWNER_DM_ID.into(),
            title: "Diagram".into(),
            ..Default::default()
        },
    )
    .unwrap();

    // C. Stage Plane B channel worker outbox items attempting cross-channel exfiltration
    //    (targeting Owner DM and another channel).
    let worker_exfil_dm = files::stage_outbox_bytes(
        &worker_home,
        "leak-to-dm.txt",
        b"exfil to owner dm",
        OutboxStageRequest {
            channel_id: OWNER_DM_ID.into(),
            title: "Leak DM".into(),
            ..Default::default()
        },
    )
    .unwrap();
    let worker_exfil_other = files::stage_outbox_bytes(
        &worker_home,
        "leak-to-other.txt",
        b"exfil to other channel",
        OutboxStageRequest {
            channel_id: CHAN_OTHER_ID.into(),
            title: "Leak Other".into(),
            ..Default::default()
        },
    )
    .unwrap();

    let (mock_http, tx_ws, _guard) = spawn_bridge_daemon(&env, MockSlackState::default());

    let main_results = wait_until(Duration::from_secs(10), || {
        let res = files::read_outbox_results(&main_home);
        (res.len() >= 2).then_some(res)
    });
    let worker_results = wait_until(Duration::from_secs(10), || {
        let res = files::read_outbox_results(&worker_home);
        (res.len() >= 2).then_some(res)
    });

    for id in ["OBX_SYMLINK_ESCAPE", svg_item.id.as_str()] {
        let r = main_results
            .iter()
            .find(|r| r.id == id)
            .unwrap_or_else(|| panic!("missing result for {id}: {main_results:?}"));
        assert_eq!(r.status, OutboxStatus::Rejected, "{r:?}");
    }
    for id in [worker_exfil_dm.id.as_str(), worker_exfil_other.id.as_str()] {
        let r = worker_results
            .iter()
            .find(|r| r.id == id)
            .unwrap_or_else(|| panic!("missing worker result for {id}: {worker_results:?}"));
        assert_eq!(r.status, OutboxStatus::Rejected, "{r:?}");
    }

    // Zero upload API calls were ever made!
    let upload_calls: Vec<RecordedRequest> = mock_http
        .snapshot()
        .into_iter()
        .filter(|r| {
            r.path == "/files.getUploadURLExternal"
                || r.path.starts_with("/external-upload/")
                || r.path == "/files.completeUploadExternal"
        })
        .collect();
    assert!(
        upload_calls.is_empty(),
        "rejected outbox items must trigger ZERO upload calls: {upload_calls:?}"
    );

    drop(tx_ws);
}

// ===========================================================================
// 4. Plane-Isolated Inbound Media Downloads + Empty-Text `file_share`
// ===========================================================================

#[test]
fn inbound_attachments_download_to_isolated_plane_media_inbox_and_handle_empty_text_file_share() {
    let env = IsolatedEnv::new();
    env.write_config();

    let mut downloads = HashMap::new();
    downloads.insert(
        "/files-pri/F0OWNER1/spec.pdf".into(),
        MockDownload::Ok {
            content_type: "application/pdf".into(),
            bytes: b"%PDF-1.4 owner-private-spec".to_vec(),
        },
    );
    downloads.insert(
        "/files-pri/F0CHAN1/arch.png".into(),
        MockDownload::Ok {
            content_type: "image/png".into(),
            bytes: b"\x89PNG\r\n\x1a\nchan-diagram".to_vec(),
        },
    );
    downloads.insert(
        "/files-pri/F0NOSCOPE/locked.txt".into(),
        MockDownload::Status {
            status_line: "HTTP/1.1 403 Forbidden".into(),
            content_type: "text/plain".into(),
            body: b"missing_scope".to_vec(),
        },
    );

    let (mock_http, tx_ws, _guard) = spawn_bridge_daemon(
        &env,
        MockSlackState {
            fail_get_upload_url_error: None,
            downloads,
        },
    );

    let main_home = moss::home_dir(&env.state());
    let worker_home = moss::home::worker_home_dir(&env.state(), CHAN_ALLOWED_ID).unwrap();

    // 1. Owner DM `file_share` with EMPTY text MUST still be forwarded and save to Plane A media-inbox.
    tx_ws
        .send(
            json!({
                "type": "events_api",
                "envelope_id": "env-file-dm-1",
                "payload": {
                    "team_id": TEAM_ID,
                    "event": {
                        "type": "message",
                        "subtype": "file_share",
                        "channel": OWNER_DM_ID,
                        "channel_type": "im",
                        "user": OWNER_ID,
                        "ts": "1733001000.000100",
                        "text": "",
                        "files": [{
                            "id": "F0OWNER1",
                            "name": "../../spec.pdf",
                            "mimetype": "application/pdf",
                            "size": 27,
                            "url_private_download": format!("{}/files-pri/F0OWNER1/spec.pdf", mock_http.base_url)
                        }]
                    }
                }
            })
            .to_string(),
        )
        .unwrap();

    let dm_msg = wait_until(Duration::from_secs(10), || {
        inbox::waiting(&main_home)
            .into_iter()
            .filter_map(|(_, m)| m)
            .find(|m| m.text.contains("F0OWNER1-spec.pdf"))
    });
    assert!(dm_msg.text.contains("[Attachments]"), "{}", dm_msg.text);
    let owner_saved = files::media_inbox_dir(&main_home).join("F0OWNER1-spec.pdf");
    assert_eq!(
        std::fs::read(&owner_saved).unwrap(),
        b"%PDF-1.4 owner-private-spec"
    );

    // 2. Whitelisted channel `app_mention` with mention-only text + image MUST land ONLY in
    //    Plane B `<worker_home>/media-inbox/` (NEVER Plane A!).
    tx_ws
        .send(
            json!({
                "type": "events_api",
                "envelope_id": "env-file-ch-1",
                "payload": {
                    "team_id": TEAM_ID,
                    "event": {
                        "type": "app_mention",
                        "channel": CHAN_ALLOWED_ID,
                        "channel_type": "channel",
                        "user": PEER_ID,
                        "ts": "1733001001.000100",
                        "text": format!("<@{BOT_USER_ID}>"),
                        "files": [{
                            "id": "F0CHAN1",
                            "name": "arch.png",
                            "mimetype": "image/png",
                            "size": 20,
                            "url_private_download": format!("{}/files-pri/F0CHAN1/arch.png", mock_http.base_url)
                        }]
                    }
                }
            })
            .to_string(),
        )
        .unwrap();

    let ch_msg = wait_until(Duration::from_secs(10), || {
        inbox::waiting(&worker_home)
            .into_iter()
            .filter_map(|(_, m)| m)
            .find(|m| m.text.contains("F0CHAN1-arch.png"))
    });
    assert!(ch_msg.text.contains("[Attachments]"), "{}", ch_msg.text);
    let chan_saved = files::media_inbox_dir(&worker_home).join("F0CHAN1-arch.png");
    assert_eq!(
        std::fs::read(&chan_saved).unwrap(),
        b"\x89PNG\r\n\x1a\nchan-diagram"
    );
    assert!(
        !files::media_inbox_dir(&main_home)
            .join("F0CHAN1-arch.png")
            .exists(),
        "Plane B channel attachment must NEVER land in Plane A media-inbox!"
    );

    // Verify Bearer header was attached to authorized Slack download URLs.
    let dl_reqs: Vec<RecordedRequest> = mock_http
        .snapshot()
        .into_iter()
        .filter(|r| r.path.starts_with("/files-pri/"))
        .collect();
    assert!(dl_reqs.len() >= 2, "{dl_reqs:?}");
    for r in &dl_reqs {
        assert_eq!(r.authorization, format!("Bearer {BOT_TOKEN}"));
    }

    // 3. Oversized (>10 MiB) and `missing_scope` (403) attachments degrade gracefully
    //    WITHOUT dropping the user's message!
    tx_ws
        .send(
            json!({
                "type": "events_api",
                "envelope_id": "env-file-dm-2",
                "payload": {
                    "team_id": TEAM_ID,
                    "event": {
                        "type": "message",
                        "subtype": "file_share",
                        "channel": OWNER_DM_ID,
                        "channel_type": "im",
                        "user": OWNER_ID,
                        "ts": "1733001002.000100",
                        "text": "please review both attachments",
                        "files": [
                            {
                                "id": "F0HUGE",
                                "name": "huge-dump.bin",
                                "mimetype": "application/octet-stream",
                                "size": 11 * 1024 * 1024,
                                "url_private_download": format!("{}/files-pri/F0HUGE/huge-dump.bin", mock_http.base_url)
                            },
                            {
                                "id": "F0NOSCOPE",
                                "name": "locked.txt",
                                "mimetype": "text/plain",
                                "size": 128,
                                "url_private_download": format!("{}/files-pri/F0NOSCOPE/locked.txt", mock_http.base_url)
                            }
                        ]
                    }
                }
            })
            .to_string(),
        )
        .unwrap();

    let degraded_msg = wait_until(Duration::from_secs(10), || {
        inbox::waiting(&main_home)
            .into_iter()
            .filter_map(|(_, m)| m)
            .find(|m| m.text.contains("please review both attachments"))
    });
    assert!(
        degraded_msg
            .text
            .contains("[Attachment skipped: huge-dump.bin (exceeds 10 MiB limit)]"),
        "{}",
        degraded_msg.text
    );
    assert!(
        degraded_msg
            .text
            .contains("[Attachment skipped: locked.txt (missing files:read scope"),
        "{}",
        degraded_msg.text
    );
    // Oversized file was rejected from metadata without ever hitting the download endpoint.
    assert!(
        !mock_http
            .snapshot()
            .iter()
            .any(|r| r.path.contains("F0HUGE")),
        "oversized attachment must be skipped before downloading"
    );

    drop(tx_ws);
}

// ===========================================================================
// 5. P0-2: Obfuscated `.svg` Bypass (Trailing Space, Truncated Name, Preview)
// ===========================================================================

#[test]
fn svg_bypass_via_trailing_space_or_truncated_filename_is_blocked() {
    let env = IsolatedEnv::new();
    env.write_config();

    let main_home = moss::home_dir(&env.state());
    let files_dir = files::outbox_files_dir(&main_home);
    std::fs::create_dir_all(&files_dir).unwrap();

    // Write real non-empty backing files inside `outbox/files/`.
    let svg_payload = b"<svg xmlns='http://www.w3.org/2000/svg'><script>alert(1)</script></svg>";
    std::fs::write(files_dir.join("trailing-space.bin"), svg_payload).unwrap();
    std::fs::write(files_dir.join("truncated-svg.bin"), svg_payload).unwrap();
    std::fs::write(
        files_dir.join("report.html"),
        b"<!DOCTYPE html><html><body>OK</body></html>",
    )
    .unwrap();
    std::fs::write(files_dir.join("123-preview.svg "), svg_payload).unwrap();

    // 1. Trailing-space `.svg ` bypass attempt on FileUpload.
    let trailing_svg_item = OutboxItem {
        schema: OUTBOX_SCHEMA,
        id: "OBX_SVG_TRAILING_SPACE".into(),
        created_at: "2026-12-06T00:00:00Z".into(),
        channel_id: OWNER_DM_ID.into(),
        thread_ts: None,
        title: "Trailing Space SVG".into(),
        filename: "diagram.svg ".into(),
        rel_path: "files/trailing-space.bin".into(),
        preview_rel_path: None,
        initial_comment: None,
        teaser: None,
        snippet_type: None,
        mode: OutboxDeliveryMode::FileUpload,
    };

    // 2. Post-sanitize 120-char truncation-to-`.svg` bypass attempt on FileUpload.
    let truncated_name = format!("{}.svg.thisextensioniswayover16chars", "a".repeat(116));
    let truncated_svg_item = OutboxItem {
        schema: OUTBOX_SCHEMA,
        id: "OBX_SVG_TRUNCATED".into(),
        created_at: "2026-12-06T00:00:00Z".into(),
        channel_id: OWNER_DM_ID.into(),
        thread_ts: None,
        title: "Truncated SVG".into(),
        filename: truncated_name,
        rel_path: "files/truncated-svg.bin".into(),
        preview_rel_path: None,
        initial_comment: None,
        teaser: None,
        snippet_type: None,
        mode: OutboxDeliveryMode::FileUpload,
    };

    // 3. `HtmlWithPreview` carrying a trailing-space `.svg ` companion preview.
    let html_svg_preview_item = OutboxItem {
        schema: OUTBOX_SCHEMA,
        id: "OBX_HTML_SVG_PREVIEW".into(),
        created_at: "2026-12-06T00:00:00Z".into(),
        channel_id: OWNER_DM_ID.into(),
        thread_ts: None,
        title: "HTML With SVG Preview".into(),
        filename: "report.html".into(),
        rel_path: "files/report.html".into(),
        preview_rel_path: Some("files/123-preview.svg ".into()),
        initial_comment: None,
        teaser: Some("Sneaky SVG preview".into()),
        snippet_type: Some("html".into()),
        mode: OutboxDeliveryMode::HtmlWithPreview,
    };

    let manifest_text = format!(
        "{}\n{}\n{}\n",
        serde_json::to_string(&trailing_svg_item).unwrap(),
        serde_json::to_string(&truncated_svg_item).unwrap(),
        serde_json::to_string(&html_svg_preview_item).unwrap(),
    );
    std::fs::write(files::outbox_manifest_path(&main_home), manifest_text).unwrap();

    let (mock_http, tx_ws, _guard) = spawn_bridge_daemon(&env, MockSlackState::default());

    let results = wait_until(Duration::from_secs(10), || {
        let res = files::read_outbox_results(&main_home);
        (res.len() >= 3).then_some(res)
    });

    for id in [
        "OBX_SVG_TRAILING_SPACE",
        "OBX_SVG_TRUNCATED",
        "OBX_HTML_SVG_PREVIEW",
    ] {
        let r = results
            .iter()
            .find(|r| r.id == id)
            .unwrap_or_else(|| panic!("missing rejection result for {id}: {results:?}"));
        assert_eq!(r.status, OutboxStatus::Rejected, "{r:?}");
    }

    // Confirm ZERO calls to files.getUploadURLExternal or any upload endpoint.
    std::thread::sleep(Duration::from_millis(200));
    let upload_calls: Vec<RecordedRequest> = mock_http
        .snapshot()
        .into_iter()
        .filter(|r| {
            r.path == "/files.getUploadURLExternal"
                || r.path.starts_with("/external-upload/")
                || r.path == "/files.completeUploadExternal"
        })
        .collect();
    assert!(
        upload_calls.is_empty(),
        "obfuscated SVG bypass attempts must make ZERO calls to files.getUploadURLExternal: {upload_calls:?}"
    );

    drop(tx_ws);
}
