//! End-to-end tests for Slack OAuth/Manifest, Keychain (exit-36 safe),
//! Fail-Closed policy, native Block Kit interactive questions, form-encoded
//! Slack Web API, Socket Mode immediate ACK, and the daemon Slack bridge.
//!
//! 100% isolated: local loopback HTTP/WebSocket mocks + file-backed test
//! SecretStore. Zero real network, zero real Keychain, zero real tmux.

mod common;

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Output, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use moss_core::ask::{self, By, NewAsk};
use moss_core::config::{MossMode, SlackConfig};
use moss_core::moss::{self, chat, inbox};
use moss_core::slack::api::{HttpSlackApi, PostMessageRequest, SlackApi};
use moss_core::slack::blockkit::{
    self, PresenceHint, PresenceState, ResolvedStatus, MODAL_CUSTOM_CALLBACK_ID,
};
use moss_core::slack::keychain::{
    self, FileSecretStore, SecretError, SecretStore, SlackTokens, FORBID_KEYCHAIN_ENV,
    TEST_SECRETS_FILE_ENV,
};
use moss_core::slack::policy::{
    authorize_ask_interaction, authorize_message, can_run_host_command, AuthDecision, ChannelKind,
    DenyReason, EventDedup, InboundMessage,
};
use moss_core::slack::socket::{self, IdleAction, SessionExit, SocketEvent, SocketFrame};
use moss_core::slot::{now_ms, rfc3339};
use serde_json::{json, Value};
use tungstenite::Message;

const BOT_TOKEN: &str = concat!("xox", "b-1234567890-abcdef1234567890");
const APP_TOKEN: &str = concat!("xap", "p-1-A01234567-1234567890-abcdef123456");
const OWNER_ID: &str = "U0123456789";
const BOT_USER_ID: &str = "U0BOT12345";
const DM_CHANNEL_ID: &str = "D0123456789";
const CHAN_ID: &str = "C0123456789";

#[derive(Debug, Clone)]
struct RecordedRequest {
    path: String,
    content_type: String,
    authorization: String,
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
                        let is_form = req
                            .content_type
                            .to_ascii_lowercase()
                            .contains("application/x-www-form-urlencoded");
                        let is_json = req
                            .content_type
                            .to_ascii_lowercase()
                            .contains("application/json");

                        let resp_body = match req.path.as_str() {
                            "/auth.test" => {
                                if !is_form {
                                    json!({"ok": false, "error": "invalid_content_type_expected_form"})
                                } else {
                                    json!({
                                        "ok": true,
                                        "team_id": "T01234567",
                                        "team": "demo-workspace",
                                        "user_id": BOT_USER_ID,
                                        "user": "moss",
                                        "bot_id": "B01234567"
                                    })
                                }
                            }
                            "/apps.connections.open" => {
                                if !is_form {
                                    json!({"ok": false, "error": "invalid_content_type_expected_form"})
                                } else {
                                    json!({
                                        "ok": true,
                                        "url": ws_url
                                    })
                                }
                            }
                            "/conversations.open" => {
                                if !is_form {
                                    json!({"ok": false, "error": "invalid_content_type_expected_form"})
                                } else {
                                    json!({
                                        "ok": true,
                                        "channel": { "id": DM_CHANNEL_ID }
                                    })
                                }
                            }
                            "/users.info" => {
                                if !is_form {
                                    json!({"ok": false, "error": "invalid_content_type_expected_form"})
                                } else {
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
                            }
                            "/chat.postMessage" => {
                                if !is_json {
                                    json!({"ok": false, "error": "invalid_content_type_expected_json"})
                                } else {
                                    let ts = format!("1700000000.{post_seq:06}");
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
                            }
                            "/chat.update" => {
                                if !is_json {
                                    json!({"ok": false, "error": "invalid_content_type_expected_json"})
                                } else {
                                    json!({"ok": true})
                                }
                            }
                            "/views.open" => {
                                if !is_json {
                                    json!({"ok": false, "error": "invalid_content_type_expected_json"})
                                } else {
                                    json!({"ok": true})
                                }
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
    let mut content_type = String::new();
    let mut authorization = String::new();
    let mut content_len: usize = 0;
    for line in head.lines().skip(1) {
        if let Some((k, v)) = line.split_once(':') {
            if k.eq_ignore_ascii_case("content-type") {
                content_type = v.trim().to_string();
            } else if k.eq_ignore_ascii_case("authorization") {
                authorization = v.trim().to_string();
            } else if k.eq_ignore_ascii_case("content-length") {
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
    Some(RecordedRequest {
        path,
        content_type,
        authorization,
        body,
    })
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

    fn run(&self, api_base: Option<&str>, args: &[&str]) -> Output {
        self.cmd(api_base).args(args).output().unwrap()
    }

    fn run_with_stdin(&self, api_base: Option<&str>, args: &[&str], stdin_data: &str) -> Output {
        let mut child = self
            .cmd(api_base)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(stdin_data.as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    }
}

fn text_of(o: &Output) -> String {
    format!(
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

// ===========================================================================
// Mutation Red-Signal 1: Fail-Closed Policy & (channel, ts) Deduplication
// ===========================================================================

#[test]
fn slack_policy_is_fail_closed_and_deduplicates_events() {
    let stranger = "U0999999999";
    let peer = "U0888888888";

    let dm = |user: &str| InboundMessage {
        channel_id: DM_CHANNEL_ID.into(),
        channel_kind: ChannelKind::Dm,
        user_id: Some(user.into()),
        bot_id: None,
        subtype: None,
        ts: "1700000001.000100".into(),
        thread_ts: None,
        text: "status?".into(),
        is_ext_shared_channel: false,
        is_app_mention: false,
    };

    // Empty owner_user_id denies ALL messages, host commands, and ask interactions.
    let empty_cfg = SlackConfig::default();
    assert_eq!(
        authorize_message(&empty_cfg, BOT_USER_ID, MossMode::Host, &dm(OWNER_ID)),
        AuthDecision::Deny(DenyReason::NoValidOwner)
    );
    assert!(!can_run_host_command(&empty_cfg, MossMode::Host, OWNER_ID));
    assert!(!authorize_ask_interaction(&empty_cfg, OWNER_ID));

    let mut cfg = SlackConfig {
        enabled: true,
        owner_user_id: Some(OWNER_ID.into()),
        allow_dm: true,
        allowed_user_ids: vec![peer.into()],
        allowed_channel_ids: vec![CHAN_ID.into()],
        allow_host_commands: false,
        ..SlackConfig::default()
    };

    // Bot self-message dropped.
    assert_eq!(
        authorize_message(&cfg, BOT_USER_ID, MossMode::Steward, &dm(BOT_USER_ID)),
        AuthDecision::Deny(DenyReason::BotMessage)
    );
    let mut with_bot_id = dm(OWNER_ID);
    with_bot_id.bot_id = Some("B01234567".into());
    assert_eq!(
        authorize_message(&cfg, BOT_USER_ID, MossMode::Steward, &with_bot_id),
        AuthDecision::Deny(DenyReason::BotMessage)
    );

    // Non-owner stranger DM is denied with NonOwnerDmBlocked; explicitly allowlisted peer DM
    // is allowed as non-owner (`from_owner: false`, routed to Plane B); Owner DM is allowed.
    assert_eq!(
        authorize_message(&cfg, BOT_USER_ID, MossMode::Steward, &dm(stranger)),
        AuthDecision::Deny(DenyReason::NonOwnerDmBlocked)
    );
    assert_eq!(
        authorize_message(&cfg, BOT_USER_ID, MossMode::Steward, &dm(peer)),
        AuthDecision::Allow { from_owner: false }
    );
    assert_eq!(
        authorize_message(&cfg, BOT_USER_ID, MossMode::Steward, &dm(OWNER_ID)),
        AuthDecision::Allow { from_owner: true }
    );

    // Host command requires Host mode + allow_host_commands + Owner.
    assert!(!can_run_host_command(&cfg, MossMode::Host, OWNER_ID));
    cfg.allow_host_commands = true;
    assert!(can_run_host_command(&cfg, MossMode::Host, OWNER_ID));
    assert!(!can_run_host_command(&cfg, MossMode::Steward, OWNER_ID));
    assert!(!can_run_host_command(&cfg, MossMode::Host, peer));
    assert!(!can_run_host_command(&cfg, MossMode::Host, stranger));

    // Ask interaction strictly Owner only (even peers in allowed_user_ids are denied).
    assert!(authorize_ask_interaction(&cfg, OWNER_ID));
    assert!(!authorize_ask_interaction(&cfg, peer));

    // (channel, ts) deduplication prevents double handling of app_mention + message.channels.
    let mut dedup = EventDedup::new(100, Duration::from_secs(60));
    let now = Instant::now();
    assert!(dedup.check_and_insert(CHAN_ID, "1700000001.000200", now));
    assert!(!dedup.check_and_insert(CHAN_ID, "1700000001.000200", now));
    assert!(dedup.check_and_insert(CHAN_ID, "1700000001.000300", now));
}

// ===========================================================================
// Mutation Red-Signal 2: Block Kit All Question Types, Host Auto-Forward, & chat.update
// ===========================================================================

#[test]
fn slack_blockkit_renders_all_question_types_and_resolves_with_chat_update() {
    let mut cfg = SlackConfig {
        enabled: true,
        owner_user_id: Some(OWNER_ID.into()),
        presence_route: true,
        forward_ask: false,
        ..SlackConfig::default()
    };
    let active = PresenceHint {
        schema: 1,
        state: PresenceState::ActiveAtMac,
        route_to_slack: Some(false),
        idle_seconds: Some(0),
        away_after_minutes: Some(10),
        updated_at: Some("2026-12-01T10:00:00Z".into()),
    };
    let away = PresenceHint {
        state: PresenceState::IdleAway,
        ..active.clone()
    };

    // forward_ask = false blocks both Host and Steward; active_at_mac stays local when presence_route = true.
    assert!(!blockkit::should_forward_ask(
        &cfg,
        MossMode::Host,
        true,
        Some(&active)
    ));
    assert!(!blockkit::should_forward_ask(
        &cfg,
        MossMode::Steward,
        true,
        Some(&active)
    ));
    cfg.forward_ask = true;
    assert!(!blockkit::should_forward_ask(
        &cfg,
        MossMode::Host,
        true,
        Some(&active)
    ));
    assert!(blockkit::should_forward_ask(
        &cfg,
        MossMode::Host,
        true,
        Some(&away)
    ));
    assert!(blockkit::should_forward_ask(
        &cfg,
        MossMode::Host,
        true,
        None
    ));

    let mk = |id: &str| NewAsk {
        id: id.into(),
        session_id: "sess-demo",
        prompt_id: "p1",
        tool_use_id: Some("toolu_1"),
        session_name: Some("api".into()),
        cwd: "/work/demo",
        now_ms: now_ms(),
        wait_secs: 300,
    };

    // Permission card: clean conversational 2-block format (zero mechanical actions buttons).
    let perm =
        mk("perm11111111").permission("Bash", &json!({"command": "git push origin feature-x"}));
    let perm_blocks = blockkit::render_ask_blocks(&perm);
    assert_eq!(perm_blocks.len(), 2);
    assert!(perm_blocks.iter().all(|b| b["type"] != "actions"));
    let perm_json = serde_json::to_string(&perm_blocks).unwrap();
    assert!(perm_json.contains("贴个表情（👍 / 👎）"), "{perm_json}");
    assert!(
        perm_json.contains("git push origin feature-x"),
        "{perm_json}"
    );
    assert!(!perm_json.contains("perm11111111"), "{perm_json}");

    // 2-4 options: clean numbered conversational prompt + minimal context footer.
    let small = mk("small1111111")
        .question(&json!({
            "questions": [{
                "header": "Cache",
                "question": "Pick cache backend",
                "multiSelect": false,
                "options": [
                    {"label": "Redis (Recommended)", "description": "Fast in-memory"},
                    {"label": "SQLite", "description": "Zero infra"}
                ]
            }]
        }))
        .unwrap();
    let small_blocks = blockkit::render_ask_blocks(&small);
    assert_eq!(small_blocks.len(), 2);
    assert!(small_blocks.iter().all(|b| b["type"] != "actions"));
    let small_json = serde_json::to_string(&small_blocks).unwrap();
    assert!(small_json.contains("Redis (Recommended)"), "{small_json}");
    assert!(small_json.contains("SQLite"), "{small_json}");
    assert!(small_json.contains("贴表情（👍 / 👎）"), "{small_json}");

    // 5+ options: numbered conversational list (no radio_buttons clutter).
    let five = mk("five11111111")
        .question(&json!({
            "questions": [{
                "header": "Region",
                "question": "Select region",
                "multiSelect": false,
                "options": [
                    {"label": "us-east-1", "description": ""},
                    {"label": "us-west-2", "description": ""},
                    {"label": "eu-west-1", "description": ""},
                    {"label": "ap-northeast-1", "description": ""},
                    {"label": "ap-southeast-1", "description": ""}
                ]
            }]
        }))
        .unwrap();
    let five_blocks = blockkit::render_ask_blocks(&five);
    assert_eq!(five_blocks.len(), 2);
    assert!(five_blocks
        .iter()
        .all(|b| b["type"] != "actions" && b.get("accessory").is_none()));
    let five_json = serde_json::to_string(&five_blocks).unwrap();
    assert!(five_json.contains("us-east-1") && five_json.contains("ap-southeast-1"));

    // Multi-select: conversational numbered prompt without checkboxes clutter.
    let multi = mk("multi1111111")
        .question(&json!({
            "questions": [{
                "header": "Checks",
                "question": "Enable checks",
                "multiSelect": true,
                "options": [
                    {"label": "fmt", "description": "rustfmt"},
                    {"label": "clippy", "description": "lints"}
                ]
            }]
        }))
        .unwrap();
    let multi_blocks = blockkit::render_ask_blocks(&multi);
    assert_eq!(multi_blocks.len(), 2);
    assert!(multi_blocks
        .iter()
        .all(|b| b["type"] != "actions" && b.get("accessory").is_none()));

    // Multi-question: ONE clean conversational message listing all questions.
    let batch = mk("batch1111111")
        .question(&json!({
            "questions": [
                {
                    "header": "Q1",
                    "question": "First?",
                    "multiSelect": false,
                    "options": [{"label": "A", "description": ""}, {"label": "B", "description": ""}]
                },
                {
                    "header": "Q2",
                    "question": "Second?",
                    "multiSelect": true,
                    "options": [{"label": "X", "description": ""}, {"label": "Y", "description": ""}]
                }
            ]
        }))
        .unwrap();
    let batch_blocks = blockkit::render_ask_blocks(&batch);
    assert_eq!(batch_blocks.len(), 2);
    assert!(batch_blocks.iter().all(|b| b["type"] != "actions"));
    let batch_json = serde_json::to_string(&batch_blocks).unwrap();
    assert!(batch_json.contains("First?") && batch_json.contains("Second?"));

    // Custom Reply Modal (backward-compatible helper remains intact).
    let modal = blockkit::render_custom_reply_modal(
        "small1111111",
        0,
        "Pick cache backend",
        DM_CHANNEL_ID,
        "1700000000.000100",
    );
    assert_eq!(modal["callback_id"], MODAL_CUSTOM_CALLBACK_ID);

    // Read-only receipt sent via chat.update removes all interactive elements and avoids leaks.
    let receipt = blockkit::render_resolved_blocks(
        &blockkit::ask_card_header(&small),
        "已选：Redis (Recommended)",
        ResolvedStatus::AnsweredInSlack,
    );
    assert!(receipt
        .iter()
        .all(|b| b["type"] != "actions" && b.get("accessory").is_none()));
    let receipt_json = serde_json::to_string(&receipt).unwrap();
    assert!(!receipt_json.contains("此提案卡片已锁定"), "{receipt_json}");
}

// ===========================================================================
// Mutation Red-Signal 3: Keychain Exit 36 Locked (No Wipe) & Stdin-Only Connect
// ===========================================================================

#[test]
fn slack_keychain_handles_exit_36_locked_without_clearing_and_connect_uses_stdin() {
    common::debug_only();
    let mock = MockSlackHttp::start("ws://127.0.0.1:9".into());
    let env = SlackEnv::new();

    // 1. `connect` without `--stdin-json` fails (tokens are NEVER accepted in argv).
    let no_flag = env.run(Some(&mock.base_url), &["slack", "connect"]);
    assert!(!no_flag.status.success(), "{}", text_of(&no_flag));

    // 2. `connect --stdin-json` reads tokens from stdin, calls form-encoded endpoints, stores in Keychain,
    //    writes non-secret status & config (ZERO token leakage!).
    let payload = json!({
        "bot_token": BOT_TOKEN,
        "app_token": APP_TOKEN,
        "owner_user_id": OWNER_ID
    })
    .to_string();
    let conn_out = env.run_with_stdin(
        Some(&mock.base_url),
        &["slack", "connect", "--stdin-json"],
        &payload,
    );
    assert!(conn_out.status.success(), "{}", text_of(&conn_out));
    assert!(
        !String::from_utf8_lossy(&conn_out.stdout).contains("xoxb-"),
        "bot token leaked to stdout"
    );

    // Verify ZERO tokens in config.toml and slack-status.json.
    let cfg_text = std::fs::read_to_string(env.config()).unwrap();
    assert!(
        !cfg_text.contains("xoxb-"),
        "bot token leaked to config.toml"
    );
    assert!(
        !cfg_text.contains("xapp-"),
        "app token leaked to config.toml"
    );
    assert!(cfg_text.contains("enabled = true"), "{cfg_text}");
    assert!(cfg_text.contains(OWNER_ID), "{cfg_text}");

    let status_file = env.state().join("daemon/slack-status.json");
    let status_raw = std::fs::read_to_string(&status_file).unwrap();
    assert!(
        !status_raw.contains("xoxb-"),
        "bot token leaked to slack-status.json"
    );
    assert!(
        !status_raw.contains("xapp-"),
        "app token leaked to slack-status.json"
    );

    // 3. `slack status --json` reports connected, workspace, bot, and resolved Owner @alice.
    let st_out = env.run(Some(&mock.base_url), &["slack", "status", "--json"]);
    assert!(st_out.status.success(), "{}", text_of(&st_out));
    let st: Value = serde_json::from_slice(&st_out.stdout).unwrap();
    assert_eq!(st["schema"], 1);
    assert_eq!(st["connected"], true);
    assert_eq!(st["workspace_name"], "demo-workspace");
    assert_eq!(st["bot_user_id"], BOT_USER_ID);
    assert_eq!(st["bot_name"], "moss");
    assert_eq!(st["owner_user_id"], OWNER_ID);
    assert_eq!(st["owner_username"], "alice");
    assert_eq!(st["owner_display_name"], "Alice");
    assert_eq!(st["keychain_locked"], false);

    // 4. Simulate macOS Keychain locked (exit 36 / errSecInteractionNotAllowed):
    //    `status` and `test` MUST report `keychain_locked: true` AND NEVER wipe saved tokens!
    let store = FileSecretStore::new(env.secrets_file());
    store.set_locked(true).unwrap();

    let locked_status = env.run(Some(&mock.base_url), &["slack", "status", "--json"]);
    assert!(
        locked_status.status.success(),
        "{}",
        text_of(&locked_status)
    );
    let lst: Value = serde_json::from_slice(&locked_status.stdout).unwrap();
    assert_eq!(lst["keychain_locked"], true);
    assert_eq!(lst["connected"], false);
    assert_eq!(lst["workspace_name"], "demo-workspace");
    assert_eq!(lst["owner_username"], "alice");

    let locked_test = env.run(Some(&mock.base_url), &["slack", "test", "--json"]);
    assert!(!locked_test.status.success());
    let lt: Value = serde_json::from_slice(&locked_test.stdout).unwrap();
    assert_eq!(lt["ok"], false);
    assert_eq!(lt["keychain_locked"], true);

    // Unlock Keychain: tokens MUST still be intact and `slack test --json` passes immediately!
    store.set_locked(false).unwrap();
    assert_eq!(
        keychain::load_tokens(&store).unwrap(),
        SlackTokens {
            bot_token: BOT_TOKEN.into(),
            app_token: APP_TOKEN.into(),
        }
    );
    let ok_test = env.run(Some(&mock.base_url), &["slack", "test", "--json"]);
    assert!(ok_test.status.success(), "{}", text_of(&ok_test));
    let ot: Value = serde_json::from_slice(&ok_test.stdout).unwrap();
    assert_eq!(ot["ok"], true);
    assert_eq!(ot["workspace_name"], "demo-workspace");
    assert_eq!(ot["owner_username"], "alice");

    // Also verify exit-36 classification directly in unit contract.
    assert_eq!(
        keychain::classify_security_exit(Some(36), "security: User interaction is not allowed."),
        SecretError::Locked
    );
    assert_eq!(
        keychain::classify_security_exit(Some(44), "could not be found"),
        SecretError::NotFound
    );
}

// ===========================================================================
// Mutation Red-Signal 4: Form Encoding on Slack API & Socket Mode Immediate ACK
// ===========================================================================

#[test]
fn slack_api_form_encoding_and_socket_mode_ack_roundtrip() {
    let ws_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let ws_addr = ws_listener.local_addr().unwrap();
    let ws_url = format!("ws://{ws_addr}");

    let mock_http = MockSlackHttp::start(ws_url.clone());
    let api = HttpSlackApi::new(&mock_http.base_url);

    // Exercise all 4 form-encoded endpoints + JSON chat.postMessage.
    let auth = api.auth_test(BOT_TOKEN).unwrap();
    assert_eq!(auth.user_id, BOT_USER_ID);
    let conn = api.apps_connections_open(APP_TOKEN).unwrap();
    assert_eq!(conn.url, ws_url);
    let dm = api.conversations_open(BOT_TOKEN, OWNER_ID).unwrap();
    assert_eq!(dm.channel_id, DM_CHANNEL_ID);
    let user = api.users_info(BOT_TOKEN, OWNER_ID).unwrap();
    assert_eq!(user.username.as_deref(), Some("alice"));
    let posted = api
        .chat_post_message(
            BOT_TOKEN,
            &PostMessageRequest {
                channel: DM_CHANNEL_ID.into(),
                text: "hello".into(),
                thread_ts: None,
                blocks: None,
            },
        )
        .unwrap();
    assert!(!posted.ts.is_empty());

    let recorded = mock_http.snapshot();
    assert_eq!(recorded.len(), 5);
    for expected_form in [
        "/auth.test",
        "/apps.connections.open",
        "/conversations.open",
        "/users.info",
    ] {
        let req = recorded.iter().find(|r| r.path == expected_form).unwrap();
        assert!(
            req.content_type
                .to_ascii_lowercase()
                .contains("application/x-www-form-urlencoded"),
            "{expected_form} MUST use application/x-www-form-urlencoded, got: {}",
            req.content_type
        );
        assert!(req.authorization.starts_with("Bearer "));
    }
    let post_req = recorded
        .iter()
        .find(|r| r.path == "/chat.postMessage")
        .unwrap();
    assert!(
        post_req
            .content_type
            .to_ascii_lowercase()
            .contains("application/json"),
        "chat.postMessage must use JSON, got: {}",
        post_req.content_type
    );

    // Socket Mode immediate envelope ACK roundtrip over loopback WS.
    let ws_server = std::thread::spawn(move || {
        let (stream, _) = ws_listener.accept().unwrap();
        let mut ws = tungstenite::accept(stream).unwrap();
        ws.send(Message::Text(
            r#"{"type":"hello","num_connections":1}"#.into(),
        ))
        .unwrap();
        ws.send(Message::Text(
            json!({
                "type": "events_api",
                "envelope_id": "env-e2e-001",
                "accepts_response_payload": false,
                "payload": {
                    "event": {
                        "type": "message",
                        "channel": DM_CHANNEL_ID,
                        "channel_type": "im",
                        "user": OWNER_ID,
                        "ts": "1700000000.000100",
                        "text": "ping moss"
                    }
                }
            })
            .to_string(),
        ))
        .unwrap();

        let ack_msg = ws.read().unwrap();
        let ack_text = match ack_msg {
            Message::Text(t) => t,
            other => panic!("expected text ACK, got {other:?}"),
        };
        ws.send(Message::Text(
            r#"{"type":"disconnect","reason":"refresh_requested"}"#.into(),
        ))
        .unwrap();
        ack_text
    });

    let stop = Arc::new(AtomicBool::new(false));
    let mut frames = Vec::new();
    let exit = socket::run_socket_session(&conn.url, &stop, Duration::from_secs(5), |ev| {
        if let SocketEvent::Frame(frame) = ev {
            frames.push(frame);
        }
        IdleAction::Continue
    })
    .unwrap();

    let ack_text = ws_server.join().unwrap();
    assert_eq!(ack_text, r#"{"envelope_id":"env-e2e-001"}"#);
    assert_eq!(exit, SessionExit::Disconnect("refresh_requested".into()));
    assert!(frames.iter().any(
        |f| matches!(f, SocketFrame::EventsApi { envelope_id, .. } if envelope_id == "env-e2e-001")
    ));
}

// ===========================================================================
// Bonus E2E: Manifest, 10 Config Keys, & Disconnect Lifecycle
// ===========================================================================

#[test]
fn slack_cli_manifest_config_and_disconnect_lifecycle() {
    common::debug_only();
    let mock = MockSlackHttp::start("ws://127.0.0.1:9".into());
    let env = SlackEnv::new();

    // 1. `cc-moss slack manifest` outputs valid JSON matching Slack invariants.
    let m_out = env.run(None, &["slack", "manifest"]);
    assert!(m_out.status.success(), "{}", text_of(&m_out));
    let m: Value = serde_json::from_slice(&m_out.stdout).unwrap();
    assert_eq!(m["features"]["bot_user"]["display_name"], "Moss");
    assert_eq!(
        m["features"]["app_home"]["messages_tab_read_only_enabled"],
        false
    );
    assert_eq!(m["settings"]["socket_mode_enabled"], true);
    assert_eq!(m["settings"]["interactivity"]["is_enabled"], true);

    // 2. All 10 `slack.*` config keys work via `cc-moss config get|set`.
    for (k, v) in [
        ("slack.enabled", "true"),
        ("slack.owner_user_id", OWNER_ID),
        ("slack.allow_dm", "true"),
        ("slack.allowed_user_ids", "U0123456789,W0987654321"),
        ("slack.allowed_channel_ids", "C0123456789,G0987654321"),
        ("slack.alert_target", CHAN_ID),
        ("slack.presence_route", "false"),
        ("slack.away_after_minutes", "20"),
        ("slack.forward_ask", "true"),
        ("slack.allow_host_commands", "false"),
    ] {
        let set_out = env.run(None, &["config", "set", k, v]);
        assert!(set_out.status.success(), "{k}={v}: {}", text_of(&set_out));
        let get_out = env.run(None, &["config", "get", k]);
        assert!(get_out.status.success(), "get {k}: {}", text_of(&get_out));
        assert_eq!(String::from_utf8_lossy(&get_out.stdout).trim(), v);
    }

    // 3. Connect then disconnect removes tokens and clears status.
    let payload = json!({
        "bot_token": BOT_TOKEN,
        "app_token": APP_TOKEN,
        "owner_user_id": OWNER_ID
    })
    .to_string();
    let conn = env.run_with_stdin(
        Some(&mock.base_url),
        &["slack", "connect", "--stdin-json"],
        &payload,
    );
    assert!(conn.status.success(), "{}", text_of(&conn));

    let disc = env.run(Some(&mock.base_url), &["slack", "disconnect"]);
    assert!(disc.status.success(), "{}", text_of(&disc));
    let store = FileSecretStore::new(env.secrets_file());
    assert_eq!(
        store.get(keychain::ACCOUNT_BOT_TOKEN),
        Err(SecretError::NotFound)
    );
    assert_eq!(
        store.get(keychain::ACCOUNT_APP_TOKEN),
        Err(SecretError::NotFound)
    );
    assert!(!env.state().join("daemon/slack-status.json").exists());

    let enabled = env.run(None, &["config", "get", "slack.enabled"]);
    assert_eq!(String::from_utf8_lossy(&enabled.stdout).trim(), "false");
}

// ===========================================================================
// Bonus E2E: Live Daemon Bridge (Host Ask Push -> Owner Click -> chat.update,
//            DM -> Moss Inbox -> Reply Back to Slack Thread, ZERO tmux!)
// ===========================================================================

#[test]
fn slack_daemon_bridge_forwards_host_mode_ask_and_updates_card_on_owner_click() {
    common::debug_only();

    let ws_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let ws_addr = ws_listener.local_addr().unwrap();
    let ws_url = format!("ws://{ws_addr}");

    let mock_http = MockSlackHttp::start(ws_url);
    let env = SlackEnv::new();

    // Pre-seed config (moss.enabled = false so zero tmux is touched; moss.mode = host; slack.enabled = true;
    // allow_host_commands = true so Owner DM forwarding is explicitly authorized in Host mode).
    std::fs::create_dir_all(env.config().parent().unwrap()).unwrap();
    std::fs::write(
        env.config(),
        format!(
            "[moss]\nenabled = false\nmode = \"host\"\n\n[slack]\nenabled = true\nowner_user_id = \"{OWNER_ID}\"\nallow_dm = true\nallow_host_commands = true\npresence_route = true\nforward_ask = true\n"
        ),
    )
    .unwrap();

    // Write desktop presence = idle_away so Host mode forwards to Owner DM immediately!
    let desktop_dir = env.state().join("desktop");
    std::fs::create_dir_all(&desktop_dir).unwrap();
    std::fs::write(
        desktop_dir.join("presence.json"),
        r#"{"schema":1,"state":"idle_away","route_to_slack":true,"idle_seconds":900,"away_after_minutes":10,"updated_at":"2026-12-01T10:00:00Z"}"#,
    )
    .unwrap();

    // Store test tokens in FileSecretStore.
    let store = FileSecretStore::new(env.secrets_file());
    keychain::save_tokens(
        &store,
        &SlackTokens {
            bot_token: BOT_TOKEN.into(),
            app_token: APP_TOKEN.into(),
        },
    )
    .unwrap();

    // Create an open question in <state>/asks/.
    let ask_store = ask::Store::new(&env.state());
    let ask_id = "asklive00001";
    let question = NewAsk {
        id: ask_id.into(),
        session_id: "sess-host-1",
        prompt_id: "p1",
        tool_use_id: Some("toolu_host_1"),
        session_name: Some("backend".into()),
        cwd: "/work/backend",
        now_ms: now_ms(),
        wait_secs: 300,
    }
    .question(&json!({
        "questions": [{
            "header": "Deploy",
            "question": "Deploy to staging?",
            "multiSelect": false,
            "options": [
                {"label": "Yes (Recommended)", "description": "Ship now"},
                {"label": "No", "description": "Wait"}
            ]
        }]
    }))
    .unwrap();
    ask_store.create(&question).unwrap();

    // Channel to let the test drive frames into the loopback WS server.
    let (tx_ws, rx_ws) = std::sync::mpsc::channel::<String>();
    let acks = Arc::new(Mutex::new(Vec::<String>::new()));
    let acks_bg = Arc::clone(&acks);
    let ws_connected = Arc::new(AtomicBool::new(false));
    let ws_connected_bg = Arc::clone(&ws_connected);

    let ws_thread = std::thread::spawn(move || {
        let (stream, _) = ws_listener.accept().unwrap();
        let mut ws = tungstenite::accept(stream).unwrap();
        ws_connected_bg.store(true, Ordering::Relaxed);
        ws.send(Message::Text(
            r#"{"type":"hello","num_connections":1}"#.into(),
        ))
        .unwrap();
        for frame in rx_ws {
            if ws.send(Message::Text(frame)).is_err() {
                break;
            }
            if let Ok(Message::Text(ack)) = ws.read() {
                acks_bg.lock().unwrap().push(ack);
            }
        }
        let _ = ws.close(None);
    });

    // Spawn `cc-moss daemon run` in the background.
    let daemon = env
        .cmd(Some(&mock_http.base_url))
        .args(["daemon", "run"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();

    // Helper to ensure daemon is always killed cleanly even if an assertion panics.
    struct Guard(std::process::Child);
    impl Drop for Guard {
        fn drop(&mut self) {
            unsafe {
                libc::kill(self.0.id() as libc::pid_t, libc::SIGTERM);
            }
            let _ = self.0.wait();
        }
    }
    let _guard = Guard(daemon);

    // 1. Wait for daemon to connect over Socket Mode & push the Host-mode Ask card to Owner DM.
    let posted_ts = wait_until(Duration::from_secs(10), || {
        let reqs = mock_http.snapshot();
        reqs.iter()
            .enumerate()
            .find(|(_, r)| r.path == "/chat.postMessage" && r.body.contains("Deploy to staging?"))
            .map(|(idx, r)| {
                let v: Value = serde_json::from_str(&r.body).unwrap();
                assert_eq!(v["channel"], DM_CHANNEL_ID);
                let blocks = v["blocks"].as_array().unwrap();
                assert_eq!(blocks.len(), 2);
                assert!(blocks.iter().all(|b| b["type"] != "actions"));
                let body_s = v.to_string();
                assert!(
                    body_s.contains("react (👍 / 👎)")
                        || body_s.contains("react to this message (👍 / 👎)")
                        || body_s.contains("贴表情（👍 / 👎）")
                        || body_s.contains("贴个表情（👍 / 👎）"),
                    "expected localized conversational approval footer in {body_s}"
                );
                format!("1700000000.{:06}", idx + 1)
            })
    });
    assert!(ws_connected.load(Ordering::Relaxed));

    // 2. Simulate Owner clicking option 0 ("Yes (Recommended)") in Slack.
    tx_ws
        .send(
            json!({
                "type": "interactive",
                "envelope_id": "env-click-1",
                "payload": {
                    "type": "block_actions",
                    "user": { "id": OWNER_ID },
                    "channel": { "id": DM_CHANNEL_ID },
                    "message": { "ts": posted_ts },
                    "actions": [{
                        "action_id": "moss_ask_pick:0",
                        "value": format!("{ask_id}:0")
                    }]
                }
            })
            .to_string(),
        )
        .unwrap();

    // Verify immediate ACK, answer recorded with By::Slack, AND chat.update receipt!
    wait_until(Duration::from_secs(10), || {
        ask_store.read_answer(ask_id).filter(|a| {
            a.by == By::Slack
                && a.answers
                    .as_ref()
                    .and_then(|m| m.get("Deploy to staging?"))
                    .map(String::as_str)
                    == Some("Yes (Recommended)")
        })
    });
    wait_until(Duration::from_secs(10), || {
        mock_http.snapshot().into_iter().find(|r| {
            if r.path != "/chat.update" {
                return false;
            }
            let v: Value = serde_json::from_str(&r.body).unwrap();
            let blocks = v["blocks"].as_array().unwrap();
            blocks
                .iter()
                .all(|b| b["type"] != "actions" && b.get("accessory").is_none())
                && r.body.contains("Yes (Recommended)")
        })
    });

    // 3. Simulate Owner sending a DM + duplicate (channel, ts) -> single Moss inbox entry -> reply posted back!
    let dm_event = json!({
        "type": "events_api",
        "envelope_id": "env-dm-1",
        "payload": {
            "event": {
                "type": "message",
                "channel": DM_CHANNEL_ID,
                "channel_type": "im",
                "user": OWNER_ID,
                "ts": "1700000099.000100",
                "text": "how are sessions?"
            }
        }
    })
    .to_string();
    let dm_dup = json!({
        "type": "events_api",
        "envelope_id": "env-dm-dup",
        "payload": {
            "event": {
                "type": "message",
                "channel": DM_CHANNEL_ID,
                "channel_type": "im",
                "user": OWNER_ID,
                "ts": "1700000099.000100",
                "text": "how are sessions?"
            }
        }
    })
    .to_string();
    tx_ws.send(dm_event).unwrap();
    tx_ws.send(dm_dup).unwrap();

    let moss_home = moss::home_dir(&env.state());
    let queued_msg_id = wait_until(Duration::from_secs(10), || {
        let msgs = inbox::waiting(&moss_home);
        msgs.into_iter()
            .filter_map(|(_, m)| m)
            .find(|m| {
                m.from == chat::FROM_SLACK_OWNER
                    && m.text
                        .starts_with(&format!("[Slack DM user:{OWNER_ID} | channel:"))
                    && m.text.contains("| scope=owner-private]")
                    && m.text.contains("\nvoice: ")
                    && m.text.ends_with("\nhow are sessions?")
            })
            .map(|m| m.id)
    });
    // Wait briefly and verify duplicate was NOT enqueued twice.
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(inbox::waiting(&moss_home).len(), 1);

    // Append Moss's reply to chat.jsonl and verify daemon posts it back top-level to the Owner DM
    // (top-level DMs omit `thread_ts` so 1:1 conversations flow naturally instead of forced threads).
    let reply_line = chat::Line {
        reply_to: Some(queued_msg_id),
        ..chat::Line::message(
            &inbox::new_id(now_ms()),
            &rfc3339(now_ms()),
            chat::FROM_MOSS,
            "All 3 sessions are healthy.",
        )
    };
    chat::append(&moss_home, &reply_line).unwrap();

    wait_until(Duration::from_secs(10), || {
        mock_http.snapshot().into_iter().find(|r| {
            if r.path != "/chat.postMessage" {
                return false;
            }
            let v: Value = serde_json::from_str(&r.body).unwrap();
            v["text"] == "All 3 sessions are healthy."
                && v["channel"] == DM_CHANNEL_ID
                && v.get("thread_ts").is_none_or(Value::is_null)
                && v["unfurl_links"] == false
                && v["unfurl_media"] == false
        })
    });

    // Verify all envelopes were ACKed.
    let acked = acks.lock().unwrap().clone();
    assert!(acked.iter().any(|a| a.contains("env-click-1")), "{acked:?}");
    assert!(acked.iter().any(|a| a.contains("env-dm-1")), "{acked:?}");
    assert!(acked.iter().any(|a| a.contains("env-dm-dup")), "{acked:?}");

    drop(tx_ws);
    drop(_guard);
    let _ = ws_thread.join();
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
