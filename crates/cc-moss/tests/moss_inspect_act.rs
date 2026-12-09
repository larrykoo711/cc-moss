//! Integration tests for T3.1:
//! - `cc-moss moss inspect <session> [--json] [--lines N]`
//! - `cc-moss moss act inspect|unarchive|note|restart-cancel|restart|adopt|send|new`
//! - Credential redaction, Steward consent enforcement, working-directory guard,
//!   and Moss self-protection invariants.

mod common;

use std::io::Write;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use common::{dead_pid, fixture, ls_json, FakeProcess, World};

struct Daemon(Child);

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn moss_cmd(w: &World) -> Command {
    common::debug_only();
    let mut cmd = w.cc_moss();
    cmd.env("CC_MOSS_MOSS_SOCKET", &w.socket)
        .env("CC_MOSS_MOSS_CHECK_MS", "200")
        .env("CC_MOSS_MOSS_STEPS_MS", "300,600")
        .env("CC_MOSS_DAEMON_HEARTBEAT_MS", "500")
        .env("CC_MOSS_MOSS_REGISTRY_MS", "200");
    cmd
}

fn daemon(w: &World) -> Daemon {
    let mut cmd = moss_cmd(w);
    cmd.env("CC_MOSS_CLAUDE_BIN", fixture("moss-claude"));
    let child = cmd
        .args(["daemon", "run"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn cc-moss daemon run");
    Daemon(child)
}

fn wait_until<T>(what: &str, secs: u64, mut f: impl FnMut() -> Option<T>) -> T {
    let until = Instant::now() + Duration::from_secs(secs.max(30));
    loop {
        if let Some(v) = f() {
            return v;
        }
        assert!(Instant::now() < until, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn moss_up(w: &World) {
    wait_until("Moss to run", 20, || {
        let all = ls_json(&w.state(), false);
        all["sessions"]
            .as_array()?
            .iter()
            .any(|s| s["role"] == "moss" && s["status"] == "running")
            .then_some(())
    });
}

fn session<'a>(all: &'a serde_json::Value, sid: &str) -> Option<&'a serde_json::Value> {
    all["sessions"]
        .as_array()?
        .iter()
        .find(|s| s["session_id"] == sid)
}

fn act(w: &World, args: &[&str]) -> (serde_json::Value, bool) {
    let out = moss_cmd(w)
        .args(["moss", "act"])
        .args(args)
        .arg("--wait")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    let v = serde_json::from_str(text.trim()).unwrap_or_else(|e| panic!("{e}: {out:?}"));
    (v, out.status.success())
}

fn drop_raw_request(
    w: &World,
    id: &str,
    action: &str,
    args: &[&str],
    because: Option<&str>,
) -> serde_json::Value {
    let home = w.state().join("moss");
    std::fs::create_dir_all(home.join("actions")).unwrap();
    let mut req = serde_json::json!({
        "schema": 1,
        "id": id,
        "at": rfc3339(now_ms()),
        "action": action,
        "args": args,
    });
    if let Some(b) = because {
        req["because"] = serde_json::Value::String(b.to_string());
    }
    let path = home.join(format!("actions/{id}.json"));
    std::fs::write(&path, req.to_string()).unwrap();
    let result = home.join(format!("actions/{id}.result.json"));
    let out: serde_json::Value = wait_until(&format!("result for {id}"), 15, || {
        serde_json::from_str(&std::fs::read_to_string(&result).ok()?).ok()
    });
    let _ = std::fs::remove_file(&result);
    out
}

fn audit(w: &World) -> Vec<serde_json::Value> {
    std::fs::read_to_string(w.state().join("audit.jsonl"))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

fn rfc3339(ms: i64) -> String {
    let secs = ms.div_euclid(1000);
    let (days, rest) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:03}Z",
        rest / 3600,
        rest / 60 % 60,
        rest % 60,
        ms.rem_euclid(1000)
    )
}

fn append_chat(w: &World, lines: &[serde_json::Value]) {
    let home = w.state().join("moss");
    std::fs::create_dir_all(&home).unwrap();
    let mut text = String::new();
    for l in lines {
        text.push_str(&l.to_string());
        text.push('\n');
    }
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(home.join("chat.jsonl"))
        .unwrap()
        .write_all(text.as_bytes())
        .unwrap();
}

fn propose_and_approve(w: &World, tag: &str, action: &str, target: &str, yes: &str) -> String {
    let now = now_ms();
    let q_id = format!("q-{tag}-{now}");
    let y_id = format!("y-{tag}-{now}");
    append_chat(
        w,
        &[
            serde_json::json!({
                "schema": 1,
                "id": q_id,
                "at": rfc3339(now - 5_000),
                "from": "moss",
                "text": format!("Confirm {action}?"),
                "buttons": [yes, "No"],
                "proposals": [{"action": action, "slot_id": target, "yes": [yes]}]
            }),
            serde_json::json!({
                "schema": 1,
                "id": y_id,
                "at": rfc3339(now - 2_000),
                "from": "you",
                "text": yes
            }),
        ],
    );
    y_id
}

const SAID: &str = concat!(
    r#"{"type":"user","timestamp":"2026-11-09T10:00:00Z","message":{"role":"user","content":"investigate issue"}}"#,
    "\n",
    r#"{"type":"system","subtype":"turn_duration"}"#,
    "\n",
);

fn dropped(w: &World, sid: &str, cwd: &Path) {
    std::fs::create_dir_all(cwd).unwrap();
    let transcript = w.path("fifos").join(format!("{sid}.jsonl"));
    std::fs::write(&transcript, SAID).unwrap();
    let start = serde_json::json!({
        "session_id": sid,
        "transcript_path": transcript,
        "cwd": cwd,
        "hook_event_name": "SessionStart",
        "source": "startup",
        "session_title": sid.split('-').next().unwrap(),
    });
    let out = common::hook(
        &w.state(),
        "session-start",
        &start.to_string(),
        Some(dead_pid()),
    );
    assert!(out.status.success(), "{out:?}");
    wait_until("dropped session", 10, || {
        let all = ls_json(&w.state(), true);
        (session(&all, sid)?["status"] == "interrupted").then_some(())
    });
}

#[test]
fn moss_inspect_redacts_secrets_and_returns_sanitized_diagnosis() {
    let w = World::new("inspect-redact");
    let _d = daemon(&w);
    moss_up(&w);

    // Start a live tmux session printing synthetic credentials and a benign marker.
    let sid = "aa11bb22-0000-4000-8000-000000000001";
    let work = w.path("work");
    std::fs::create_dir_all(&work).unwrap();
    let script = w.path("emit-secrets.sh");
    // Synthetic fake tokens strictly for redaction testing.
    let fake_secrets = [
        concat!("sk-", "ant-api03-1234567890abcdef1234"),
        concat!("sk-", "test-1234567890abcdef123456"),
        concat!("xox", "b-1234567890-abcdef12345"),
        concat!("xap", "p-1-A012345-987654321-abcdef"),
        concat!("gh", "p_1234567890abcdefghij123456"),
        concat!("AK", "IAIOSFODNN7EXAMPLE"),
        "tok_bearer_secret_9876543210",
        "my_secret_api_key_value_42",
        "hunter2supersecret",
    ];
    let body = format!(
        "#!/bin/sh\n\
         printf 'DIAG_MARKER_OK\\n'\n\
         printf 'ANTHROPIC_KEY={}\\n'\n\
         printf 'OPENAI_KEY={}\\n'\n\
         printf 'SLACK_BOT={}\\n'\n\
         printf 'SLACK_APP={}\\n'\n\
         printf 'GH_TOKEN={}\\n'\n\
         printf 'AWS_KEY={}\\n'\n\
         printf 'Authorization: Bearer {}\\n'\n\
         printf 'api_key={} password={}\\n'\n\
         sleep 60\n",
        fake_secrets[0],
        fake_secrets[1],
        fake_secrets[2],
        fake_secrets[3],
        fake_secrets[4],
        fake_secrets[5],
        fake_secrets[6],
        fake_secrets[7],
        fake_secrets[8],
    );
    std::fs::write(&script, body).unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    w.tmux(&[
        "new-session",
        "-d",
        "-s",
        "host_diag",
        "-c",
        &work.to_string_lossy(),
        &script.to_string_lossy(),
    ]);
    let pane_info = w.tmux(&[
        "list-panes",
        "-t",
        "=host_diag",
        "-F",
        "#{pane_id}\t#{session_id}\t#{pane_pid}",
    ]);
    let mut parts = pane_info.trim().split('\t');
    let pane_id = parts.next().unwrap().to_string();
    let tmux_sid = parts.next().unwrap().to_string();
    let pane_pid: u32 = parts.next().unwrap().parse().unwrap();

    // Wait until the pane has printed the lines.
    wait_until("pane prints secrets", 10, || {
        let cap = w.tmux(&["capture-pane", "-p", "-t", &pane_id]);
        cap.contains("DIAG_MARKER_OK")
            .then_some(())
            .filter(|_| cap.contains("hunter2supersecret"))
    });

    // Register this live tmux session via hook with TMUX env.
    let socket_path = w
        .tmux(&["display-message", "-p", "#{socket_path}"])
        .trim()
        .to_string();
    let start = serde_json::json!({
        "session_id": sid,
        "transcript_path": w.path("fifos").join(format!("{sid}.jsonl")),
        "cwd": work,
        "hook_event_name": "SessionStart",
        "source": "startup",
        "session_title": "diag",
    });
    let mut hcmd = common::bin();
    hcmd.env("CC_MOSS_STATE_DIR", w.state())
        .env("CLAUDE_PID", pane_pid.to_string())
        .env("TMUX", format!("{socket_path},1,0"))
        .env("TMUX_PANE", &pane_id)
        .args(["hook", "session-start"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = hcmd.spawn().unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(start.to_string().as_bytes())
        .unwrap();
    assert!(child.wait_with_output().unwrap().status.success());

    // Write a hook.log error containing synthetic secrets.
    let hook_log = format!(
        "2026-12-01T10:00:00Z session-start error: {sid} failed Bearer {} token=secret_hook_token_1234\n",
        fake_secrets[6]
    );
    std::fs::write(w.state().join("hook.log"), hook_log).unwrap();

    // 1. Direct CLI: `cc-moss moss inspect diag --json --lines 30`
    let cli = moss_cmd(&w)
        .args(["moss", "inspect", "diag", "--json", "--lines", "30"])
        .output()
        .unwrap();
    assert!(cli.status.success(), "{cli:?}");
    let stdout = String::from_utf8_lossy(&cli.stdout);
    let report: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(report["schema"], 1);
    assert_eq!(report["name"], "diag");
    assert_eq!(report["agent"], "claude");
    assert_eq!(report["effective_status"], "running");
    assert_eq!(report["alive"], true);
    assert_eq!(report["tmux"]["session_id"], tmux_sid);
    assert!(
        !report["recent_events"].as_array().unwrap().is_empty(),
        "recent_events populated: {report}"
    );
    let tail = report["tmux_tail"].as_array().expect("tmux_tail present");
    let tail_joined = tail
        .iter()
        .filter_map(|v| v.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(tail_joined.contains("DIAG_MARKER_OK"), "{tail_joined}");
    assert!(tail_joined.contains("[REDACTED]"), "{tail_joined}");
    let hook_errs = report["recent_hook_errors"]
        .as_array()
        .expect("recent_hook_errors present");
    assert!(!hook_errs.is_empty(), "{report}");
    assert!(
        hook_errs[0].as_str().unwrap().contains("[REDACTED]"),
        "{hook_errs:?}"
    );
    for secret in &fake_secrets {
        assert!(
            !stdout.contains(secret),
            "CLI inspect leaked secret `{secret}` in:\n{stdout}"
        );
    }
    assert!(
        !stdout.contains("secret_hook_token_1234"),
        "CLI inspect leaked hook secret:\n{stdout}"
    );

    // 2. Daemon-mediated `cc-moss moss act inspect diag --wait` (for sandboxed Moss)
    let (out, ok) = act(&w, &["inspect", "diag"]);
    assert!(ok, "{out}");
    assert_eq!(out["outcome"], "done", "{out}");
    let msg = out["message"].as_str().unwrap();
    assert!(msg.contains("session: diag"), "{msg}");
    assert!(msg.contains("DIAG_MARKER_OK"), "{msg}");
    assert!(msg.contains("[REDACTED]"), "{msg}");
    assert!(msg.contains("recent_events"), "{msg}");
    assert!(msg.contains("recent_hook_errors"), "{msg}");
    for secret in &fake_secrets {
        assert!(
            !msg.contains(secret),
            "moss act inspect leaked secret `{secret}` in:\n{msg}"
        );
    }
    assert!(!msg.contains("secret_hook_token_1234"), "{msg}");
    let audit_text = std::fs::read_to_string(w.state().join("audit.jsonl")).unwrap_or_default();
    for secret in &fake_secrets {
        assert!(!audit_text.contains(secret), "audit leaked `{secret}`");
    }
}

#[test]
fn moss_act_enforces_steward_consent_for_restart_adopt_send_new() {
    let w = World::new("act-steward-consent");
    let _d = daemon(&w);
    moss_up(&w);

    // Live tmux session `api` for restart & send tests.
    w.new_session("api");
    wait_until("api running in registry", 15, || {
        ls_json(&w.state(), false)["sessions"]
            .as_array()?
            .iter()
            .find(|s| s["name"] == "api" && s["status"] == "running" && !s["tmux"].is_null())
            .map(|_| ())
    });
    let api_slot_id = ls_json(&w.state(), false)["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == "api")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();

    // Live non-tmux session `solo` for adopt consent check.
    let solo_proc = FakeProcess::spawn();
    let solo_sid = "bb22cc33-0000-4000-8000-000000000002";
    let solo_cwd = w.path("solo-work");
    std::fs::create_dir_all(&solo_cwd).unwrap();
    let solo_start = serde_json::json!({
        "session_id": solo_sid,
        "transcript_path": w.path("fifos").join(format!("{solo_sid}.jsonl")),
        "cwd": solo_cwd,
        "hook_event_name": "SessionStart",
        "source": "startup",
        "session_title": "solo",
    });
    assert!(common::hook(
        &w.state(),
        "session-start",
        &solo_start.to_string(),
        solo_proc.pid(),
    )
    .status
    .success());

    // Valid project directory for `new`.
    let project_dir = w.path("new-project");
    std::fs::create_dir_all(&project_dir).unwrap();
    let project_str = project_dir.to_string_lossy().into_owned();

    // 1. CLI MUST refuse all 4 consent-gated actions without `--because`.
    for args in [
        vec!["moss", "act", "restart", "api", "--wait"],
        vec!["moss", "act", "adopt", "solo", "--wait"],
        vec!["moss", "act", "send", "api", "hello", "--wait"],
        vec!["moss", "act", "new", &project_str, "--wait"],
    ] {
        let out = moss_cmd(&w).args(&args).output().unwrap();
        assert!(!out.status.success(), "expected refusal for {args:?}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains("go-ahead"),
            "expected go-ahead message for {args:?}, got: {stderr}"
        );
    }

    // 2. Hand-crafted raw requests without `because` MUST be refused by daemon & audited.
    let raw_cases: [(&str, &str, Vec<&str>); 4] = [
        ("0000000000010-r00001", "restart", vec!["api"]),
        ("0000000000011-r00002", "adopt", vec!["solo"]),
        ("0000000000012-r00003", "send", vec!["api", "echo hi"]),
        ("0000000000013-r00004", "new", vec![project_str.as_str()]),
    ];
    for (id, action, args) in &raw_cases {
        let res = drop_raw_request(&w, id, action, args, None);
        assert_eq!(
            res["outcome"], "refused",
            "daemon must refuse {action} without because: {res}"
        );
    }
    let audited = audit(&w);
    for (_, action, _) in &raw_cases {
        assert!(
            audited
                .iter()
                .any(|l| l["action"] == *action && l["outcome"] == "refused"),
            "missing refused audit entry for {action}: {audited:?}"
        );
    }

    // 3. Wrong-action `--because` MUST be refused.
    let wrong_yes = propose_and_approve(&w, "wrong", "end", &api_slot_id, "End api");
    let (out, ok) = act(&w, &["send", "api", "hello", "--because", &wrong_yes]);
    assert!(!ok && out["outcome"] == "refused", "{out}");

    // 4. Valid `--because` lets `send` succeed and delivers text to tmux pane.
    let send_yes = propose_and_approve(&w, "send", "send", &api_slot_id, "Send to api");
    let (out, ok) = act(
        &w,
        &["send", "api", "hello from moss", "--because", &send_yes],
    );
    assert!(ok && out["outcome"] == "done", "{out}");
    wait_until("sent text in api tmux pane", 10, || {
        w.tmux(&["capture-pane", "-p", "-t", "host_api"])
            .contains("hello from moss")
            .then_some(())
    });
    // Reusing the same `--because` must fail.
    let (out, ok) = act(&w, &["send", "api", "again", "--because", &send_yes]);
    assert!(!ok && out["outcome"] == "refused", "{out}");

    // 5. Valid `--because` lets `new` launch a detached session in `project_dir`.
    let canon_project = std::fs::canonicalize(&project_dir)
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let new_yes = propose_and_approve(&w, "new", "new", &canon_project, "Start session in project");
    let (out, ok) = act(
        &w,
        &[
            "new",
            &project_str,
            "--name",
            "fresh-demo",
            "--because",
            &new_yes,
        ],
    );
    assert!(ok && out["outcome"] == "done", "{out}");
    wait_until("fresh-demo tmux session", 15, || {
        w.session_names()
            .contains(&"host_fresh-demo".to_string())
            .then_some(())
    });
}

#[test]
fn moss_act_refuses_targeting_moss_itself() {
    let w = World::new("act-refuse-moss");
    let _d = daemon(&w);
    moss_up(&w);

    let all = ls_json(&w.state(), true);
    let moss_slot_id = all["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["role"] == "moss")
        .expect("moss slot")["id"]
        .as_str()
        .unwrap()
        .to_string();

    // Direct CLI `moss inspect` refuses targeting Moss itself.
    let cli = moss_cmd(&w)
        .args(["moss", "inspect", &moss_slot_id])
        .output()
        .unwrap();
    assert!(!cli.status.success(), "CLI inspect must refuse Moss itself");

    // Every single new session-targeting action must refuse targeting Moss by slot_id!
    let cases: [(&str, Vec<&str>); 7] = [
        ("inspect", vec![moss_slot_id.as_str()]),
        ("unarchive", vec![moss_slot_id.as_str()]),
        ("note", vec![moss_slot_id.as_str(), "tamper note"]),
        ("restart-cancel", vec![moss_slot_id.as_str()]),
        ("restart", vec![moss_slot_id.as_str()]),
        ("adopt", vec![moss_slot_id.as_str()]),
        ("send", vec![moss_slot_id.as_str(), "echo pwn"]),
    ];
    for (idx, (action, args)) in cases.iter().enumerate() {
        let id = format!("000000000002{idx}-m0000{idx}");
        let res = drop_raw_request(&w, &id, action, args, None);
        assert_eq!(
            res["outcome"], "refused",
            "action `{action}` must refuse targeting Moss: {res}"
        );
        assert!(
            res["message"]
                .as_str()
                .unwrap_or("")
                .contains("Moss does not act on itself"),
            "unexpected refusal reason for `{action}`: {res}"
        );
    }
    let audited = audit(&w);
    assert!(
        audited.len() >= cases.len() && audited.iter().all(|l| l["outcome"] == "refused"),
        "{audited:?}"
    );
}

#[test]
fn moss_act_safe_actions_and_new_working_directory_guard() {
    let w = World::new("act-safe-and-wd");
    let _d = daemon(&w);
    moss_up(&w);

    let sid = "cc33dd44-0000-4000-8000-000000000003";
    dropped(&w, sid, &w.path("proj"));

    // 1. Archive via CLI, then `moss act unarchive --wait` (no consent required).
    let arch = moss_cmd(&w).args(["archive", sid]).output().unwrap();
    assert!(arch.status.success(), "{arch:?}");
    assert!(
        !session(&ls_json(&w.state(), true), sid).unwrap()["archived_at"].is_null(),
        "session should be archived"
    );
    let (out, ok) = act(&w, &["unarchive", sid]);
    assert!(ok && out["outcome"] == "done", "{out}");
    assert!(
        session(&ls_json(&w.state(), true), sid).unwrap()["archived_at"].is_null(),
        "session should be unarchived"
    );

    // 2. `moss act note --wait` (no consent required).
    let (out, ok) = act(&w, &["note", sid, "waiting on upstream PR"]);
    assert!(ok && out["outcome"] == "done", "{out}");
    let all = ls_json(&w.state(), true);
    assert_eq!(
        session(&all, sid).unwrap()["notes"]["note"],
        "waiting on upstream PR"
    );

    // 3. `moss act restart-cancel --wait` (no consent required).
    // Register a live busy session so the daemon's provider Watcher::drain keeps
    // it queued (`Status::Running` + `in_turn`) until `restart-cancel` removes it.
    let busy_proc = FakeProcess::spawn();
    let busy_sid = "cc33dd44-0000-4000-8000-000000000009";
    let busy_dir = w.path("busy-proj");
    std::fs::create_dir_all(&busy_dir).unwrap();
    let busy_transcript = w.path("fifos").join(format!("{busy_sid}.jsonl"));
    std::fs::write(
        &busy_transcript,
        r#"{"type":"user","timestamp":"2026-11-09T10:00:00Z","message":{"role":"user","content":"still working"}}"#,
    )
    .unwrap();
    let busy_start = serde_json::json!({
        "session_id": busy_sid,
        "transcript_path": busy_transcript,
        "cwd": busy_dir,
        "hook_event_name": "SessionStart",
        "source": "startup",
        "session_title": "busy",
    });
    let out = common::hook(
        &w.state(),
        "session-start",
        &busy_start.to_string(),
        busy_proc.pid(),
    );
    assert!(out.status.success(), "{out:?}");
    let busy_prompt = serde_json::json!({
        "session_id": busy_sid,
        "hook_event_name": "UserPromptSubmit",
        "prompt": "still working",
        "session_title": "busy",
    });
    let out = common::hook(
        &w.state(),
        "user-prompt-submit",
        &busy_prompt.to_string(),
        busy_proc.pid(),
    );
    assert!(out.status.success(), "{out:?}");
    let busy_slot_id = wait_until("busy running session", 10, || {
        let all = ls_json(&w.state(), true);
        let s = session(&all, busy_sid)?;
        (s["status"] == "running").then(|| s["id"].as_str().unwrap().to_string())
    });

    let queue_dir = w.state().join("daemon");
    std::fs::create_dir_all(&queue_dir).unwrap();
    std::fs::write(
        queue_dir.join("restart-queue.json"),
        serde_json::json!([{
            "slot_id": busy_slot_id,
            "recheck": false,
            "attempts": 0,
            "provider_default": false,
            "executing": false,
            "execution_until_ms": 0
        }])
        .to_string(),
    )
    .unwrap();
    let (out, ok) = act(&w, &["restart-cancel", busy_sid]);
    assert!(ok && out["outcome"] == "done", "{out}");
    let after_queue: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(queue_dir.join("restart-queue.json")).unwrap(),
    )
    .unwrap();
    assert!(
        after_queue.as_array().unwrap().is_empty(),
        "restart queue should be cleared: {after_queue}"
    );
    drop(busy_proc);

    // 4. `moss act new` MUST enforce working_directory::check even with valid consent!
    let home = w.path("home");
    let gemini = home.join(".gemini");
    std::fs::create_dir_all(&gemini).unwrap();
    let etc_yes = propose_and_approve(&w, "etc", "new", "/etc", "Start session in /etc");
    let (out, ok) = act(&w, &["new", "/etc", "--because", &etc_yes]);
    assert!(
        !ok && out["outcome"] == "refused",
        "/etc must be refused: {out}"
    );
    assert!(
        out["message"]
            .as_str()
            .unwrap_or("")
            .contains("cannot be used as a session working directory"),
        "expected working_directory Forbidden refusal for /etc: {out}"
    );

    let gemini_str = gemini.to_string_lossy().into_owned();
    let gem_yes = propose_and_approve(&w, "gem", "new", &gemini_str, "Start session in .gemini");
    let (out, ok) = act(&w, &["new", "~/.gemini", "--because", &gem_yes]);
    assert!(
        !ok && out["outcome"] == "refused",
        "~/.gemini must be refused: {out}"
    );
    assert!(
        out["message"]
            .as_str()
            .unwrap_or("")
            .contains("cannot be used as a session working directory"),
        "expected working_directory Forbidden refusal for ~/.gemini: {out}"
    );
}
