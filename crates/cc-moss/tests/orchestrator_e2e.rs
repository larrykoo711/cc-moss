//! Isolated end-to-end tests for T4.2 multi-session orchestrator:
//! heavy-task delegation (`DelegationRegistry`), 5s stable-idle completion
//! detection, exact origin-thread Slack callback delivery (`chat.postMessage`),
//! idempotent completion transitions, monotone-privilege read-only subtask
//! (`CC_MOSS_ROLE=moss-subtask`) CLI & guard refusal, and bounded `SubtaskBudget`
//! truncation tracking.
//!
//! 100% isolated: temporary `HOME` / `CC_MOSS_STATE_DIR` / `CC_MOSS_CONFIG`,
//! loopback mock HTTP/WS Slack servers, and file-backed `SecretStore`.
//! Zero real Keychain, zero real Slack, zero live tmux.

mod common;

use std::io::{Read, Write};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use moss_core::agent::AgentKind;
use moss_core::brain::CallerScope;
use moss_core::config::MossMode;
use moss_core::moss::guard::{self, Decision};
use moss_core::moss::orchestrator::{
    classify_task_tier, DelegatedTask, DelegationRegistry, DelegationStatus, SubtaskBudget,
    SubtaskCapability, SubtaskPolicy, SubtaskTruncated, TaskTier, BRAIN_SCOPE_ENV,
    HARD_SUBTASK_MAX_STEPS, SUBTASK_MAX_STEPS_ENV, SUBTASK_PARENT_SCOPE_ENV, SUBTASK_ROLE,
};
use moss_core::moss::ROLE_ENV;
use moss_core::proactive::{
    enqueue_notice, list_pending_notices, new_notice_id, PatrolAction, PatrolConfig, PatrolEngine,
    ProactiveNotice, ProactiveNoticeKind, SessionSnapshot, COMPLETION_DEBOUNCE_MS,
    PROACTIVE_NOTICE_SCHEMA,
};
use moss_core::slack::keychain::{
    self, FileSecretStore, SlackTokens, FORBID_KEYCHAIN_ENV, TEST_SECRETS_FILE_ENV,
};
use moss_core::slot::now_ms;
use serde_json::{json, Value};
use tungstenite::Message;

const BOT_TOKEN: &str = concat!("xox", "b-1234567890-testtoken");
const APP_TOKEN: &str = concat!("xap", "p-1-A01234567-1234567890-testtoken");
const SECRET_API_KEY: &str = concat!("sk-", "ant-api03-secret1234567890");
const OWNER_ID: &str = "U0OWNER1234";
const BOT_USER_ID: &str = "U0BOT12345";
const DM_CHANNEL_ID: &str = "D0123456789";
const TEAM_CHANNEL_ID: &str = "C0TEAM12345";
const HOME_CHANNEL_ID: &str = "C0OPS123456";
const ORIGIN_THREAD_TS: &str = "1733000100.000200";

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
                        let parsed: Value = serde_json::from_str(&req.body).unwrap_or(Value::Null);
                        let resp_body = match req.path.as_str() {
                            "/auth.test" => json!({
                                "ok": true,
                                "team_id": "T0123456789",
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
                                    "id": TEAM_CHANNEL_ID,
                                    "name": "team",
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
                            "/conversations.info" => {
                                let ch = req
                                    .body
                                    .split('&')
                                    .find_map(|kv| kv.strip_prefix("channel="))
                                    .filter(|s| !s.is_empty())
                                    .unwrap_or(TEAM_CHANNEL_ID);
                                json!({
                                    "ok": true,
                                    "channel": {
                                        "id": ch,
                                        "name": "team",
                                        "is_member": true,
                                        "topic": { "value": "" },
                                        "purpose": { "value": "" }
                                    }
                                })
                            }
                            "/chat.postMessage" => {
                                let ts = format!("1733000900.{post_seq:06}");
                                post_seq += 1;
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

struct MockSocketMode {
    url: String,
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl MockSocketMode {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);

        let handle = std::thread::spawn(move || {
            let _ = listener.set_nonblocking(true);
            let stream = loop {
                if stop_bg.load(Ordering::Relaxed) {
                    return;
                }
                match listener.accept() {
                    Ok((s, _)) => break s,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(15));
                    }
                    Err(_) => return,
                }
            };
            let _ = stream.set_nonblocking(false);
            let mut ws = tungstenite::accept(stream).unwrap();
            ws.send(Message::Text(
                r#"{"type":"hello","num_connections":1}"#.into(),
            ))
            .unwrap();
            let _ = ws.get_mut().set_nonblocking(true);

            while !stop_bg.load(Ordering::Relaxed) {
                match ws.read() {
                    Ok(Message::Ping(p)) => {
                        let _ = ws.send(Message::Pong(p));
                    }
                    Ok(Message::Close(_)) => break,
                    Ok(_) => {}
                    Err(tungstenite::Error::Io(e))
                        if e.kind() == std::io::ErrorKind::WouldBlock =>
                    {
                        std::thread::sleep(Duration::from_millis(20));
                    }
                    Err(_) => break,
                }
            }
            let _ = ws.close(None);
        });

        Self {
            url: format!("ws://{addr}"),
            stop,
            handle: Some(handle),
        }
    }
}

impl Drop for MockSocketMode {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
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
        std::thread::sleep(Duration::from_millis(35));
    }
}

struct IsolatedEnv {
    dir: tempfile::TempDir,
}

impl IsolatedEnv {
    fn new() -> Self {
        let env = Self {
            dir: tempfile::tempdir().unwrap(),
        };
        std::fs::create_dir_all(env.home()).unwrap();
        std::fs::create_dir_all(env.state()).unwrap();
        std::fs::create_dir_all(env.config().parent().unwrap()).unwrap();
        std::fs::write(
            env.config(),
            format!(
                "[moss]\nenabled = false\nmode = \"steward\"\n\n\
                 [slack]\nenabled = true\nowner_user_id = \"{OWNER_ID}\"\n\
                 allow_dm = true\nallowed_channel_ids = [\"{TEAM_CHANNEL_ID}\"]\n\
                 home_channel_id = \"{HOME_CHANNEL_ID}\"\n"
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
        env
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

    fn cmd(&self, api_base: Option<&str>) -> Command {
        let mut c = common::bin();
        c.env("HOME", self.home())
            .env("CC_MOSS_STATE_DIR", self.state())
            .env("CC_MOSS_CONFIG", self.config())
            .env(TEST_SECRETS_FILE_ENV, self.secrets_file())
            .env(FORBID_KEYCHAIN_ENV, "1")
            .env_remove("CC_MOSS_ROLE")
            .env_remove("CC_MOSS_BRAIN_SCOPE")
            .env_remove("CC_MOSS_SUBTASK_MAX_STEPS")
            .env_remove("CC_MOSS_SUBTASK_PARENT_SCOPE");
        if let Some(base) = api_base {
            c.env(moss_core::slack::api::TEST_API_BASE_ENV, base);
        }
        c
    }
}

#[test]
fn delegated_heavy_task_reports_completion_back_to_origin_thread() {
    common::debug_only();

    let env = IsolatedEnv::new();

    // Heavy repo-mutating work classifies as OffloadL2L3; quick read-only stays DirectL0L1.
    assert_eq!(classify_task_tier(95, true, true), TaskTier::OffloadL2L3);
    assert_eq!(classify_task_tier(15, false, false), TaskTier::DirectL0L1);

    // 1. Register delegated heavy task linked to exact originating Slack channel & thread_ts.
    let t0 = now_ms();
    let task = DelegatedTask::new(
        "slot-heavy-1",
        Some("payment-refactor".into()),
        TEAM_CHANNEL_ID,
        Some(ORIGIN_THREAD_TS.into()),
        "Refactor payment module",
        t0,
    );
    let registered = DelegationRegistry::register(&env.state(), task).unwrap();
    assert_eq!(registered.status, DelegationStatus::Running);
    assert_eq!(registered.origin_channel, TEAM_CHANNEL_ID);
    assert_eq!(
        registered.origin_thread_ts.as_deref(),
        Some(ORIGIN_THREAD_TS)
    );

    let ledger_mode = std::fs::symlink_metadata(DelegationRegistry::path(&env.state()))
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(ledger_mode, 0o600, "delegations.json must have 0600 mode");
    assert_eq!(
        DelegationRegistry::active_for_slot(&env.state(), "slot-heavy-1")
            .unwrap()
            .len(),
        1
    );

    // 2. Simulate PatrolEngine detecting `slot-heavy-1` transitioning `in_turn: true -> false`
    //    and staying stably idle for >= 5s (`COMPLETION_DEBOUNCE_MS`).
    let mut patrol = PatrolEngine::new(PatrolConfig::default());
    let snap = |in_turn: bool, bytes: u64| SessionSnapshot {
        slot_id: "slot-heavy-1".into(),
        name: "payment-refactor".into(),
        cwd: "/work/payments".into(),
        running: true,
        in_turn,
        has_open_ask: false,
        has_active_subagent: false,
        transcript_bytes: bytes,
        last_activity_ms: t0,
        pane_tail_redacted: None,
        pane_captured_at_ms: None,
        archivable_closed: false,
        recent_turn_finished_at_ms: None,
    };
    assert!(patrol.evaluate(t0, &[snap(true, 1024)], &[]).is_empty());
    assert!(patrol
        .evaluate(t0 + 10_000, &[snap(false, 4096)], &[])
        .is_empty());
    assert!(patrol
        .evaluate(
            t0 + 10_000 + COMPLETION_DEBOUNCE_MS - 1,
            &[snap(false, 4096)],
            &[]
        )
        .is_empty());

    let completed_at = t0 + 10_000 + COMPLETION_DEBOUNCE_MS;
    let actions = patrol.evaluate(completed_at, &[snap(false, 4096)], &[]);
    let completed_slot = actions
        .iter()
        .find_map(|a| match a {
            PatrolAction::SessionCompleted { slot_id, .. } => Some(slot_id.as_str()),
            _ => None,
        })
        .expect("PatrolEngine must emit SessionCompleted after 5s stable idle");
    assert_eq!(completed_slot, "slot-heavy-1");

    // 3. Transition delegation Running -> Completed with a secret-bearing excerpt:
    //    secrets MUST be redacted before persistence and outbound delivery.
    let raw_excerpt = format!(
        "All 38 payment tests pass (ignored {BOT_TOKEN} and {SECRET_API_KEY} from local env)"
    );
    let transitioned = DelegationRegistry::complete_for_slot(
        &env.state(),
        completed_slot,
        DelegationStatus::Completed,
        Some(raw_excerpt),
        completed_at,
    )
    .unwrap();
    assert_eq!(transitioned.len(), 1);
    let done = &transitioned[0];
    assert_eq!(done.id, registered.id);
    assert_eq!(done.status, DelegationStatus::Completed);
    assert_eq!(done.completed_at_ms, Some(completed_at));
    let excerpt = done.result_excerpt.as_deref().expect("result excerpt");
    assert!(
        !excerpt.contains("xoxb-")
            && !excerpt.contains("testtoken")
            && !excerpt.contains("sk-ant-api03"),
        "secret leaked into delegation result_excerpt: {excerpt}"
    );
    assert!(excerpt.contains("[REDACTED]"), "{excerpt}");

    // Re-running `complete_for_slot` MUST be strictly idempotent (no duplicate callbacks).
    let replay = DelegationRegistry::complete_for_slot(
        &env.state(),
        completed_slot,
        DelegationStatus::Completed,
        Some("duplicate run".into()),
        completed_at + 5_000,
    )
    .unwrap();
    assert!(
        replay.is_empty(),
        "repeated complete_for_slot must be idempotent"
    );
    assert!(
        DelegationRegistry::active_for_slot(&env.state(), completed_slot)
            .unwrap()
            .is_empty()
    );

    // 4. Enqueue the completion ProactiveNotice targeted to the exact origin channel & thread.
    let notice = ProactiveNotice {
        schema: PROACTIVE_NOTICE_SCHEMA,
        id: new_notice_id(completed_at),
        kind: ProactiveNoticeKind::SessionCompleted,
        title: "委托任务已完成：payment-refactor".into(),
        body: format!("任务：{}\n摘要：{excerpt}", done.summary),
        target_channel: Some(done.origin_channel.clone()),
        target_thread_ts: done.origin_thread_ts.clone(),
        dedup_key: Some(format!("delegation:{}", done.id)),
        created_at_ms: completed_at,
    };
    enqueue_notice(&env.state(), &notice).unwrap();

    let queued = list_pending_notices(&env.state()).unwrap();
    assert_eq!(queued.len(), 1);
    assert_eq!(queued[0].target_channel.as_deref(), Some(TEAM_CHANNEL_ID));
    assert_eq!(
        queued[0].target_thread_ts.as_deref(),
        Some(ORIGIN_THREAD_TS)
    );
    assert!(queued[0].body.contains("Refactor payment module"));
    assert!(
        !queued[0].body.contains("xoxb-") && !queued[0].body.contains("sk-ant-api03"),
        "secret leaked into queued ProactiveNotice: {}",
        queued[0].body
    );

    // 5. Run the isolated daemon against loopback mock Slack HTTP/WS and verify
    //    `chat.postMessage` delivers the redacted completion back to exact origin thread.
    let ws = MockSocketMode::start();
    let http = MockSlackHttp::start(ws.url.clone());
    let child = env
        .cmd(Some(&http.base_url))
        .args(["daemon", "run"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn cc-moss daemon run");
    let _daemon = DaemonGuard(child);

    let posted = wait_until(
        "origin-thread delegation completion chat.postMessage",
        Duration::from_secs(12),
        || {
            http.snapshot().into_iter().find_map(|r| {
                if r.path != "/chat.postMessage" {
                    return None;
                }
                let v: Value = serde_json::from_str(&r.body).ok()?;
                if v["channel"] == TEAM_CHANNEL_ID && v["thread_ts"] == ORIGIN_THREAD_TS {
                    Some(v)
                } else {
                    None
                }
            })
        },
    );
    let posted_str = posted.to_string();
    assert!(
        posted_str.contains("Refactor payment module"),
        "callback must include task summary: {posted_str}"
    );
    assert!(
        !posted_str.contains("xoxb-")
            && !posted_str.contains("testtoken")
            && !posted_str.contains("sk-ant-api03"),
        "callback must never leak secrets: {posted_str}"
    );

    // Notice is acknowledged/removed once delivered and never re-posted.
    wait_until("proactive notice acked", Duration::from_secs(5), || {
        list_pending_notices(&env.state())
            .ok()
            .filter(|n| n.is_empty())
    });
    std::thread::sleep(Duration::from_millis(400));
    let thread_posts = http
        .snapshot()
        .into_iter()
        .filter(|r| {
            r.path == "/chat.postMessage"
                && serde_json::from_str::<Value>(&r.body).is_ok_and(|v| {
                    v["channel"] == TEAM_CHANNEL_ID && v["thread_ts"] == ORIGIN_THREAD_TS
                })
        })
        .count();
    assert_eq!(
        thread_posts, 1,
        "delegation completion must be delivered to origin thread exactly once"
    );

    drop(_daemon);
}

#[test]
fn subtask_cli_and_guard_refuse_privilege_escalation_and_track_truncation() {
    let env = IsolatedEnv::new();
    let sample_report = env.dir.path().join("report.md");
    std::fs::write(&sample_report, "# Summary\nAll checks green.\n").unwrap();
    let sample_work = env.dir.path().join("work-target");
    std::fs::create_dir_all(&sample_work).unwrap();

    let report_arg = sample_report.to_string_lossy().into_owned();
    let work_arg = sample_work.to_string_lossy().into_owned();

    // 1. Real CLI binary under `CC_MOSS_ROLE=moss-subtask` MUST refuse every escalation path.
    let refused_commands: Vec<Vec<&str>> = vec![
        vec!["moss", "act", "ls"],
        vec!["moss", "act", "new", &work_arg, "--name", "recursive-child"],
        vec!["moss", "deliver", &report_arg, "--channel", TEAM_CHANNEL_ID],
        vec![
            "moss",
            "cron",
            "add",
            "--name",
            "subtask-cron",
            "--schedule",
            "0 * * * *",
            "--prompt",
            "escalate",
        ],
        vec![
            "moss",
            "cron",
            "add",
            "--name",
            "subtask-noagent",
            "--schedule",
            "0 * * * *",
            "--no-agent",
            "/bin/echo",
            "hi",
        ],
        vec!["moss", "skill", "list"],
        vec![
            "moss",
            "skill",
            "propose",
            "subtask-skill",
            "--summary",
            "attempt",
            "--body",
            "---\nname: subtask-skill\ndescription: test\n---\n\n1. Step.\n",
        ],
        vec![
            "moss",
            "brain",
            "record",
            "--kind",
            "journal",
            "--body",
            "subtask memory write",
        ],
        vec![
            "moss",
            "brain",
            "curated",
            "--target",
            "memory",
            "--body",
            "subtask curated write",
        ],
        vec!["moss", "restart", "--handoff"],
        vec!["update", "--schedule"],
        vec!["moss", "grant", "list"],
        vec!["find", "secret"],
        vec!["ls"],
        vec!["events"],
        vec!["moss", "chat"],
        vec!["moss", "inspect", "api"],
    ];

    for args in &refused_commands {
        let out = env
            .cmd(None)
            .env(ROLE_ENV, SUBTASK_ROLE)
            .args(args)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success(),
            "CC_MOSS_ROLE=moss-subtask must be refused for `{args:?}` (stdout: {}, stderr: {stderr})",
            String::from_utf8_lossy(&out.stdout)
        );
        assert!(
            !stderr.contains("Usage:"),
            "refusal for `{args:?}` must come from subtask security gate, not clap: {stderr}"
        );
        assert!(
            stderr.to_ascii_lowercase().contains("cannot"),
            "expected explicit refusal reason for `{args:?}`, got: {stderr}"
        );
    }

    // Channel workers (`CC_MOSS_ROLE=moss-worker`) MUST also be refused from
    // `find`, `ls`, `events`, `moss chat`, and `moss inspect`.
    for args in [
        vec!["find", "secret"],
        vec!["ls"],
        vec!["events"],
        vec!["moss", "chat"],
        vec!["moss", "inspect", "api"],
    ] {
        let out = env
            .cmd(None)
            .env(ROLE_ENV, "moss-worker")
            .args(&args)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success(),
            "CC_MOSS_ROLE=moss-worker must be refused for `{args:?}`: {stderr}"
        );
        assert!(
            !stderr.contains("Usage:") && stderr.to_ascii_lowercase().contains("cannot"),
            "expected worker security refusal for `{args:?}`, got: {stderr}"
        );
    }

    // 2. Guard hard-denies escalation for `moss-subtask` in BOTH Claude and AGY (even in Host mode).
    let moss_home = env.state().join("moss");
    std::fs::create_dir_all(&moss_home).unwrap();
    for (tool, input) in [
        (
            "Write",
            json!({ "file_path": "/work/demo/file.txt", "content": "x" }),
        ),
        ("Agent", json!({ "prompt": "spawn nested subtask" })),
        ("Task", json!({ "prompt": "spawn nested task" })),
        ("CronCreate", json!({ "schedule": "* * * * *" })),
        ("Bash", json!({ "command": "echo hi > out.txt" })),
        ("Bash", json!({ "command": "cc-moss moss act ls" })),
        (
            "Bash",
            json!({ "command": "cc-moss moss deliver r.md --channel C0TEAM12345" }),
        ),
        (
            "Bash",
            json!({ "command": "cc-moss moss brain record --kind journal --body x" }),
        ),
    ] {
        assert!(
            matches!(
                guard::decide_for_role_in(
                    AgentKind::Claude,
                    MossMode::Host,
                    Some(SUBTASK_ROLE),
                    Some(&moss_home),
                    tool,
                    &input,
                ),
                Decision::Deny(_)
            ),
            "Claude subtask guard must deny {tool}: {input}"
        );
    }
    assert_eq!(
        guard::decide_for_role_in(
            AgentKind::Claude,
            MossMode::Host,
            Some(SUBTASK_ROLE),
            Some(&moss_home),
            "Read",
            &json!({ "file_path": "/work/demo/README.md" }),
        ),
        Decision::Allow,
        "Claude subtask guard must allow benign read-only workspace inspection"
    );
    assert!(
        matches!(
            guard::decide_for_role_in(
                AgentKind::Agy,
                MossMode::Host,
                Some(SUBTASK_ROLE),
                Some(&moss_home),
                "write_file",
                &json!({ "Path": "/work/demo/file.txt", "Content": "x" }),
            ),
            Decision::Deny(_)
        ),
        "AGY subtask guard must deny write_file"
    );
    assert_eq!(
        guard::decide_for_role_in(
            AgentKind::Agy,
            MossMode::Host,
            Some(SUBTASK_ROLE),
            Some(&moss_home),
            "read_file",
            &json!({ "Path": "/work/demo/README.md" }),
        ),
        Decision::Allow,
        "AGY subtask guard must allow benign read_file"
    );

    // 3. SubtaskPolicy enforces monotone parent-scope ceiling and strictly read-only capabilities.
    let chan_scope = CallerScope::Channel(TEAM_CHANNEL_ID.into());
    let inherited = SubtaskPolicy::for_parent(chan_scope.clone(), None)
        .unwrap()
        .with_max_steps(999);
    assert_eq!(inherited.effective_scope(), &chan_scope);
    assert_eq!(inherited.max_steps(), HARD_SUBTASK_MAX_STEPS);

    let narrowed =
        SubtaskPolicy::for_parent(chan_scope.clone(), Some(CallerScope::Shared)).unwrap();
    assert_eq!(narrowed.effective_scope(), &CallerScope::Shared);

    // Escalation from Channel -> OwnerPrivate or across channels MUST fail closed.
    assert!(
        SubtaskPolicy::for_parent(chan_scope.clone(), Some(CallerScope::OwnerPrivate)).is_err(),
        "channel subtask must not escalate to OwnerPrivate"
    );
    assert!(
        SubtaskPolicy::for_parent(
            chan_scope.clone(),
            Some(CallerScope::Channel(HOME_CHANNEL_ID.into())),
        )
        .is_err(),
        "channel subtask must not pivot to another channel"
    );
    assert!(
        SubtaskPolicy::for_parent(CallerScope::Shared, Some(chan_scope)).is_err(),
        "shared subtask must not widen to channel scope"
    );

    for &cap in SubtaskCapability::ALL {
        let expected = matches!(
            cap,
            SubtaskCapability::ReadWorkspace | SubtaskCapability::ReadBrain
        );
        assert_eq!(
            inherited.permits(cap),
            expected,
            "unexpected subtask capability permission for {cap:?}"
        );
        assert_eq!(inherited.require(cap).is_ok(), expected);
    }

    let envs = inherited.env_vars();
    assert!(envs.contains(&(ROLE_ENV.into(), SUBTASK_ROLE.into())));
    assert!(envs.contains(&(
        SUBTASK_MAX_STEPS_ENV.into(),
        HARD_SUBTASK_MAX_STEPS.to_string(),
    )));
    assert!(envs.contains(&(BRAIN_SCOPE_ENV.into(), format!("channel:{TEAM_CHANNEL_ID}"))));
    assert!(envs.contains(&(
        SUBTASK_PARENT_SCOPE_ENV.into(),
        format!("channel:{TEAM_CHANNEL_ID}"),
    )));

    // 4. SubtaskBudget tracks steps and sets `truncated: true` when reaching `max_steps`.
    let mut budget = SubtaskBudget::new(3);
    assert_eq!(budget.try_step(), Ok(1));
    assert_eq!(budget.try_step(), Ok(2));
    assert_eq!(budget.try_step(), Ok(3));
    assert!(budget.is_exhausted());
    assert!(!budget.was_truncated());

    let err = budget.try_step().expect_err("4th step must exhaust budget");
    assert_eq!(
        err,
        SubtaskTruncated {
            steps_used: 3,
            max_steps: 3,
        }
    );
    assert!(budget.was_truncated());
    let truncated_outcome = budget.finish("partial read-only summary".into());
    assert!(truncated_outcome.truncated);
    assert_eq!(truncated_outcome.steps_used, 3);
    assert_eq!(truncated_outcome.max_steps, 3);

    let mut under_budget = SubtaskBudget::new(4);
    assert_eq!(under_budget.try_step(), Ok(1));
    assert_eq!(under_budget.try_step(), Ok(2));
    let clean_outcome = under_budget.finish("complete summary".into());
    assert!(!clean_outcome.truncated);
    assert_eq!(clean_outcome.steps_used, 2);
    assert_eq!(clean_outcome.max_steps, 4);
}

#[test]
fn agy_tmux_pane_id_delegation_matching_and_failed_status_on_slot_crash() {
    use moss_core::event::{Context, EndReason, Event, StartSource, TmuxLoc};
    use moss_core::registry::Registry;

    let env = IsolatedEnv::new();
    let t0 = now_ms();

    // 1. Register an AGY delegation created before AGY allocated its own conversation UUID:
    //    `slot_id` holds a synthetic placeholder UUID, while `tmux_pane_id` binds `%77`.
    let task = DelegatedTask::new(
        "synthetic-agy-new-uuid-77",
        Some("agy-refactor".into()),
        TEAM_CHANNEL_ID,
        Some(ORIGIN_THREAD_TS.into()),
        "Run AGY cross-crate audit",
        t0,
    )
    .with_tmux_pane_id(Some("%77".into()));
    let saved = DelegationRegistry::register(&env.state(), task).unwrap();
    assert_eq!(saved.tmux_pane_id.as_deref(), Some("%77"));
    assert_eq!(saved.status, DelegationStatus::Running);

    // 2. Record the real AGY slot in the isolated registry with a completely different ULID
    //    slot_id and conversation_id, sharing only `tmux.pane_id == "%77"`, then crash it.
    let db_path = env.state().join("registry.db");
    let mut reg = Registry::open(&db_path).unwrap();
    let ctx = Context {
        pid: Some(common::dead_pid()),
        pid_start: None,
        tmux: Some(TmuxLoc {
            socket: "/tmp/tmux-isolated-test".into(),
            session_id: Some("$1".into()),
            session_name: Some("agy-refactor".into()),
            pane_id: "%77".into(),
        }),
        launch_args: None,
        provider: None,
        now_ms: t0 + 1_000,
    };
    reg.apply_for_with(
        AgentKind::Agy,
        &Event::Start {
            source: StartSource::Startup,
            session_id: "real-agy-conv-uuid-77".into(),
            cwd: env.dir.path().to_string_lossy().into_owned(),
            title: Some("agy-refactor".into()),
            transcript_path: None,
        },
        &ctx,
        &|_, _| false,
    )
    .unwrap();
    reg.apply_for_with(
        AgentKind::Agy,
        &Event::End {
            session_id: "real-agy-conv-uuid-77".into(),
            reason: EndReason::Abnormal("sigkill".into()),
        },
        &Context {
            now_ms: t0 + 2_000,
            ..ctx
        },
        &|_, _| false,
    )
    .unwrap();
    let crashed_slot = reg
        .slots()
        .unwrap()
        .into_iter()
        .find(|s| s.session_id == "real-agy-conv-uuid-77")
        .expect("real AGY slot in registry");
    assert_ne!(crashed_slot.slot_id, saved.slot_id);
    assert_eq!(
        crashed_slot.tmux.as_ref().map(|t| t.pane_id.as_str()),
        Some("%77")
    );

    // 3. `complete_matching` correlates the crashed AGY slot by `tmux_pane_id` and transitions
    //    the delegation cleanly to `DelegationStatus::Failed` (never leaking `Running`).
    let failed = DelegationRegistry::complete_matching(
        &env.state(),
        &crashed_slot.slot_id,
        &crashed_slot.session_ids,
        crashed_slot.tmux.as_ref().map(|t| t.pane_id.as_str()),
        DelegationStatus::Failed,
        Some("AGY session interrupted before turn completed".into()),
        t0 + 3_000,
    )
    .unwrap();
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0].id, saved.id);
    assert_eq!(failed[0].status, DelegationStatus::Failed);
    assert_eq!(failed[0].origin_channel, TEAM_CHANNEL_ID);
    assert_eq!(
        failed[0].origin_thread_ts.as_deref(),
        Some(ORIGIN_THREAD_TS)
    );
    assert!(DelegationRegistry::list_all(&env.state())
        .unwrap()
        .iter()
        .all(|t| t.status != DelegationStatus::Running));
}

#[test]
fn fast_sub_5s_delegated_finish_debounces_and_never_double_notifies_home_channel() {
    let env = IsolatedEnv::new();
    let t0 = now_ms();

    // Register a delegated task on `slot-fast-1` bound to TEAM_CHANNEL_ID / ORIGIN_THREAD_TS.
    let task = DelegatedTask::new(
        "slot-fast-1",
        Some("fast-lint".into()),
        TEAM_CHANNEL_ID,
        Some(ORIGIN_THREAD_TS.into()),
        "Run quick lint check",
        t0,
    );
    let saved = DelegationRegistry::register(&env.state(), task).unwrap();

    // Feed a fast `<5s` turn completion via `recent_turn_finished_at_ms` without ever
    // having observed `in_turn == true` on a prior 5s patrol tick.
    let mut patrol = PatrolEngine::new(PatrolConfig::default());
    let snap = |finished_ms: Option<i64>| SessionSnapshot {
        slot_id: "slot-fast-1".into(),
        name: "fast-lint".into(),
        cwd: "/work/fast-lint".into(),
        running: true,
        in_turn: false,
        has_open_ask: false,
        has_active_subagent: false,
        transcript_bytes: 512,
        last_activity_ms: t0 + 1_500,
        pane_tail_redacted: None,
        pane_captured_at_ms: None,
        archivable_closed: false,
        recent_turn_finished_at_ms: finished_ms,
    };

    // Tick 1 (t0 + 2s): enters unified 5s debounce, MUST NOT complete prematurely.
    assert!(patrol
        .evaluate(t0 + 2_000, &[snap(Some(t0 + 1_500))], &[])
        .is_empty());
    assert!(patrol
        .evaluate(t0 + 2_000 + COMPLETION_DEBOUNCE_MS - 1, &[snap(None)], &[])
        .is_empty());

    // Tick 2 (t0 + 2s + 5s): emits exactly one SessionCompleted action.
    let completed_at = t0 + 2_000 + COMPLETION_DEBOUNCE_MS;
    let actions = patrol.evaluate(completed_at, &[snap(None)], &[]);
    assert_eq!(actions.len(), 1);
    assert!(matches!(
        &actions[0],
        PatrolAction::SessionCompleted { slot_id, .. } if slot_id == "slot-fast-1"
    ));

    // Subsequent tick (even if old finish timestamp were seen again) produces ZERO duplicates.
    assert!(patrol
        .evaluate(completed_at + 5_000, &[snap(Some(t0 + 1_500))], &[])
        .is_empty());

    // Complete the delegation and ensure only the origin thread is notified (not HOME_CHANNEL_ID).
    let done = DelegationRegistry::complete_matching(
        &env.state(),
        "slot-fast-1",
        &[],
        None,
        DelegationStatus::Completed,
        Some("Lint clean".into()),
        completed_at,
    )
    .unwrap();
    assert_eq!(done.len(), 1);
    assert_eq!(done[0].id, saved.id);
    assert_eq!(done[0].origin_channel, TEAM_CHANNEL_ID);
    assert_ne!(done[0].origin_channel, HOME_CHANNEL_ID);
    assert_eq!(done[0].origin_thread_ts.as_deref(), Some(ORIGIN_THREAD_TS));
}
