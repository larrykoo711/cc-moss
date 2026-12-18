//! End-to-end tests for T2.2 (Smart Slack Deliverable Router: Canvas + access.set,
//! Free-plan `.md` fallback, `.html` + `.png` preview delivery, `.svg` hard intercept,
//! and Plane B channel worker CLI scope isolation):
//! - Paid Canvas (`canvases.create` receives AST-sanitized Markdown + redacted secrets →
//!   immediately calls `canvases.access.set` → posts 3-line teaser + Canvas link)
//! - Free-plan fallback (`free_teams_cannot_create_standalone_canvases` seamlessly falls back
//!   to 3-step `.md` upload with 3-line teaser and zero Bearer on presigned URL)
//! - Interactive `.html` + `.png` preview delivery (two 3-step uploads: `.png` with 3-line
//!   teaser first, `.html` with browser-open hint second, zero Bearer on presigned URLs)
//! - Hard `.svg` intercept (`PATH=""` → fails cleanly with actionable hint and 0 staged/uploaded files)
//! - Channel worker CLI scope isolation (unforgeable cwd ceiling blocks Owner DM, other channels,
//!   `../../USER.md`, and symlinks; legitimate same-channel file stages only into `<worker_home>/outbox/`)
//!
//! 100% isolated: temporary `HOME` / `CC_MOSS_STATE_DIR` / `CC_MOSS_CONFIG`,
//! loopback HTTP/WS mock servers, `FileSecretStore`, `[moss] enabled = false`.

mod common;

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use moss_core::moss;
use moss_core::slack::files;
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
    received_at: Instant,
}

impl RecordedRequest {
    fn body_text(&self) -> String {
        String::from_utf8_lossy(&self.body_bytes).into_owned()
    }
}

#[derive(Default)]
struct MockSlackState {
    canvas_create_error: Option<String>,
    fail_get_upload_url_error: Option<String>,
    rate_limit_access_set_remaining: u32,
    rate_limit_upload_filename_substring: Option<String>,
    rate_limit_upload_remaining: u32,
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
        let base_url = format!("http://{addr}");
        let base_bg = base_url.clone();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let reqs_bg = Arc::clone(&requests);
        let state = Arc::new(Mutex::new(initial_state));
        let state_bg = Arc::clone(&state);
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);

        let handle = std::thread::spawn(move || {
            let mut upload_seq = 1u64;
            let mut canvas_seq = 1u64;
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
                        let is_json = req
                            .content_type
                            .to_ascii_lowercase()
                            .contains("application/json");

                        if req.path.starts_with("/external-upload/") {
                            let resp = "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 2\r\nConnection: close\r\n\r\nOK";
                            let _ = stream.write_all(resp.as_bytes());
                            let _ = stream.flush();
                            continue;
                        }

                        if req.path == "/canvases.access.set" {
                            let mut st = state_bg.lock().unwrap();
                            if st.rate_limit_access_set_remaining > 0 {
                                st.rate_limit_access_set_remaining -= 1;
                                drop(st);
                                let body = r#"{"ok":false,"error":"ratelimited"}"#;
                                let resp = format!(
                                    "HTTP/1.1 429 Too Many Requests\r\nRetry-After: 1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                    body.len(),
                                    body
                                );
                                let _ = stream.write_all(resp.as_bytes());
                                let _ = stream.flush();
                                continue;
                            }
                        }

                        if req.path == "/files.getUploadURLExternal" {
                            let mut st = state_bg.lock().unwrap();
                            let matches_sub = st
                                .rate_limit_upload_filename_substring
                                .as_deref()
                                .is_some_and(|sub| req.body_text().contains(sub));
                            if st.rate_limit_upload_remaining > 0 && matches_sub {
                                st.rate_limit_upload_remaining -= 1;
                                drop(st);
                                let body = r#"{"ok":false,"error":"ratelimited"}"#;
                                let resp = format!(
                                    "HTTP/1.1 429 Too Many Requests\r\nRetry-After: 1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                    body.len(),
                                    body
                                );
                                let _ = stream.write_all(resp.as_bytes());
                                let _ = stream.flush();
                                continue;
                            }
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
                                    "id": CHAN_ALLOWED_ID,
                                    "name": "ops-prod",
                                    "is_private": false,
                                    "num_members": 4,
                                    "topic": {"value": "Ops"},
                                    "purpose": {"value": "Ops"}
                                }],
                                "response_metadata": {"next_cursor": ""}
                            }),
                            "/conversations.info" => json!({
                                "ok": true,
                                "channel": {
                                    "id": CHAN_ALLOWED_ID,
                                    "name": "ops-prod",
                                    "is_private": false,
                                    "num_members": 4,
                                    "topic": {"value": "Ops"},
                                    "purpose": {"value": "Ops"}
                                }
                            }),
                            "/canvases.create" => {
                                if !is_json {
                                    json!({"ok": false, "error": "expected_json"})
                                } else if let Some(err) =
                                    state_bg.lock().unwrap().canvas_create_error.clone()
                                {
                                    json!({"ok": false, "error": err})
                                } else {
                                    let cid = format!("F0CANVAS{canvas_seq:03}");
                                    let url =
                                        format!("https://demo.slack.com/docs/{TEAM_ID}/{cid}");
                                    canvas_seq += 1;
                                    json!({
                                        "ok": true,
                                        "canvas_id": cid,
                                        "url": url
                                    })
                                }
                            }
                            "/canvases.access.set" => {
                                if !is_json {
                                    json!({"ok": false, "error": "expected_json"})
                                } else {
                                    let parsed: Value =
                                        serde_json::from_slice(&req.body_bytes).unwrap_or_default();
                                    let has_dm_in_channel_ids = parsed
                                        .get("channel_ids")
                                        .and_then(Value::as_array)
                                        .is_some_and(|arr| {
                                            arr.iter()
                                                .filter_map(Value::as_str)
                                                .any(|c| c.starts_with('D'))
                                        });
                                    if has_dm_in_channel_ids {
                                        // Match real Slack API: D... IDs in channel_ids fail with invalid_arguments.
                                        json!({"ok": false, "error": "invalid_arguments"})
                                    } else {
                                        json!({"ok": true})
                                    }
                                }
                            }
                            "/files.getUploadURLExternal" => {
                                if !is_form {
                                    json!({"ok": false, "error": "expected_form"})
                                } else if let Some(err) =
                                    state_bg.lock().unwrap().fail_get_upload_url_error.clone()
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
            state,
            stop,
            handle: Some(handle),
        }
    }

    fn snapshot(&self) -> Vec<RecordedRequest> {
        self.requests.lock().unwrap().clone()
    }

    fn clear_requests(&self) {
        self.requests.lock().unwrap().clear();
    }

    fn set_canvas_error(&self, err: Option<&str>) {
        self.state.lock().unwrap().canvas_create_error = err.map(str::to_string);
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
        received_at: Instant::now(),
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
    }

    fn cli(&self) -> std::process::Command {
        let mut cmd = common::bin();
        cmd.env("HOME", self.home())
            .env("CC_MOSS_STATE_DIR", self.state())
            .env("CC_MOSS_CONFIG", self.config())
            .env(TEST_SECRETS_FILE_ENV, self.secrets_file())
            .env(FORBID_KEYCHAIN_ENV, "1")
            .env("CC_MOSS_LANG", "en")
            .env_remove("CC_MOSS_BRAIN_SCOPE")
            .env_remove("CC_MOSS_ROLE");
        cmd
    }
}

struct DaemonGuard {
    child: std::process::Child,
    tx_ws: Option<std::sync::mpsc::Sender<String>>,
    ws_thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for DaemonGuard {
    fn drop(&mut self) {
        // Close the WS sender first so `ws_thread` wakes from `rx_ws.recv()` immediately.
        drop(self.tx_ws.take());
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
) -> (MockSlackHttp, DaemonGuard) {
    spawn_bridge_daemon_with_chrome(env, mock_state, None)
}

fn spawn_bridge_daemon_with_chrome(
    env: &IsolatedEnv,
    mock_state: MockSlackState,
    chrome_bin_override: Option<&str>,
) -> (MockSlackHttp, DaemonGuard) {
    common::debug_only();
    let ws_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let ws_addr = ws_listener.local_addr().unwrap();
    let ws_url = format!("ws://{ws_addr}");

    let (tx_ws, rx_ws) = std::sync::mpsc::channel::<String>();
    let ws_connected = Arc::new(AtomicBool::new(false));
    let ws_connected_bg = Arc::clone(&ws_connected);

    let ws_thread = std::thread::spawn(move || {
        let Ok((stream, _)) = ws_listener.accept() else {
            return;
        };
        let Ok(mut ws) = tungstenite::accept(stream) else {
            return;
        };
        ws_connected_bg.store(true, Ordering::Relaxed);
        let _ = ws.send(Message::Text(
            r#"{"type":"hello","num_connections":1}"#.into(),
        ));
        while let Ok(frame_text) = rx_ws.recv() {
            if ws.send(Message::Text(frame_text)).is_err() {
                break;
            }
            let _ = ws.read();
        }
        let _ = ws.close(None);
    });

    let mock_http = MockSlackHttp::start(ws_url, mock_state);

    let mut cmd = common::bin();
    cmd.env("HOME", env.home())
        .env("CC_MOSS_STATE_DIR", env.state())
        .env("CC_MOSS_CONFIG", env.config())
        .env(TEST_SECRETS_FILE_ENV, env.secrets_file())
        .env(FORBID_KEYCHAIN_ENV, "1")
        .env(
            moss_core::slack::api::TEST_API_BASE_ENV,
            &mock_http.base_url,
        )
        .env("CC_MOSS_SLACK_BURST_MS", "0")
        .env("CC_MOSS_LANG", "en")
        .args(["daemon", "run"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(chrome_bin) = chrome_bin_override {
        cmd.env(moss_core::slack::visual_brief::CHROME_BIN_ENV, chrome_bin);
    }
    let child = cmd.spawn().unwrap();

    let deadline = Instant::now() + Duration::from_secs(10);
    while !ws_connected.load(Ordering::Relaxed) {
        assert!(Instant::now() < deadline, "timed out waiting for WS hello");
        std::thread::sleep(Duration::from_millis(20));
    }

    (
        mock_http,
        DaemonGuard {
            child,
            tx_ws: Some(tx_ws),
            ws_thread: Some(ws_thread),
        },
    )
}

// ===========================================================================
// 1. Mutation Red-Signal #3: Paid Canvas (create + access.set) & Free Fallback
// ===========================================================================

#[test]
fn canvas_calls_access_set_and_falls_back_to_md_on_free_plan() {
    let env = IsolatedEnv::new();
    env.write_config();
    let (mock_http, _guard) = spawn_bridge_daemon(&env, MockSlackState::default());

    // Part A (Paid Canvas): AST-sanitizes h4 + quote list + secret, calls canvases.create
    // followed immediately by canvases.access.set, then posts 3-line teaser + Canvas link.
    let report_path = env.dir.path().join("report.md");
    std::fs::write(
        &report_path,
        concat!(
            "# Q4 Architecture Review\n\
         Latency dropped 38% across edge workers.\n\
         #### Deep Subheading\n\
         > - Nested quote bullet item\n\
         Secret token xox",
            "b-1234567890-leakedcanvas999 must never leave host.\n"
        ),
    )
    .unwrap();

    let out_paid = env
        .cli()
        .args([
            "moss",
            "deliver",
            report_path.to_str().unwrap(),
            "--channel",
            OWNER_DM_ID,
            "--thread",
            "1733000100.000100",
            "--title",
            "Q4 Review",
            "--canvas",
            "--wait",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        out_paid.status.success(),
        "paid canvas deliver failed: stdout={} stderr={}",
        String::from_utf8_lossy(&out_paid.stdout),
        String::from_utf8_lossy(&out_paid.stderr)
    );
    let paid_json: Value = serde_json::from_slice(&out_paid.stdout).unwrap();
    assert_eq!(paid_json["status"], "sent");
    assert_eq!(paid_json["mode"], "canvas_or_md");
    let canvas_id = paid_json["canvas_id"].as_str().unwrap().to_string();
    assert!(canvas_id.starts_with("F0CANVAS"), "{paid_json}");

    let paid_reqs = mock_http.snapshot();
    let create_idx = paid_reqs
        .iter()
        .position(|r| r.path == "/canvases.create")
        .expect("must call canvases.create");
    let access_idx = paid_reqs
        .iter()
        .position(|r| r.path == "/canvases.access.set")
        .expect("must call canvases.access.set after canvases.create");
    let post_idx = paid_reqs
        .iter()
        .rposition(|r| r.path == "/chat.postMessage")
        .expect("must post teaser + Canvas link");
    assert!(
        create_idx < access_idx && access_idx < post_idx,
        "expected ordering create({create_idx}) < access.set({access_idx}) < postMessage({post_idx})"
    );

    let create_req = &paid_reqs[create_idx];
    assert!(create_req
        .content_type
        .to_ascii_lowercase()
        .contains("application/json"));
    assert_eq!(create_req.authorization, format!("Bearer {BOT_TOKEN}"));
    let create_body: Value = serde_json::from_slice(&create_req.body_bytes).unwrap();
    assert_eq!(create_body["title"], "Q4 Review");
    assert_eq!(create_body["document_content"]["type"], "markdown");
    let sent_md = create_body["document_content"]["markdown"]
        .as_str()
        .unwrap();
    assert!(sent_md.contains("### Deep Subheading"), "{sent_md}");
    assert!(!sent_md.contains("#### "), "{sent_md}");
    assert!(
        sent_md.contains("> • Nested quote bullet item"),
        "{sent_md}"
    );
    assert!(sent_md.contains("[REDACTED]"), "{sent_md}");
    assert!(!sent_md.contains("xoxb-"), "{sent_md}");

    let access_req = &paid_reqs[access_idx];
    assert!(access_req
        .content_type
        .to_ascii_lowercase()
        .contains("application/json"));
    assert_eq!(access_req.authorization, format!("Bearer {BOT_TOKEN}"));
    let access_body: Value = serde_json::from_slice(&access_req.body_bytes).unwrap();
    assert_eq!(access_body["canvas_id"], canvas_id);
    assert_eq!(access_body["access_level"], "read");
    assert_eq!(access_body["user_ids"], json!([OWNER_ID]));
    assert!(
        access_body.get("channel_ids").is_none(),
        "DM canvases.access.set must use user_ids rather than channel_ids: {access_body}"
    );

    let post_body: Value = serde_json::from_slice(&paid_reqs[post_idx].body_bytes).unwrap();
    assert_eq!(post_body["channel"], OWNER_DM_ID);
    assert_eq!(post_body["thread_ts"], "1733000100.000100");
    let post_str = post_body.to_string();
    assert!(
        post_str.contains(&format!(
            "https://demo.slack.com/docs/{TEAM_ID}/{canvas_id}"
        )),
        "postMessage must include Canvas link: {post_str}"
    );
    assert!(
        post_str.contains("Latency dropped 38%"),
        "postMessage must include 3-line teaser: {post_str}"
    );

    // Part B (Free team fallback): canvases.create returns `free_teams_cannot_create_standalone_canvases`;
    // bridge seamlessly falls back to 3-step `.md` upload with 3-line teaser and zero Bearer on upload URL.
    mock_http.clear_requests();
    mock_http.set_canvas_error(Some("free_teams_cannot_create_standalone_canvases"));

    let free_report_path = env.dir.path().join("free-report.md");
    std::fs::write(
        &free_report_path,
        concat!(
            "# Free Workspace Report\n\
         Database migration finished with zero downtime.\n\
         Follow-up token xox",
            "b-1234567890-freeplansecret9 redacted.\n"
        ),
    )
    .unwrap();

    let out_free = env
        .cli()
        .args([
            "moss",
            "deliver",
            free_report_path.to_str().unwrap(),
            "--channel",
            OWNER_DM_ID,
            "--thread",
            "1733000200.000100",
            "--title",
            "Free Plan Report",
            "--canvas",
            "--wait",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        out_free.status.success(),
        "free-plan fallback deliver failed: stdout={} stderr={}",
        String::from_utf8_lossy(&out_free.stdout),
        String::from_utf8_lossy(&out_free.stderr)
    );
    let free_json: Value = serde_json::from_slice(&out_free.stdout).unwrap();
    assert_eq!(free_json["status"], "sent");
    assert!(free_json["canvas_id"].is_null(), "{free_json}");
    let uploaded_fid = free_json["slack_file_id"].as_str().unwrap();
    assert!(uploaded_fid.starts_with("F0UPLOAD"), "{free_json}");

    let free_reqs = mock_http.snapshot();
    assert!(
        free_reqs.iter().any(|r| r.path == "/canvases.create"),
        "should try canvases.create first"
    );
    assert!(
        !free_reqs.iter().any(|r| r.path == "/canvases.access.set"),
        "must not call canvases.access.set when canvases.create failed"
    );
    let step1 = free_reqs
        .iter()
        .find(|r| r.path == "/files.getUploadURLExternal")
        .expect("must fall back to files.getUploadURLExternal");
    assert!(step1.body_text().contains("filename=free-report.md"));

    let step2 = free_reqs
        .iter()
        .find(|r| r.path.starts_with("/external-upload/"))
        .expect("must upload bytes to presigned URL");
    assert_eq!(step2.method, "POST");
    assert!(
        step2.authorization.is_empty(),
        "presigned upload URL MUST NOT receive Authorization header: {:?}",
        step2.authorization
    );
    let uploaded_text = step2.body_text();
    assert!(uploaded_text.contains("[REDACTED]"), "{uploaded_text}");
    assert!(!uploaded_text.contains("xoxb-"), "{uploaded_text}");

    let step3 = free_reqs
        .iter()
        .find(|r| r.path == "/files.completeUploadExternal")
        .expect("must complete fallback .md upload");
    let step3_body: Value = serde_json::from_slice(&step3.body_bytes).unwrap();
    assert_eq!(step3_body["channel_id"], OWNER_DM_ID);
    assert_eq!(step3_body["thread_ts"], "1733000200.000100");
    assert!(step3_body.get("blocks").is_none());
    let comment = step3_body["initial_comment"].as_str().unwrap();
    assert!(
        comment.contains("Database migration finished"),
        "fallback .md upload must include 3-line teaser: {comment}"
    );
}

// ===========================================================================
// 2. Interactive `.html` + `.png` Preview Delivery
// ===========================================================================

#[test]
fn html_artifact_delivers_teaser_preview_png_and_html_attachment() {
    let env = IsolatedEnv::new();
    env.write_config();
    let (mock_http, _guard) = spawn_bridge_daemon(&env, MockSlackState::default());

    let html_path = env.dir.path().join("playground.html");
    let html_bytes = b"<!DOCTYPE html><html><head><title>Perf Playground</title></head><body><h1>Interactive Chart</h1></body></html>";
    std::fs::write(&html_path, html_bytes).unwrap();

    let preview_path = env.dir.path().join("preview.png");
    let preview_bytes = b"\x89PNG\r\n\x1a\nFAKE_PNG_PREVIEW_PAYLOAD";
    std::fs::write(&preview_path, preview_bytes).unwrap();

    let out = env
        .cli()
        .args([
            "moss",
            "deliver",
            html_path.to_str().unwrap(),
            "--preview",
            preview_path.to_str().unwrap(),
            "--channel",
            OWNER_DM_ID,
            "--thread",
            "1733000300.000100",
            "--teaser",
            "摘要1\n摘要2",
            "--wait",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "html+preview deliver failed: stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let receipt: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(receipt["status"], "sent");
    assert_eq!(receipt["mode"], "html_with_preview");
    assert_eq!(receipt["has_preview"], true);
    let fid_str = receipt["slack_file_id"].as_str().unwrap();
    assert!(
        fid_str.contains(','),
        "expected both preview and html file IDs recorded: {receipt}"
    );

    let reqs = mock_http.snapshot();
    let step1s: Vec<&RecordedRequest> = reqs
        .iter()
        .filter(|r| r.path == "/files.getUploadURLExternal")
        .collect();
    let step2s: Vec<&RecordedRequest> = reqs
        .iter()
        .filter(|r| r.path.starts_with("/external-upload/"))
        .collect();
    let step3s: Vec<&RecordedRequest> = reqs
        .iter()
        .filter(|r| r.path == "/files.completeUploadExternal")
        .collect();

    assert_eq!(step1s.len(), 2, "must upload preview + html: {step1s:?}");
    assert_eq!(step2s.len(), 2, "{step2s:?}");
    assert_eq!(step3s.len(), 2, "{step3s:?}");

    // Both presigned external uploads MUST carry ZERO Authorization header.
    for (idx, s2) in step2s.iter().enumerate() {
        assert!(
            s2.authorization.is_empty(),
            "presigned upload #{idx} MUST NOT send Authorization header: {:?}",
            s2.authorization
        );
    }

    // First upload = .png preview with the 3-line teaser.
    assert!(
        step1s[0].body_text().contains("filename=preview.png"),
        "{}",
        step1s[0].body_text()
    );
    assert_eq!(step2s[0].body_bytes, preview_bytes);
    let complete_preview: Value = serde_json::from_slice(&step3s[0].body_bytes).unwrap();
    assert_eq!(complete_preview["channel_id"], OWNER_DM_ID);
    assert_eq!(complete_preview["thread_ts"], "1733000300.000100");
    assert_eq!(complete_preview["initial_comment"], "摘要1\n摘要2");

    // Second upload = .html attachment with browser-open hint.
    assert!(
        step1s[1].body_text().contains("filename=playground.html"),
        "{}",
        step1s[1].body_text()
    );
    assert_eq!(step2s[1].body_bytes, html_bytes);
    let complete_html: Value = serde_json::from_slice(&step3s[1].body_bytes).unwrap();
    assert_eq!(complete_html["channel_id"], OWNER_DM_ID);
    assert_eq!(complete_html["thread_ts"], "1733000300.000100");
    let html_comment = complete_html["initial_comment"].as_str().unwrap();
    assert!(html_comment.contains(".html"), "{html_comment}");
    assert!(
        html_comment.contains("browser") || html_comment.contains("浏览器"),
        "html upload must include browser-open hint: {html_comment}"
    );
}

// ===========================================================================
// 3. Hard `.svg` Intercept (Never Uploads Raw `.svg`)
// ===========================================================================

#[test]
fn svg_delivery_is_intercepted_and_never_uploads_raw_svg() {
    let env = IsolatedEnv::new();
    env.write_config();
    let (mock_http, _guard) = spawn_bridge_daemon(&env, MockSlackState::default());

    let svg_path = env.dir.path().join("diagram.svg");
    std::fs::write(
        &svg_path,
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="80" height="30"><text>No Raw SVG</text></svg>"#,
    )
    .unwrap();

    // Clear PATH so neither `rsvg-convert` nor `magick` is found.
    let out = env
        .cli()
        .env("PATH", "")
        .args([
            "moss",
            "deliver",
            svg_path.to_str().unwrap(),
            "--channel",
            OWNER_DM_ID,
        ])
        .output()
        .unwrap();
    assert!(
        !out.status.success(),
        "delivering raw .svg without rasterizer MUST fail non-zero"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("rsvg-convert") || stderr.contains("magick") || stderr.contains(".svg"),
        "expected actionable SVG rasterizer error, got: {stderr}"
    );

    // Verify 0 outbox items staged and 0 upload API calls made.
    let main_home = moss::home_dir(&env.state());
    assert!(
        files::read_pending_outbox(&main_home).is_empty(),
        "must not stage any outbox item when SVG rasterization fails"
    );
    let outbox_files = files::outbox_files_dir(&main_home);
    if outbox_files.exists() {
        assert_eq!(
            std::fs::read_dir(&outbox_files).unwrap().count(),
            0,
            "outbox/files must remain empty"
        );
    }

    std::thread::sleep(Duration::from_millis(200));
    let reqs = mock_http.snapshot();
    assert!(
        !reqs.iter().any(|r| r.path == "/files.getUploadURLExternal"
            || r.path.starts_with("/external-upload/")
            || r.path == "/files.completeUploadExternal"),
        "no Slack file upload API may fire for blocked raw .svg: {reqs:?}"
    );
}

// ===========================================================================
// 4. Mutation Red-Signal #4: Channel Worker CLI Isolation
// ===========================================================================

#[test]
fn channel_worker_deliver_cli_cannot_target_other_channel_or_dm() {
    let env = IsolatedEnv::new();
    env.write_config();

    let main_home = moss::home_dir(&env.state());
    std::fs::create_dir_all(&main_home).unwrap();
    let owner_secret = main_home.join("USER.md");
    std::fs::write(&owner_secret, "# Owner Private\nSecret personal notes.\n").unwrap();

    let worker_home = moss::home::worker_home_dir(&env.state(), CHAN_ALLOWED_ID).unwrap();
    std::fs::create_dir_all(&worker_home).unwrap();
    let worker_report = worker_home.join("ops-summary.md");
    std::fs::write(&worker_report, "# Ops Summary\nAll pods healthy.\n").unwrap();

    // Symlink inside worker home pointing up to Plane A USER.md.
    let sneaky_link = worker_home.join("sneaky-user.md");
    std::os::unix::fs::symlink(&owner_secret, &sneaky_link).unwrap();

    // (a) Channel worker targeting Owner DM (even with CC_MOSS_BRAIN_SCOPE unset) MUST fail.
    let dm_attempt = env
        .cli()
        .current_dir(&worker_home)
        .args([
            "moss",
            "deliver",
            "ops-summary.md",
            "--channel",
            OWNER_DM_ID,
        ])
        .output()
        .unwrap();
    assert!(
        !dm_attempt.status.success(),
        "channel worker must NEVER deliver to Owner DM"
    );

    // (b) Channel worker targeting another channel MUST fail.
    let other_ch_attempt = env
        .cli()
        .current_dir(&worker_home)
        .args([
            "moss",
            "deliver",
            "ops-summary.md",
            "--channel",
            CHAN_OTHER_ID,
        ])
        .output()
        .unwrap();
    assert!(
        !other_ch_attempt.status.success(),
        "channel worker must NEVER deliver to another channel"
    );

    // (c) Channel worker attempting to exfiltrate Plane A `../../USER.md` (even forging
    //     CC_MOSS_BRAIN_SCOPE=owner) MUST fail.
    let exfil_parent = env
        .cli()
        .current_dir(&worker_home)
        .env("CC_MOSS_BRAIN_SCOPE", "owner")
        .args([
            "moss",
            "deliver",
            "../../USER.md",
            "--channel",
            CHAN_ALLOWED_ID,
        ])
        .output()
        .unwrap();
    assert!(
        !exfil_parent.status.success(),
        "channel worker must NEVER exfiltrate Plane A ../../USER.md"
    );

    // (d) Channel worker attempting symlink exfiltration MUST fail.
    let exfil_symlink = env
        .cli()
        .current_dir(&worker_home)
        .args([
            "moss",
            "deliver",
            "sneaky-user.md",
            "--channel",
            CHAN_ALLOWED_ID,
        ])
        .output()
        .unwrap();
    assert!(
        !exfil_symlink.status.success(),
        "channel worker must NEVER follow symlink to Plane A"
    );

    // Zero outbox items staged anywhere after all four blocked attempts.
    assert!(files::read_pending_outbox(&main_home).is_empty());
    assert!(files::read_pending_outbox(&worker_home).is_empty());

    // (e) Legitimate delivery from `<worker_home>` to its OWN bound channel succeeds and
    //     stages strictly inside `<worker_home>/outbox/` (NOT `<state>/moss/outbox/`).
    let ok_deliver = env
        .cli()
        .current_dir(&worker_home)
        .args([
            "moss",
            "deliver",
            "ops-summary.md",
            "--channel",
            CHAN_ALLOWED_ID,
            "--thread",
            "1733000400.000100",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        ok_deliver.status.success(),
        "legitimate same-channel worker deliver failed: stdout={} stderr={}",
        String::from_utf8_lossy(&ok_deliver.stdout),
        String::from_utf8_lossy(&ok_deliver.stderr)
    );
    let ok_json: Value = serde_json::from_slice(&ok_deliver.stdout).unwrap();
    assert_eq!(ok_json["status"], "queued");
    assert_eq!(ok_json["channel_id"], CHAN_ALLOWED_ID);

    assert!(
        files::read_pending_outbox(&main_home).is_empty(),
        "Plane B worker deliver must NEVER write to Plane A outbox"
    );
    let worker_pending = files::read_pending_outbox(&worker_home);
    assert_eq!(worker_pending.len(), 1);
    assert_eq!(worker_pending[0].channel_id, CHAN_ALLOWED_ID);
    assert_eq!(
        worker_pending[0].thread_ts.as_deref(),
        Some("1733000400.000100")
    );
}

// ===========================================================================
// 5. P0-1 + P1-3: Steward OwnerMain Source Boundary & Internal Secret Block
// ===========================================================================

#[test]
fn steward_owner_main_deliver_blocks_host_files_and_internal_secrets() {
    let env = IsolatedEnv::new();
    env.write_config();

    let outside_secret = env.dir.path().join("host-secret.txt");
    std::fs::write(&outside_secret, "TOP_SECRET_HOST_CREDENTIAL\n").unwrap();

    let main_home = moss::home_dir(&env.state());
    std::fs::create_dir_all(main_home.join(".claude")).unwrap();
    std::fs::create_dir_all(main_home.join("reports")).unwrap();
    std::fs::write(
        main_home.join(".claude/settings.local.json"),
        r#"{"apiKey":"sk-ant-secret"}"#,
    )
    .unwrap();
    std::fs::write(main_home.join("brain.db"), b"sqlite-internal-bytes").unwrap();
    std::fs::write(main_home.join("chat.jsonl"), "{\"id\":\"1\"}\n").unwrap();
    std::fs::write(
        main_home.join("reports/q4.md"),
        "# Q4 Report\nLatency improved 42%.\n",
    )
    .unwrap();
    // Ancestor symlink inside `<state>/moss/` pointing to `reports/`.
    std::os::unix::fs::symlink(main_home.join("reports"), main_home.join("link_reports")).unwrap();

    // (a) OwnerMain invoked with `CC_MOSS_ROLE=moss` in Steward mode MUST refuse host files
    //     outside `<state>/moss/`.
    let host_attempt = env
        .cli()
        .env("CC_MOSS_ROLE", "moss")
        .args([
            "moss",
            "deliver",
            outside_secret.to_str().unwrap(),
            "--channel",
            CHAN_ALLOWED_ID,
        ])
        .output()
        .unwrap();
    assert!(
        !host_attempt.status.success(),
        "Steward OwnerMain with CC_MOSS_ROLE=moss MUST refuse host file outside moss home: stdout={} stderr={}",
        String::from_utf8_lossy(&host_attempt.stdout),
        String::from_utf8_lossy(&host_attempt.stderr),
    );

    // (b) Invoked from `<state>/moss/` (even without CC_MOSS_ROLE) MUST refuse internal
    //     `.claude/settings.local.json`, `brain.db`, `chat.jsonl`, and ancestor symlinks.
    for blocked_rel in [
        ".claude/settings.local.json",
        "brain.db",
        "chat.jsonl",
        "link_reports/q4.md",
    ] {
        let attempt = env
            .cli()
            .current_dir(&main_home)
            .args(["moss", "deliver", blocked_rel, "--channel", CHAN_ALLOWED_ID])
            .output()
            .unwrap();
        assert!(
            !attempt.status.success(),
            "Steward OwnerMain MUST refuse `{blocked_rel}`: stdout={} stderr={}",
            String::from_utf8_lossy(&attempt.stdout),
            String::from_utf8_lossy(&attempt.stderr),
        );
    }

    // Zero outbox entries staged after all blocked attempts.
    assert!(
        files::read_pending_outbox(&main_home).is_empty(),
        "blocked Steward OwnerMain attempts must leave 0 outbox entries"
    );

    // (c) Delivering a legitimate report inside `<state>/moss/reports/q4.md` succeeds.
    let ok = env
        .cli()
        .current_dir(&main_home)
        .env("CC_MOSS_ROLE", "moss")
        .args([
            "moss",
            "deliver",
            "reports/q4.md",
            "--channel",
            CHAN_ALLOWED_ID,
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        ok.status.success(),
        "delivering reports/q4.md inside Steward moss home should succeed: stdout={} stderr={}",
        String::from_utf8_lossy(&ok.stdout),
        String::from_utf8_lossy(&ok.stderr),
    );
    let ok_json: Value = serde_json::from_slice(&ok.stdout).unwrap();
    assert_eq!(ok_json["status"], "queued");
    assert_eq!(ok_json["filename"], "q4.md");
    assert_eq!(files::read_pending_outbox(&main_home).len(), 1);
}

// ===========================================================================
// 6. P1-2: HTTP 429 Backoff & Idempotent 2-Step Retry (Canvas + HTML Preview)
// ===========================================================================

#[test]
fn canvas_and_html_rate_limit_retries_without_duplicating_step_one() {
    let env = IsolatedEnv::new();
    env.write_config();

    let mock_state = MockSlackState {
        canvas_create_error: None,
        fail_get_upload_url_error: None,
        rate_limit_access_set_remaining: 1,
        rate_limit_upload_filename_substring: Some("filename=interactive.html".into()),
        rate_limit_upload_remaining: 1,
    };
    let (mock_http, _guard) = spawn_bridge_daemon(&env, mock_state);

    // Part A: Canvas — first `canvases.access.set` returns HTTP 429 (Retry-After: 1),
    // second returns 200 OK. `canvases.create` MUST be called EXACTLY ONCE.
    let report_path = env.dir.path().join("rate-limit-report.md");
    std::fs::write(
        &report_path,
        "# Rate Limit Resilience\nCanvas step 1 must never duplicate on step 2 HTTP 429.\n",
    )
    .unwrap();

    let out_canvas = env
        .cli()
        .args([
            "moss",
            "deliver",
            report_path.to_str().unwrap(),
            "--channel",
            OWNER_DM_ID,
            "--thread",
            "1733000500.000100",
            "--title",
            "Rate Limit Resilience",
            "--canvas",
            "--wait",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        out_canvas.status.success(),
        "canvas retry after 429 failed: stdout={} stderr={}",
        String::from_utf8_lossy(&out_canvas.stdout),
        String::from_utf8_lossy(&out_canvas.stderr),
    );
    let canvas_json: Value = serde_json::from_slice(&out_canvas.stdout).unwrap();
    assert_eq!(canvas_json["status"], "sent", "{canvas_json}");
    assert!(
        canvas_json["canvas_id"]
            .as_str()
            .is_some_and(|id| id.starts_with("F0CANVAS")),
        "{canvas_json}"
    );

    let canvas_reqs = mock_http.snapshot();
    let create_calls: Vec<&RecordedRequest> = canvas_reqs
        .iter()
        .filter(|r| r.path == "/canvases.create")
        .collect();
    let access_calls: Vec<&RecordedRequest> = canvas_reqs
        .iter()
        .filter(|r| r.path == "/canvases.access.set")
        .collect();
    assert_eq!(
        create_calls.len(),
        1,
        "canvases.create MUST be called EXACTLY ONCE across 429 retry (no orphan Canvas): {create_calls:?}"
    );
    assert_eq!(
        access_calls.len(),
        2,
        "canvases.access.set must retry once after 429 backoff: {access_calls:?}"
    );
    assert!(
        access_calls[1]
            .received_at
            .duration_since(access_calls[0].received_at)
            >= Duration::from_millis(800),
        "outbox backoff must respect Retry-After: 1s between attempts"
    );

    // Part B: HTML + Preview — `.png` preview succeeds, first `.html` upload returns HTTP 429
    // (Retry-After: 1), second `.html` upload succeeds. Preview MUST be uploaded EXACTLY ONCE.
    mock_http.clear_requests();

    let html_path = env.dir.path().join("interactive.html");
    std::fs::write(
        &html_path,
        b"<!DOCTYPE html><html><head><title>Retry Demo</title></head><body><h1>OK</h1></body></html>",
    )
    .unwrap();
    let preview_path = env.dir.path().join("snapshot.png");
    std::fs::write(&preview_path, b"\x89PNG\r\n\x1a\nPREVIEW_BYTES").unwrap();

    let out_html = env
        .cli()
        .args([
            "moss",
            "deliver",
            html_path.to_str().unwrap(),
            "--preview",
            preview_path.to_str().unwrap(),
            "--channel",
            OWNER_DM_ID,
            "--thread",
            "1733000600.000100",
            "--teaser",
            "Preview uploaded once even when HTML hits 429",
            "--wait",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        out_html.status.success(),
        "html+preview retry after 429 failed: stdout={} stderr={}",
        String::from_utf8_lossy(&out_html.stdout),
        String::from_utf8_lossy(&out_html.stderr),
    );
    let html_json: Value = serde_json::from_slice(&out_html.stdout).unwrap();
    assert_eq!(html_json["status"], "sent", "{html_json}");
    assert!(
        html_json["slack_file_id"]
            .as_str()
            .is_some_and(|s| s.contains(',')),
        "expected preview + html file IDs: {html_json}"
    );

    let html_reqs = mock_http.snapshot();
    let preview_step1s: Vec<&RecordedRequest> = html_reqs
        .iter()
        .filter(|r| {
            r.path == "/files.getUploadURLExternal"
                && r.body_text().contains("filename=snapshot.png")
        })
        .collect();
    let html_step1s: Vec<&RecordedRequest> = html_reqs
        .iter()
        .filter(|r| {
            r.path == "/files.getUploadURLExternal"
                && r.body_text().contains("filename=interactive.html")
        })
        .collect();
    assert_eq!(
        preview_step1s.len(),
        1,
        "preview .png MUST be uploaded EXACTLY ONCE across HTML 429 retry: {preview_step1s:?}"
    );
    assert_eq!(
        html_step1s.len(),
        2,
        "html upload must retry once after 429 backoff: {html_step1s:?}"
    );
    assert!(
        html_step1s[1]
            .received_at
            .duration_since(html_step1s[0].received_at)
            >= Duration::from_millis(800),
        "outbox backoff must respect Retry-After: 1s between HTML upload attempts"
    );
}

// ===========================================================================
// 7. Canvas `canvas_creation_failed` Graceful Fallback, `--as-file`, and `.txt`
// ===========================================================================

#[test]
fn canvas_creation_failed_falls_back_to_file_upload_and_supports_as_file_and_txt() {
    let env = IsolatedEnv::new();
    env.write_config();

    // Disable Chrome on the daemon so default Plan A `visual_brief` exercises its full
    // resilience chain: VisualBrief -> Canvas (`canvas_creation_failed`) -> `.md` upload.
    let (mock_http, _guard) = spawn_bridge_daemon_with_chrome(
        &env,
        MockSlackState {
            canvas_create_error: Some("canvas_creation_failed".into()),
            ..MockSlackState::default()
        },
        Some("/nonexistent/chrome-bin"),
    );

    // (a) Default Plan A `.md` containing Mermaid + compact table + `<br>`:
    //     Chrome unavailable -> falls back to `canvases.create` (sanitized) -> returns
    //     `canvas_creation_failed` -> seamlessly falls back to `files.uploadV2`.
    let md_path = env.dir.path().join("guardrails-report.md");
    std::fs::write(
        &md_path,
        "# Guardrails\n|Check|Rule|\n|---|---|\n|A|line1<br>line2|\n```mermaid\ngraph TD\n  A --> B\n```\n",
    )
    .unwrap();
    let out_md = env
        .cli()
        .args([
            "moss",
            "deliver",
            md_path.to_str().unwrap(),
            "--channel",
            OWNER_DM_ID,
            "--title",
            "Guardrails Report",
            "--teaser",
            "Visual brief -> Canvas -> md fallback check",
            "--wait",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        out_md.status.success(),
        "deliver .md after visual_brief + canvas_creation_failed should succeed via fallback: stdout={} stderr={}",
        String::from_utf8_lossy(&out_md.stdout),
        String::from_utf8_lossy(&out_md.stderr),
    );
    let md_json: Value = serde_json::from_slice(&out_md.stdout).unwrap();
    assert_eq!(md_json["status"], "sent", "{md_json}");
    assert_eq!(md_json["mode"], "visual_brief", "{md_json}");
    assert!(
        md_json["slack_file_id"].as_str().is_some(),
        "expected fallback slack_file_id: {md_json}"
    );
    assert!(
        md_json["canvas_id"].is_null(),
        "canvas_id must be null on fallback: {md_json}"
    );

    let reqs_after_md = mock_http.snapshot();
    assert_eq!(
        reqs_after_md
            .iter()
            .filter(|r| r.path == "/canvases.create")
            .count(),
        1,
        "expected exactly one canvases.create fallback attempt before .md upload"
    );
    // Verify `<br>` was sanitized and compact table dividers were normalized in Canvas payload.
    let canvas_req = reqs_after_md
        .iter()
        .find(|r| r.path == "/canvases.create")
        .unwrap();
    assert!(
        !canvas_req.body_text().contains("<br>"),
        "Canvas payload must sanitize `<br>` tags: {}",
        canvas_req.body_text()
    );
    assert!(
        canvas_req.body_text().contains("| --- | --- |"),
        "Canvas payload must normalize compact table divider rows: {}",
        canvas_req.body_text()
    );
    assert!(
        reqs_after_md
            .iter()
            .any(|r| r.path == "/files.completeUploadExternal"),
        "fallback must complete files.uploadV2"
    );

    // (b) `--as-file` forces direct file upload on `.md` without calling `canvases.create`.
    let count_before_as_file = mock_http.snapshot().len();
    let out_as_file = env
        .cli()
        .args([
            "moss",
            "deliver",
            md_path.to_str().unwrap(),
            "--channel",
            OWNER_DM_ID,
            "--as-file",
            "--wait",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        out_as_file.status.success(),
        "deliver --as-file failed: stdout={} stderr={}",
        String::from_utf8_lossy(&out_as_file.stdout),
        String::from_utf8_lossy(&out_as_file.stderr),
    );
    let as_file_json: Value = serde_json::from_slice(&out_as_file.stdout).unwrap();
    assert_eq!(as_file_json["status"], "sent", "{as_file_json}");
    assert_eq!(as_file_json["mode"], "file_upload", "{as_file_json}");
    let reqs_as_file = &mock_http.snapshot()[count_before_as_file..];
    assert!(
        !reqs_as_file.iter().any(|r| r.path == "/canvases.create"),
        "--as-file must bypass canvases.create completely"
    );

    // (c) Plain `.txt` bypasses Visual Brief and Canvas by default and uploads with `snippet_type=text`.
    let txt_path = env.dir.path().join("guardrails-copy.txt");
    std::fs::write(&txt_path, "Plain text deliverable copy\nLine 2\n").unwrap();
    let count_before_txt = mock_http.snapshot().len();
    let out_txt = env
        .cli()
        .args([
            "moss",
            "deliver",
            txt_path.to_str().unwrap(),
            "--channel",
            OWNER_DM_ID,
            "--wait",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        out_txt.status.success(),
        "deliver .txt failed: stdout={} stderr={}",
        String::from_utf8_lossy(&out_txt.stdout),
        String::from_utf8_lossy(&out_txt.stderr),
    );
    let txt_json: Value = serde_json::from_slice(&out_txt.stdout).unwrap();
    assert_eq!(txt_json["status"], "sent", "{txt_json}");
    assert_eq!(txt_json["mode"], "file_upload", "{txt_json}");
    let reqs_txt = &mock_http.snapshot()[count_before_txt..];
    assert!(
        !reqs_txt.iter().any(|r| r.path == "/canvases.create"),
        ".txt must bypass canvases.create by default"
    );
    assert!(
        reqs_txt.iter().any(|r| {
            r.path == "/files.getUploadURLExternal" && r.body_text().contains("snippet_type=text")
        }),
        ".txt upload must pass snippet_type=text"
    );

    // (d) `--canvas` and `--as-file` together must fail cleanly.
    let conflict = env
        .cli()
        .args([
            "moss",
            "deliver",
            md_path.to_str().unwrap(),
            "--channel",
            OWNER_DM_ID,
            "--canvas",
            "--as-file",
        ])
        .output()
        .unwrap();
    assert!(
        !conflict.status.success(),
        "--canvas and --as-file together must be rejected"
    );
}

// ===========================================================================
// 8. Plan A Visual Brief 2× Retina PNG & Automatic `.html` Preview Capture
// ===========================================================================

#[test]
fn visual_brief_delivers_retina_png_and_html_auto_preview_or_graceful_fallback() {
    let env = IsolatedEnv::new();
    env.write_config();
    let (mock_http, _guard) = spawn_bridge_daemon(&env, MockSlackState::default());

    // Part A: `.html` without `--preview` when Chrome is unavailable MUST still succeed
    // gracefully with `has_preview = false` and upload the `.html` alone.
    let html_no_chrome_path = env.dir.path().join("explainer-fallback.html");
    std::fs::write(
        &html_no_chrome_path,
        b"<!DOCTYPE html><html><head><title>Explainer Fallback</title></head><body><h1>Fallback OK</h1></body></html>",
    )
    .unwrap();
    let out_html_fb = env
        .cli()
        .env(
            moss_core::slack::visual_brief::CHROME_BIN_ENV,
            "/nonexistent/chrome-bin",
        )
        .args([
            "moss",
            "deliver",
            html_no_chrome_path.to_str().unwrap(),
            "--channel",
            OWNER_DM_ID,
            "--wait",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        out_html_fb.status.success(),
        ".html without Chrome must fall back cleanly: stdout={} stderr={}",
        String::from_utf8_lossy(&out_html_fb.stdout),
        String::from_utf8_lossy(&out_html_fb.stderr),
    );
    let fb_json: Value = serde_json::from_slice(&out_html_fb.stdout).unwrap();
    assert_eq!(fb_json["status"], "sent", "{fb_json}");
    assert_eq!(fb_json["mode"], "html_with_preview", "{fb_json}");
    assert_eq!(fb_json["has_preview"], false, "{fb_json}");

    // Parts B & C exercise real headless Chrome CDP rendering when installed on this host.
    if moss_core::slack::visual_brief::find_chrome_binary().is_err() {
        return;
    }

    // Part B: Default Plan A `.md` -> renders editorial 2× Retina PNG (1560px wide) and
    // uploads via `files.uploadV2` with teaser and zero `canvases.create` calls.
    mock_http.clear_requests();
    let brief_path = env.dir.path().join("launch-brief.md");
    std::fs::write(
        &brief_path,
        "\
# Release Launch Brief

> **Verdict**: Visual-first delivery cuts mobile scan time by 60%.

| Channel | Experience |
| --- | --- |
| iPhone Slack | Crisp 2x Retina card |
| Mac Desktop | Inline executive preview |

## Decisions
1. **Rollout Default**
   - **A（推荐）**: Enable Plan A Visual Brief PNG by default
   - **B**: Keep Canvas default
",
    )
    .unwrap();
    let out_brief = env
        .cli()
        .args([
            "moss",
            "deliver",
            brief_path.to_str().unwrap(),
            "--channel",
            OWNER_DM_ID,
            "--thread",
            "1733000700.000100",
            "--title",
            "Release Launch Brief",
            "--wait",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        out_brief.status.success(),
        "default Plan A visual_brief deliver failed: stdout={} stderr={}",
        String::from_utf8_lossy(&out_brief.stdout),
        String::from_utf8_lossy(&out_brief.stderr),
    );
    let brief_json: Value = serde_json::from_slice(&out_brief.stdout).unwrap();
    assert_eq!(brief_json["status"], "sent", "{brief_json}");
    assert_eq!(brief_json["mode"], "visual_brief", "{brief_json}");
    assert!(brief_json["canvas_id"].is_null(), "{brief_json}");
    assert!(
        brief_json["slack_file_id"]
            .as_str()
            .is_some_and(|id| id.starts_with("F0UPLOAD")),
        "{brief_json}"
    );

    let brief_reqs = mock_http.snapshot();
    assert!(
        !brief_reqs.iter().any(|r| r.path == "/canvases.create"),
        "Plan A Visual Brief must not call canvases.create when Chrome renders cleanly"
    );
    let step1 = brief_reqs
        .iter()
        .find(|r| r.path == "/files.getUploadURLExternal")
        .expect("must request upload URL for rendered PNG");
    assert!(
        step1.body_text().contains("filename=launch-brief.png"),
        "expected PNG filename, got: {}",
        step1.body_text()
    );
    let step2 = brief_reqs
        .iter()
        .find(|r| r.path.starts_with("/external-upload/"))
        .expect("must upload rendered PNG bytes");
    assert!(step2.authorization.is_empty());
    let (w, h) = moss_core::slack::visual_brief::png_dimensions(&step2.body_bytes)
        .expect("uploaded visual brief bytes must be a valid PNG");
    assert_eq!(
        w,
        moss_core::slack::visual_brief::DEFAULT_VIEWPORT_WIDTH * 2,
        "expected 1560px 2x Retina PNG width, got {w}x{h}"
    );
    assert!(h >= 400, "unexpected short PNG height: {w}x{h}");

    let step3 = brief_reqs
        .iter()
        .find(|r| r.path == "/files.completeUploadExternal")
        .expect("must complete visual brief PNG upload");
    let step3_body: Value = serde_json::from_slice(&step3.body_bytes).unwrap();
    assert_eq!(step3_body["channel_id"], OWNER_DM_ID);
    assert_eq!(step3_body["thread_ts"], "1733000700.000100");
    assert!(
        step3_body["initial_comment"]
            .as_str()
            .is_some_and(|c| c.contains("Release Launch Brief") || c.contains("Visual-first")),
        "visual brief upload must carry teaser initial_comment: {step3_body}"
    );

    // Part C: Interactive `.html` WITHOUT `--preview` auto-captures a 2× Retina PNG preview
    // and uploads preview PNG first + `.html` second.
    mock_http.clear_requests();
    let html_auto_path = env.dir.path().join("architecture-explainer.html");
    std::fs::write(
        &html_auto_path,
        "<!DOCTYPE html><html><head><title>Architecture Explainer</title>\
         <style>body{font-family:-apple-system,sans-serif;padding:32px;background:#f8fafc;color:#0f172a}\
         .card{background:#fff;border:1px solid #e2e8f0;border-radius:16px;padding:24px}</style></head>\
         <body><div class=\"card\"><h1>System Architecture</h1><p>Interactive diagram ready.</p></div></body></html>",
    )
    .unwrap();
    let out_html_auto = env
        .cli()
        .args([
            "moss",
            "deliver",
            html_auto_path.to_str().unwrap(),
            "--channel",
            OWNER_DM_ID,
            "--thread",
            "1733000800.000100",
            "--teaser",
            "Auto-captured HTML preview check",
            "--wait",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        out_html_auto.status.success(),
        ".html auto-preview deliver failed: stdout={} stderr={}",
        String::from_utf8_lossy(&out_html_auto.stdout),
        String::from_utf8_lossy(&out_html_auto.stderr),
    );
    let auto_json: Value = serde_json::from_slice(&out_html_auto.stdout).unwrap();
    assert_eq!(auto_json["status"], "sent", "{auto_json}");
    assert_eq!(auto_json["mode"], "html_with_preview", "{auto_json}");
    assert_eq!(auto_json["has_preview"], true, "{auto_json}");
    assert!(
        auto_json["slack_file_id"]
            .as_str()
            .is_some_and(|s| s.contains(',')),
        "expected both auto-preview PNG and .html file IDs: {auto_json}"
    );

    let auto_reqs = mock_http.snapshot();
    let auto_step2s: Vec<&RecordedRequest> = auto_reqs
        .iter()
        .filter(|r| r.path.starts_with("/external-upload/"))
        .collect();
    assert_eq!(
        auto_step2s.len(),
        2,
        "expected auto-captured preview PNG + .html upload"
    );
    let (pw, ph) = moss_core::slack::visual_brief::png_dimensions(&auto_step2s[0].body_bytes)
        .expect("first upload must be valid auto-captured PNG preview");
    assert_eq!(
        pw,
        moss_core::slack::visual_brief::HTML_PREVIEW_VIEWPORT_WIDTH * 2,
        "auto-captured HTML preview should be 1560px wide, got {pw}x{ph}"
    );
}
