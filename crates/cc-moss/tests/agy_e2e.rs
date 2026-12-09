//! Isolated end-to-end tests for Antigravity CLI (`agy`) support across
//! `hook --agent agy`, `setup --agent agy`, `doctor`, `new --agent agy`,
//! `reconcile`, `restore`, and mixed Claude + AGY `ls`.
//!
//! Every test runs against a temporary `HOME`, temporary `CC_MOSS_STATE_DIR`,
//! and an isolated `CC_MOSS_TMUX_SOCKET` that is destroyed on drop.

mod common;

use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use common::{bin, dead_pid, fixture, ls_json, wait_for, FakeProcess, World};
use rusqlite::Connection;
use serde_json::{json, Value};

fn write_executable(path: &Path, script: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, script).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

/// On Linux, executing a freshly written script from a multi-threaded test
/// binary can transiently hit `ETXTBSY` while a sibling thread forks a child.
fn output_retry_etxtbsy(cmd: &mut Command) -> Output {
    for _ in 0..20 {
        match cmd.output() {
            Ok(out) => return out,
            Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy => {
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            Err(e) => panic!("failed to run command: {e}"),
        }
    }
    cmd.output().unwrap()
}

fn agy_hook(
    state: &Path,
    home: &Path,
    args: &[&str],
    stdin: &str,
    agy_pid: Option<u32>,
    extra_env: &[(&str, &str)],
) -> Output {
    let mut cmd = bin();
    cmd.env("HOME", home)
        .env("CC_MOSS_STATE_DIR", state)
        .arg("hook")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(pid) = agy_pid {
        cmd.env("CC_MOSS_AGY_PID", pid.to_string());
    }
    for (k, v) in extra_env {
        cmd.env(k, v);
    }
    let mut child = cmd.spawn().expect("spawn cc-moss hook --agent agy");
    match child.stdin.take().unwrap().write_all(stdin.as_bytes()) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => {}
        Err(e) => panic!("write hook stdin: {e}"),
    }
    child.wait_with_output().unwrap()
}

fn agy_start_payload(conv_id: &str, cwd: &Path, transcript: &Path) -> String {
    json!({
        "conversationId": conv_id,
        "cwd": cwd,
        "workspacePaths": [cwd],
        "hookEventName": "SessionStart",
        "lastUserInput": "initial request",
        "transcriptPath": transcript,
    })
    .to_string()
}

fn agy_pre_invocation_payload(
    conv_id: &str,
    cwd: &Path,
    transcript: &Path,
    invocation_num: u64,
    last_user_input: &str,
) -> String {
    json!({
        "conversationId": conv_id,
        "cwd": cwd,
        "workspacePaths": [cwd],
        "hookEventName": "PreInvocation",
        "invocationNum": invocation_num,
        "lastUserInput": last_user_input,
        "transcriptPath": transcript,
    })
    .to_string()
}

fn agy_pre_tool_payload(conv_id: &str, cwd: &Path, tool_name: &str, args: Value) -> String {
    json!({
        "conversationId": conv_id,
        "cwd": cwd,
        "hookEventName": "PreToolUse",
        "toolCall": {
            "id": "call_1",
            "name": tool_name,
            "args": args,
        }
    })
    .to_string()
}

fn agy_post_tool_payload(conv_id: &str, cwd: &Path, tool_name: &str) -> String {
    json!({
        "conversationId": conv_id,
        "cwd": cwd,
        "hookEventName": "PostToolUse",
        "error": "",
        "toolCall": {
            "id": "call_1",
            "name": tool_name,
            "args": {},
        }
    })
    .to_string()
}

fn agy_stop_payload(conv_id: &str, cwd: &Path) -> String {
    json!({
        "conversationId": conv_id,
        "cwd": cwd,
        "hookEventName": "Stop",
        "terminationReason": "NO_TOOL_CALL",
        "fullyIdle": true,
    })
    .to_string()
}

/// Mutation red signal #2:
/// `hook --agent agy pre-tool-use` MUST output strictly 0 bytes (empty stdout),
/// never `{}` (which denies all tools in agy) or `allow` (which bypasses
/// permissions.deny), while recording `ask_question` attention and clearing it
/// on `post-tool-use`.
#[test]
fn agy_hook_pre_tool_use_stdout_is_empty_and_sets_attention() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let state = dir.path().join("state");
    let work = dir.path().join("work");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&work).unwrap();
    let transcript = dir.path().join("transcript_full.jsonl");
    fs::write(&transcript, "{}\n").unwrap();

    let proc = FakeProcess::spawn();
    let conv_id = "11111111-1111-4111-8111-111111111111";

    // SessionStart outputs `{}\n` and adopts CC_MOSS_SESSION_NAME.
    let start_out = agy_hook(
        &state,
        &home,
        &["--agent", "agy", "session-start"],
        &agy_start_payload(conv_id, &work, &transcript),
        proc.pid(),
        &[("CC_MOSS_SESSION_NAME", "agy-ask")],
    );
    assert!(start_out.status.success());
    assert_eq!(start_out.stdout, b"{}\n");

    // PreToolUse for ask_question: strictly 0 bytes stdout!
    let ask_payload = agy_pre_tool_payload(
        conv_id,
        &work,
        "ask_question",
        json!({
            "questions": [{
                "question": "Deploy to staging?",
                "options": ["Yes", "No"],
                "is_multi_select": false
            }]
        }),
    );
    let pre_out = agy_hook(
        &state,
        &home,
        &["--agent", "agy", "pre-tool-use"],
        &ask_payload,
        proc.pid(),
        &[],
    );
    assert!(pre_out.status.success());
    assert!(
        pre_out.stdout.is_empty(),
        "PreToolUse stdout must be strictly 0 bytes, got: {:?}",
        String::from_utf8_lossy(&pre_out.stdout)
    );

    // Also check `--agent=agy` after event name for non-ask tool: still 0 bytes.
    let other_pre = agy_hook(
        &state,
        &home,
        &["pre-tool-use", "--agent=agy", "--unknown-future-flag"],
        &agy_pre_tool_payload(conv_id, &work, "run_command", json!({"CommandLine": "ls"})),
        proc.pid(),
        &[],
    );
    assert!(other_pre.status.success());
    assert!(
        other_pre.stdout.is_empty(),
        "PreToolUse for other tool must also output 0 bytes, got: {:?}",
        String::from_utf8_lossy(&other_pre.stdout)
    );

    // Verify slot has agent=agy, name=agy-ask, attention=question.
    let listed = ls_json(&state, true);
    let sessions = listed["sessions"].as_array().unwrap();
    assert_eq!(sessions.len(), 1, "{listed}");
    assert_eq!(sessions[0]["agent"], "agy");
    assert_eq!(sessions[0]["name"], "agy-ask");
    assert_eq!(sessions[0]["attention"], "question");

    // Verify needs_you event carries the question summary.
    let events_out = bin()
        .env("HOME", &home)
        .env("CC_MOSS_STATE_DIR", &state)
        .args(["events", "--json"])
        .output()
        .unwrap();
    assert!(events_out.status.success());
    let events: Value = serde_json::from_slice(&events_out.stdout).unwrap();
    assert!(
        events["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["kind"] == "needs_you"
                && e["detail"]["reason"] == "question"
                && e["detail"]["message"] == "Deploy to staging?"),
        "expected needs_you event: {events}"
    );

    // PostToolUse clears attention and outputs `{}\n`.
    let post_out = agy_hook(
        &state,
        &home,
        &["--agent", "agy", "post-tool-use"],
        &agy_post_tool_payload(conv_id, &work, "ask_question"),
        proc.pid(),
        &[],
    );
    assert!(post_out.status.success());
    assert_eq!(post_out.stdout, b"{}\n");

    let listed = ls_json(&state, true);
    assert!(listed["sessions"][0]["attention"].is_null(), "{listed}");
    // AGY sessions have no Claude API provider settings, so `ls --json` must
    // never emit `provider_model: { uncertain: true }` or `provider_restart`.
    assert!(
        listed["sessions"][0]["provider_model"].is_null(),
        "agy session should not emit provider_model: {listed}"
    );
    assert!(
        listed["sessions"][0]["provider_restart"].is_null(),
        "agy session should not emit provider_restart: {listed}"
    );
}

/// Mutation red signal #3:
/// `hook --agent agy` discovers the owning `agy` ancestor process without
/// `CC_MOSS_AGY_PID` and filters headless `-p` / `--print` / non-interactive
/// subcommands so one-shot invocations never pollute `registry.db`, while
/// still writing `{}\n` to stdout.
#[test]
fn agy_hook_skips_headless_print_invocation() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let state = dir.path().join("state");
    let work = dir.path().join("work");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&work).unwrap();
    let transcript = dir.path().join("headless.jsonl");
    fs::write(&transcript, "{}\n").unwrap();

    // Create a script literally named `agy` so ancestor-chain lookup finds it
    // without CC_MOSS_AGY_PID.
    let fake_agy = dir.path().join("bin/agy");
    write_executable(
        &fake_agy,
        r#"#!/bin/bash
set -euo pipefail
out_start=$(printf '%s' "$TEST_START_PAYLOAD" | "$CC_MOSS_BIN" hook --agent agy session-start)
out_pre=$(printf '%s' "$TEST_PRE_PAYLOAD" | "$CC_MOSS_BIN" hook --agent agy pre-invocation)
out_tool=$(printf '%s' "$TEST_TOOL_PAYLOAD" | "$CC_MOSS_BIN" hook --agent agy pre-tool-use)
printf 'START=%s\nPRE=%s\nTOOL_LEN=%d\n' "$out_start" "$out_pre" "${#out_tool}"
"#,
    );

    for argv in [
        vec!["-p", "reply with just OK"],
        vec!["--print", "summarize this"],
        vec!["mcp", "list"],
    ] {
        let conv_id = "22222222-2222-4222-8222-222222222222";
        let mut cmd = Command::new(&fake_agy);
        cmd.args(&argv)
            .env("HOME", &home)
            .env("CC_MOSS_STATE_DIR", &state)
            .env("CC_MOSS_BIN", env!("CARGO_BIN_EXE_cc-moss"))
            .env(
                "TEST_START_PAYLOAD",
                agy_start_payload(conv_id, &work, &transcript),
            )
            .env(
                "TEST_PRE_PAYLOAD",
                agy_pre_invocation_payload(conv_id, &work, &transcript, 0, "reply with just OK"),
            )
            .env(
                "TEST_TOOL_PAYLOAD",
                agy_pre_tool_payload(
                    conv_id,
                    &work,
                    "ask_question",
                    json!({"questions": [{"question": "ignored?"}]}),
                ),
            )
            .env_remove("CC_MOSS_AGY_PID")
            .env_remove("TMUX")
            .env_remove("TMUX_PANE");
        let out = output_retry_etxtbsy(&mut cmd);
        assert!(
            out.status.success(),
            "fake agy {argv:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(stdout.contains("START={}"), "stdout: {stdout}");
        assert!(stdout.contains("PRE={}"), "stdout: {stdout}");
        assert!(stdout.contains("TOOL_LEN=0"), "stdout: {stdout}");
    }

    let listed = ls_json(&state, true);
    assert_eq!(
        listed["sessions"].as_array().unwrap().len(),
        0,
        "headless agy invocations must not register sessions: {listed}"
    );
}

/// Mutation red signal #4:
/// `cc-moss new --agent agy` launches `agy` WITHOUT Claude-only `--session-id`
/// or `--name=`, honours `[sessions] default_agent`, `[agy] permission_mode`,
/// `--safe`, and emits `"agent": "agy"` in `--detach --json` receipts.
#[test]
fn agy_new_builds_agy_argv_without_claude_session_id_and_honours_default_agent() {
    let w = World::new("agy-new");
    let fake_agy = w.path("bin/fake-agy");
    let log_dir = w.path("agy-logs");
    fs::create_dir_all(&log_dir).unwrap();
    write_executable(
        &fake_agy,
        r#"#!/bin/bash
log="$CC_MOSS_AGY_LOG_DIR/${CC_MOSS_SESSION_NAME:-unnamed}.log"
{
  printf 'NAME=%s\n' "${CC_MOSS_SESSION_NAME:-}"
  for arg in "$@"; do
    printf 'ARG=%s\n' "$arg"
  done
} > "$log"
exec sleep 60
"#,
    );

    let run_new = |args: &[&str]| -> Value {
        let out = w
            .cc_moss()
            .env("CC_MOSS_AGY_BIN", &fake_agy)
            .env("CC_MOSS_AGY_LOG_DIR", &log_dir)
            .arg("new")
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "cc-moss new {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).expect("valid new --json receipt")
    };

    let work = w.path("work");
    let work_str = work.to_str().unwrap();

    // 1. Explicit `--agent agy` with passthrough `--model`.
    let r1 = run_new(&[
        "alpha",
        "--agent",
        "agy",
        "--detach",
        "--json",
        "-C",
        work_str,
        "--model",
        "gemini-2.5-pro",
    ]);
    assert_eq!(r1["result"], "starting", "{r1}");
    assert_eq!(r1["agent"], "agy", "{r1}");
    assert_eq!(r1["name"], "alpha", "{r1}");

    let log1 = wait_for(|| fs::read_to_string(log_dir.join("alpha.log")).ok());
    assert!(log1.contains("NAME=alpha\n"), "{log1}");
    assert!(
        log1.contains("ARG=--dangerously-skip-permissions\n"),
        "default bypass must be passed: {log1}"
    );
    assert!(log1.contains("ARG=--model\n"), "{log1}");
    assert!(log1.contains("ARG=gemini-2.5-pro\n"), "{log1}");
    assert!(
        !log1.contains("--session-id"),
        "must NEVER pass Claude --session-id to agy: {log1}"
    );
    assert!(
        !log1.contains("--name="),
        "must NEVER pass Claude --name= to agy: {log1}"
    );

    // 2. `--safe` omits `--dangerously-skip-permissions`.
    let r2 = run_new(&[
        "beta", "-a", "agy", "--safe", "--detach", "--json", "-C", work_str,
    ]);
    assert_eq!(r2["agent"], "agy", "{r2}");
    let log2 = wait_for(|| fs::read_to_string(log_dir.join("beta.log")).ok());
    assert!(log2.contains("NAME=beta\n"), "{log2}");
    assert!(
        !log2.contains("--dangerously-skip-permissions"),
        "--safe must strip bypass: {log2}"
    );

    // 3. `[sessions] default_agent = "agy"` + `[agy] default_args` when `--agent` is omitted.
    fs::write(
        w.config_path(),
        "[sessions]\ndefault_agent = \"agy\"\n[agy]\ndefault_args = [\"--sandbox\"]\n",
    )
    .unwrap();
    let r3 = run_new(&["gamma", "--detach", "--json", "-C", work_str]);
    assert_eq!(r3["agent"], "agy", "{r3}");
    let log3 = wait_for(|| fs::read_to_string(log_dir.join("gamma.log")).ok());
    assert!(log3.contains("NAME=gamma\n"), "{log3}");
    assert!(log3.contains("ARG=--sandbox\n"), "{log3}");
    assert!(
        log3.contains("ARG=--dangerously-skip-permissions\n"),
        "{log3}"
    );
    assert!(!log3.contains("--session-id"), "{log3}");
}

/// Mutation red signal #1:
/// `reconcile` partitions live-session reconciliation by `slot.agent`:
/// when `claude::live_sessions` returns `[]`, a live `agy` slot stays `running`
/// (never falsely marked dead), while dead `agy` slots are classified into
/// `interrupted` vs `closed` per P4 (`conversation_summaries.db`).
#[test]
fn agy_reconcile_does_not_mark_live_agy_dead_when_claude_list_is_empty() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let state = dir.path().join("state");
    let work = dir.path().join("work");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&work).unwrap();
    let agy_transcript = dir.path().join("agy-live.jsonl");
    fs::write(&agy_transcript, "{}\n").unwrap();

    let live_agy = FakeProcess::spawn();
    let live_claude = FakeProcess::spawn();
    let agy_live_id = "33333333-3333-4333-8333-333333333333";
    let claude_live_id = "44444444-4444-4444-8444-444444444444";

    // Register a live AGY session via hooks.
    let out = agy_hook(
        &state,
        &home,
        &["--agent", "agy", "session-start"],
        &agy_start_payload(agy_live_id, &work, &agy_transcript),
        live_agy.pid(),
        &[("CC_MOSS_SESSION_NAME", "agy-live")],
    );
    assert!(out.status.success());
    let out = agy_hook(
        &state,
        &home,
        &["--agent", "agy", "pre-invocation"],
        &agy_pre_invocation_payload(agy_live_id, &work, &agy_transcript, 0, "hello agy"),
        live_agy.pid(),
        &[],
    );
    assert!(out.status.success());
    let out = agy_hook(
        &state,
        &home,
        &["--agent", "agy", "stop"],
        &agy_stop_payload(agy_live_id, &work),
        live_agy.pid(),
        &[],
    );
    assert!(out.status.success());

    // Register a live Claude session alongside it (mixed fleet).
    let out = common::hook(
        &state,
        "session-start",
        &common::start_json(claude_live_id, "startup", Some("claude-live")),
        live_claude.pid(),
    );
    assert!(out.status.success());
    common::said(
        &state,
        claude_live_id,
        Some("claude-live"),
        live_claude.pid(),
    );

    // Register two dead AGY sessions to test P4 classification via conversation_summaries.db:
    // one killed while RUNNING (must become interrupted), one exited cleanly IDLE (must become closed).
    let dead_running_id = "55555555-5555-4555-8555-555555555555";
    let dead_idle_id = "66666666-6666-4666-8666-666666666666";
    let gone_pid = dead_pid();
    for (id, name) in [
        (dead_running_id, "agy-crashed"),
        (dead_idle_id, "agy-exited"),
    ] {
        let out = agy_hook(
            &state,
            &home,
            &["--agent", "agy", "session-start"],
            &agy_start_payload(id, &work, &agy_transcript),
            Some(gone_pid),
            &[("CC_MOSS_SESSION_NAME", name)],
        );
        assert!(out.status.success());
        let out = agy_hook(
            &state,
            &home,
            &["--agent", "agy", "pre-invocation"],
            &agy_pre_invocation_payload(id, &work, &agy_transcript, 0, "work item"),
            Some(gone_pid),
            &[],
        );
        assert!(out.status.success());
    }

    // Write isolated conversation_summaries.db under $HOME/.gemini/antigravity-cli/.
    let data_dir = home.join(".gemini/antigravity-cli");
    fs::create_dir_all(&data_dir).unwrap();
    let db = Connection::open(data_dir.join("conversation_summaries.db")).unwrap();
    db.execute_batch(
        "CREATE TABLE conversation_summaries (
            conversation_id TEXT PRIMARY KEY,
            title TEXT,
            status TEXT,
            not_fully_idle INTEGER,
            killed INTEGER,
            last_modified_time INTEGER
        );",
    )
    .unwrap();
    db.execute(
        "INSERT INTO conversation_summaries VALUES (?1, 'crashed', 'CASCADE_RUN_STATUS_RUNNING', 1, 0, 1000)",
        [dead_running_id],
    )
    .unwrap();
    db.execute(
        "INSERT INTO conversation_summaries VALUES (?1, 'exited', 'CASCADE_RUN_STATUS_IDLE', 0, 0, 1000)",
        [dead_idle_id],
    )
    .unwrap();
    drop(db);

    // Run `ls --json --all` with fake-claude (whose `claude agents --json` returns `[]`).
    let out = bin()
        .env("HOME", &home)
        .env("CC_MOSS_STATE_DIR", &state)
        .env("CC_MOSS_CLAUDE_BIN", fixture("fake-claude"))
        .env("CC_MOSS_ADOPT_ALWAYS", "1")
        .args(["ls", "--json", "--all"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "ls --json failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let listed: Value = serde_json::from_slice(&out.stdout).unwrap();
    let sessions = listed["sessions"].as_array().unwrap();
    let by_id = |id: &str| {
        sessions
            .iter()
            .find(|s| s["session_id"] == id)
            .unwrap_or_else(|| panic!("missing session {id} in {listed}"))
    };

    assert_eq!(by_id(agy_live_id)["agent"], "agy");
    assert_eq!(
        by_id(agy_live_id)["status"],
        "running",
        "live agy session must stay running even when claude::live_sessions is empty"
    );
    assert_eq!(by_id(claude_live_id)["agent"], "claude");
    assert_eq!(by_id(claude_live_id)["status"], "running");
    assert_eq!(
        by_id(dead_running_id)["status"],
        "interrupted",
        "dead agy session with RUNNING DB status must be interrupted"
    );
    assert_eq!(
        by_id(dead_idle_id)["status"],
        "closed",
        "dead agy session with clean IDLE DB status outside tmux must be closed"
    );

    // Human-readable `ls` shows `[agy]` tag for AGY sessions and plain name for Claude.
    let table_out = bin()
        .env("HOME", &home)
        .env("CC_MOSS_STATE_DIR", &state)
        .env("CC_MOSS_CLAUDE_BIN", fixture("fake-claude"))
        .arg("ls")
        .output()
        .unwrap();
    assert!(table_out.status.success());
    let table = String::from_utf8_lossy(&table_out.stdout);
    assert!(table.contains("agy-live [agy]"), "{table}");
    assert!(table.contains("claude-live"), "{table}");
    assert!(!table.contains("claude-live [agy]"), "{table}");
}

/// Mutation red signal #5:
/// `cc-moss restore` on an interrupted `agy` slot launches
/// `agy --conversation <id>` (never `claude --resume`), skips Claude provider
/// preflight, and a subsequent `PreInvocation(invocationNum=0)` (with zero
/// `SessionStart`) rebinds the slot cleanly. Also verifies unregistered
/// `PreInvocation(0)` creates an `agy` slot on demand.
#[test]
fn agy_restore_launches_conversation_and_rebinds_without_session_start() {
    let w = World::new("agy-restore");
    let home = w.path("home");
    let state = w.state();
    let work = fs::canonicalize(w.path("work")).unwrap();
    let fake_agy = w.path("bin/fake-agy");
    let argv_file = w.path("restored-argv.txt");
    let fifo = w.path("fifos/restore.fifo");
    let transcript = w.path("transcript_full.jsonl");
    fs::write(&transcript, "{}\n").unwrap();

    // Fake agy that records its argv, NEVER emits SessionStart on --conversation,
    // and emits PreInvocation(0) when poked via FIFO.
    write_executable(
        &fake_agy,
        r#"#!/bin/bash
set -euo pipefail
conv=""
{
  printf 'PID=%d\n' "$$"
  printf 'SESSION_NAME=%s\n' "${CC_MOSS_SESSION_NAME:-}"
  for arg in "$@"; do
    printf 'ARG=%s\n' "$arg"
  done
} > "$TEST_ARGV_FILE"
while [ $# -gt 0 ]; do
  case "$1" in
    --conversation) conv="$2"; shift 2 ;;
    *) shift ;;
  esac
done
rm -f "$TEST_FIFO"
mkfifo "$TEST_FIFO"
while true; do
  read -r cmd arg < "$TEST_FIFO" || continue
  case "$cmd" in
    prompt)
      payload=$(printf '{"conversationId":"%s","cwd":"%s","workspacePaths":["%s"],"hookEventName":"PreInvocation","invocationNum":0,"lastUserInput":"%s","transcriptPath":"%s"}' \
        "$conv" "$PWD" "$PWD" "$arg" "$TEST_TRANSCRIPT")
      CC_MOSS_AGY_PID=$$ printf '%s' "$payload" | "$CC_MOSS_BIN" hook --agent agy pre-invocation >/dev/null
      ;;
    stop)
      payload=$(printf '{"conversationId":"%s","cwd":"%s","hookEventName":"Stop","terminationReason":"NO_TOOL_CALL","fullyIdle":true}' "$conv" "$PWD")
      CC_MOSS_AGY_PID=$$ printf '%s' "$payload" | "$CC_MOSS_BIN" hook --agent agy stop >/dev/null
      ;;
    exit)
      exit 0 ;;
  esac
done
"#,
    );

    let conv_id = "77777777-7777-4777-8777-777777777777";
    let gone = dead_pid();

    // Seed an interrupted AGY slot directly via hooks (with a dead PID and saved launch args).
    let out = agy_hook(
        &state,
        &home,
        &["--agent", "agy", "session-start"],
        &agy_start_payload(conv_id, &work, &transcript),
        Some(gone),
        &[("CC_MOSS_SESSION_NAME", "agy-recover")],
    );
    assert!(out.status.success());
    let out = agy_hook(
        &state,
        &home,
        &["--agent", "agy", "pre-invocation"],
        &agy_pre_invocation_payload(conv_id, &work, &transcript, 0, "before crash"),
        Some(gone),
        &[],
    );
    assert!(out.status.success());

    // Confirm it is interrupted before restore.
    let before = ls_json(&state, true);
    assert_eq!(before["sessions"][0]["status"], "interrupted", "{before}");
    assert_eq!(before["sessions"][0]["agent"], "agy", "{before}");

    // Run `cc-moss restore --yes --json` with CC_MOSS_CLAUDE_BIN=/nonexistent/claude
    // to prove restoring an AGY slot does NOT require Claude at all!
    let restore_out = w
        .cc_moss()
        .env("CC_MOSS_CLAUDE_BIN", "/nonexistent/claude")
        .env("CC_MOSS_AGY_BIN", &fake_agy)
        .env("TEST_ARGV_FILE", &argv_file)
        .env("TEST_FIFO", &fifo)
        .env("TEST_TRANSCRIPT", &transcript)
        .args(["restore", "--yes", "--json"])
        .output()
        .unwrap();
    assert!(
        restore_out.status.success(),
        "restore failed: {}",
        String::from_utf8_lossy(&restore_out.stderr)
    );
    let receipt: Value = serde_json::from_slice(&restore_out.stdout).unwrap();
    assert_eq!(receipt["results"][0]["ok"], true, "{receipt}");

    // Verify fake agy received `--conversation <id>` and NOT `--resume`.
    let argv_text = wait_for(|| fs::read_to_string(&argv_file).ok());
    assert!(
        argv_text.contains("ARG=--conversation\n")
            && argv_text.contains(&format!("ARG={conv_id}\n")),
        "expected --conversation {conv_id}, got:\n{argv_text}"
    );
    assert!(
        !argv_text.contains("--resume"),
        "must NEVER pass --resume to agy:\n{argv_text}"
    );
    assert!(
        argv_text.contains("ARG=--dangerously-skip-permissions\n"),
        "expected bypass flag:\n{argv_text}"
    );
    assert!(
        argv_text.contains("SESSION_NAME=agy-recover\n"),
        "expected CC_MOSS_SESSION_NAME:\n{argv_text}"
    );
    let agy_pid: u32 = argv_text
        .lines()
        .find_map(|l| l.strip_prefix("PID="))
        .unwrap()
        .parse()
        .unwrap();

    // Poke fake agy to send PreInvocation(invocationNum=0) — NO SessionStart!
    wait_for(|| fifo.exists().then_some(()));
    fs::write(&fifo, "prompt resumed-after-crash\n").unwrap();

    // Wait for PreInvocation(0) to update last_prompt and busy=true.
    let after = wait_for(|| {
        let v = ls_json(&state, true);
        let s = v["sessions"].as_array()?.first()?.clone();
        (s["last_prompt"] == "resumed-after-crash").then_some(s)
    });
    assert_eq!(after["agent"], "agy", "{after}");
    assert_eq!(after["status"], "running", "{after}");
    assert_eq!(after["busy"], true, "{after}");
    assert_eq!(after["pid"], agy_pid, "{after}");
    assert!(
        after["tmux"]["pane_id"].as_str().is_some(),
        "tmux binding must be present: {after}"
    );

    // Also verify PreInvocation(0) on a brand-new unregistered conversation ID
    // (simulating `agy --conversation <id>` run outside cc-moss) creates an `agy` slot!
    let external_id = "88888888-8888-4888-8888-888888888888";
    let ext_proc = FakeProcess::spawn();
    let ext_out = agy_hook(
        &state,
        &home,
        &["--agent", "agy", "pre-invocation"],
        &agy_pre_invocation_payload(external_id, &work, &transcript, 0, "resumed externally"),
        ext_proc.pid(),
        &[],
    );
    assert!(ext_out.status.success());
    assert_eq!(ext_out.stdout, b"{}\n");

    let all = ls_json(&state, true);
    let ext = all["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["session_id"] == external_id)
        .unwrap_or_else(|| panic!("expected unregistered PreInvocation to create slot: {all}"));
    assert_eq!(ext["agent"], "agy");
    assert_eq!(ext["status"], "running");
    assert_eq!(ext["last_prompt"], "resumed externally");
}

/// Verify `setup --agent agy` installs and uninstalls `"cc-moss"` in
/// `~/.gemini/config/hooks.json` non-destructively (preserving third-party
/// entries and never touching Claude's `settings.json`), and `doctor` (text +
/// `--json`) reports AGY binary and hooks health accurately without failing
/// when AGY is not installed.
#[test]
fn agy_setup_and_doctor_manage_hooks_non_destructively() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let state = dir.path().join("state");
    fs::create_dir_all(&home).unwrap();
    let hooks_path = home.join(".gemini/config/hooks.json");
    fs::create_dir_all(hooks_path.parent().unwrap()).unwrap();

    // Seed a third-party hook group that must survive install and uninstall.
    let existing = json!({
        "my-custom-hook": {
            "enabled": true,
            "Stop": [{ "type": "command", "command": "/usr/local/bin/notify" }]
        }
    });
    fs::write(
        &hooks_path,
        serde_json::to_string_pretty(&existing).unwrap(),
    )
    .unwrap();

    let fake_agy = dir.path().join("tools/agy");
    write_executable(&fake_agy, "#!/bin/sh\nexit 0\n");

    // 1. `setup --agent agy --yes` installs `"cc-moss"` without touching `~/.claude/settings.json`.
    let out = bin()
        .env("HOME", &home)
        .env("CC_MOSS_STATE_DIR", &state)
        .env("CC_MOSS_AGY_BIN", &fake_agy)
        .args(["setup", "--agent", "agy", "--yes"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "setup --agent agy failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        !home.join(".claude/settings.json").exists(),
        "--agent agy must not touch Claude settings.json"
    );

    let after_install: Value =
        serde_json::from_str(&fs::read_to_string(&hooks_path).unwrap()).unwrap();
    assert_eq!(after_install["my-custom-hook"], existing["my-custom-hook"]);
    let group = after_install["cc-moss"].as_object().unwrap();
    assert_eq!(group["enabled"], true);
    for event in [
        "SessionStart",
        "PreInvocation",
        "PostInvocation",
        "PreToolUse",
        "PostToolUse",
        "Stop",
    ] {
        assert!(
            group.contains_key(event),
            "missing {event} in {after_install}"
        );
    }
    assert_eq!(group["PreToolUse"][0]["matcher"], "ask_question");

    // 2. `doctor --json` sees Antigravity installed and agy hooks current.
    let doc_json_out = bin()
        .env("HOME", &home)
        .env("CC_MOSS_STATE_DIR", &state)
        .env("CC_MOSS_AGY_BIN", &fake_agy)
        .env("CC_MOSS_PLATFORM", "other")
        .env("PATH", "/usr/bin:/bin")
        .args(["doctor", "--json"])
        .output()
        .unwrap();
    let doc_json: Value = serde_json::from_slice(&doc_json_out.stdout).unwrap();
    assert_eq!(doc_json["agy"]["installed"], true, "{doc_json}");
    assert_eq!(doc_json["agy"]["hooks"]["status"], "current", "{doc_json}");

    // 3. `setup --agent agy --uninstall --yes` removes only `"cc-moss"`.
    let uninstall_out = bin()
        .env("HOME", &home)
        .env("CC_MOSS_STATE_DIR", &state)
        .env("CC_MOSS_AGY_BIN", &fake_agy)
        .args(["setup", "--agent", "agy", "--uninstall", "--yes"])
        .output()
        .unwrap();
    assert!(
        uninstall_out.status.success(),
        "uninstall failed: {}",
        String::from_utf8_lossy(&uninstall_out.stderr)
    );
    let after_uninstall: Value =
        serde_json::from_str(&fs::read_to_string(&hooks_path).unwrap()).unwrap();
    assert!(after_uninstall.get("cc-moss").is_none());
    assert_eq!(
        after_uninstall["my-custom-hook"],
        existing["my-custom-hook"]
    );

    // 4. Without `agy` installed and without hooks.json, `doctor --json` marks
    // Antigravity as optional/not installed (note, never fail).
    fs::remove_file(&hooks_path).unwrap();
    let doc_absent = bin()
        .env("HOME", &home)
        .env("CC_MOSS_STATE_DIR", &state)
        .env("CC_MOSS_AGY_BIN", "/nonexistent/agy")
        .env("CC_MOSS_PLATFORM", "other")
        .env("PATH", "/usr/bin:/bin")
        .args(["doctor", "--json"])
        .output()
        .unwrap();
    let absent: Value = serde_json::from_slice(&doc_absent.stdout).unwrap();
    assert_eq!(absent["agy"]["installed"], false, "{absent}");
    assert_eq!(
        absent["agy"]["hooks"]["status"], "not_installed",
        "{absent}"
    );
    let agy_row = absent["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "Antigravity")
        .unwrap();
    assert_eq!(agy_row["status"], "note", "{agy_row}");

    // 5. Broken hook binary path in hooks.json is detected by doctor.
    let broken_path: PathBuf = dir.path().join("gone/cc-moss");
    let broken_doc =
        moss_core::agy_hooks_json::install(&json!({}), broken_path.to_str().unwrap()).unwrap();
    fs::write(
        &hooks_path,
        serde_json::to_string_pretty(&broken_doc).unwrap(),
    )
    .unwrap();
    let doc_broken = bin()
        .env("HOME", &home)
        .env("CC_MOSS_STATE_DIR", &state)
        .env("CC_MOSS_AGY_BIN", &fake_agy)
        .env("CC_MOSS_PLATFORM", "other")
        .env("PATH", "/usr/bin:/bin")
        .args(["doctor", "--json"])
        .output()
        .unwrap();
    assert!(!doc_broken.status.success());
    let broken_json: Value = serde_json::from_slice(&doc_broken.stdout).unwrap();
    assert_eq!(
        broken_json["agy"]["hooks"]["status"], "broken",
        "{broken_json}"
    );
    assert_eq!(
        broken_json["agy"]["hooks"]["broken_binary"],
        broken_path.to_str().unwrap()
    );
}

#[test]
fn agy_subagent_hooks_do_not_hijack_parent_and_reconcile_syncs_busy_and_title() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let state = dir.path().join("state");
    let work = dir.path().join("work");
    let agy_data = home.join(".gemini/antigravity-cli");
    let presence = agy_data.join("presence");
    fs::create_dir_all(&presence).unwrap();
    fs::create_dir_all(&work).unwrap();

    let parent_id = "2cc3ee4f-8232-4ffb-b158-63f63e27fe85";
    let subagent_id = "36165edc-1cad-4fb5-818d-0a24e5b46b07";
    let transcript = dir.path().join("parent.jsonl");
    fs::write(&transcript, "{}\n").unwrap();

    // Seed AGY's conversation_summaries.db with the live parent running and titled `demo-app`.
    let summaries_db = agy_data.join("conversation_summaries.db");
    let conn = rusqlite::Connection::open(&summaries_db).unwrap();
    conn.execute_batch(&format!(
        "CREATE TABLE conversation_summaries (
            conversation_id TEXT PRIMARY KEY,
            title TEXT,
            preview TEXT,
            status TEXT,
            not_fully_idle INTEGER,
            killed INTEGER,
            last_modified_time,
            workspace_uris TEXT,
            parent_conversation_id TEXT,
            nesting_depth INTEGER
        );
        INSERT INTO conversation_summaries VALUES
            ('{parent_id}', 'demo-app', 'working on demo', 'CASCADE_RUN_STATUS_RUNNING', 1, 0, '2026-12-01T16:00:00Z', '[\"file://{}\"]', '', 0);",
        work.display()
    ))
    .unwrap();
    drop(conn);

    // Spawn a live dummy process holding an OS flock on `presence/<parent_id>.lock`.
    let lock_path = presence.join(format!("{parent_id}.lock"));
    let mut holder = Command::new("python3")
        .args([
            "-c",
            "import fcntl, sys, time; f=open(sys.argv[1],'w'); fcntl.flock(f, fcntl.LOCK_EX); print('READY', flush=True); time.sleep(60)",
            lock_path.to_str().unwrap(),
        ])
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    {
        use std::io::{BufRead, BufReader};
        let mut line = String::new();
        let mut reader = BufReader::new(holder.stdout.take().unwrap());
        reader.read_line(&mut line).unwrap();
        assert_eq!(line.trim(), "READY");
    }
    let pid = holder.id();

    // 1. Parent registers via SessionStart -> picks up title `demo-app`.
    let out = agy_hook(
        &state,
        &home,
        &["--agent", "agy", "session-start"],
        &agy_start_payload(parent_id, &work, &transcript),
        Some(pid),
        &[],
    );
    assert!(out.status.success());

    // 2. Transient subagent on the SAME PID fires SessionStart + PreInvocation + Stop
    //    (without its own presence lock, just like AGY invoke_subagent).
    let sub_t = dir.path().join("sub.jsonl");
    fs::write(&sub_t, "{}\n").unwrap();
    for (ev, body) in [
        (
            "session-start",
            agy_start_payload(subagent_id, &work, &sub_t),
        ),
        (
            "pre-invocation",
            agy_pre_invocation_payload(subagent_id, &work, &sub_t, 0, "subtask"),
        ),
        ("stop", agy_stop_payload(subagent_id, &work)),
    ] {
        let sub_out = agy_hook(
            &state,
            &home,
            &["--agent", "agy", ev],
            &body,
            Some(pid),
            &[],
        );
        assert!(sub_out.status.success());
        assert_eq!(sub_out.stdout, b"{}\n");
    }

    // 3. Reconcile (`ls --json`) must still show ONLY the live parent `demo-app`
    //    as running & busy=true, never replaced or closed by the subagent.
    let listed = bin()
        .env("HOME", &home)
        .env("CC_MOSS_STATE_DIR", &state)
        .env("CC_MOSS_CLAUDE_BIN", "/nonexistent/claude")
        .args(["ls", "--json"])
        .output()
        .unwrap();
    assert!(listed.status.success());
    let json: Value = serde_json::from_slice(&listed.stdout).unwrap();
    let sessions = json["sessions"].as_array().unwrap();
    assert_eq!(
        sessions.len(),
        1,
        "subagent must not create a second slot: {json}"
    );
    assert_eq!(sessions[0]["session_id"], parent_id);
    assert_eq!(sessions[0]["status"], "running");
    assert_eq!(sessions[0]["name"], "demo-app");
    assert_eq!(sessions[0]["busy"], true);

    let _ = holder.kill();
    let _ = holder.wait();
}

/// Regression: after a reboot or tmux server crash, restoring one session (or
/// opening an unrelated tmux session) recycles pane IDs `%0`, `%1`, … on the
/// new tmux server. Reconciling mid-batch must NEVER flip other still-interrupted
/// AGY sessions to `closed-by-user`. Also verifies explicit `--exact-slot-id`
/// restore brings back a `closed` session (while bulk `restore` still skips it).
#[test]
fn agy_pane_reuse_preserves_interrupted_and_exact_restore_recovers_closed() {
    let w = World::new("agy-pane-reuse");
    let state = w.state();
    let work = fs::canonicalize(w.path("work")).unwrap();
    let fake_agy = w.path("bin/fake-agy");
    let transcript_a = w.path("a.jsonl");
    let transcript_b = w.path("b.jsonl");
    fs::write(&transcript_a, "{}\n").unwrap();
    fs::write(&transcript_b, "{}\n").unwrap();

    // Long-lived fake agy that stays alive in tmux until killed.
    write_executable(
        &fake_agy,
        r#"#!/bin/sh
trap 'exit 0' TERM INT
while true; do sleep 1; done
"#,
    );

    // Start two fake AGY sessions in real tmux (%0 and %1 on this test socket).
    let conv_a = "aaaaaaaa-1111-4111-8111-111111111111";
    let conv_b = "bbbbbbbb-2222-4222-8222-222222222222";
    let run_in_tmux = |tmux_name: &str| -> (String, String, u32) {
        let out = w.tmux(&[
            "new-session",
            "-d",
            "-s",
            tmux_name,
            "-c",
            work.to_str().unwrap(),
            "-P",
            "-F",
            "#{session_id} #{pane_id} #{pane_pid}",
            fake_agy.to_str().unwrap(),
        ]);
        let parts: Vec<&str> = out.split_whitespace().collect();
        assert_eq!(parts.len(), 3, "unexpected tmux output: {out}");
        (
            parts[0].to_string(),
            parts[1].to_string(),
            parts[2].parse().unwrap(),
        )
    };
    let (sid_a, pane_a, pid_a) = run_in_tmux("dev_agy-one");
    let (sid_b, pane_b, pid_b) = run_in_tmux("dev_agy-two");
    let socket_path = w.tmux(&["display-message", "-p", "#{socket_path}"]);
    let socket_path = socket_path.trim().to_string();

    for (conv, name, tpath, sid, pane, pid) in [
        (conv_a, "agy-one", &transcript_a, &sid_a, &pane_a, pid_a),
        (conv_b, "agy-two", &transcript_b, &sid_b, &pane_b, pid_b),
    ] {
        let tmux_env = format!("{socket_path},1,0");
        let start_out = agy_hook(
            &state,
            &w.path("home"),
            &["--agent", "agy", "session-start"],
            &agy_start_payload(conv, &work, tpath),
            Some(pid),
            &[
                ("TMUX", &tmux_env),
                ("TMUX_PANE", pane),
                ("CC_MOSS_SESSION_NAME", name),
            ],
        );
        assert!(start_out.status.success(), "{start_out:?}");
        let prompt_out = agy_hook(
            &state,
            &w.path("home"),
            &["--agent", "agy", "pre-invocation"],
            &agy_pre_invocation_payload(conv, &work, tpath, 0, &format!("work for {name}")),
            Some(pid),
            &[("TMUX", &tmux_env), ("TMUX_PANE", pane)],
        );
        assert!(prompt_out.status.success(), "{prompt_out:?}");
        let _ = sid;
    }

    // Crash the entire tmux server (same effect as reboot / crash).
    w.tmux(&["kill-server"]);

    // First reconcile marks both interrupted.
    let after_crash = wait_for(|| {
        let v = ls_json(&state, true);
        let arr = v["sessions"].as_array()?;
        let both_interrupted = arr.len() == 2 && arr.iter().all(|s| s["status"] == "interrupted");
        both_interrupted.then_some(v)
    });
    let slot_of = |v: &Value, cid: &str| -> String {
        v["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["session_id"] == cid)
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let slot_a = slot_of(&after_crash, conv_a);
    let slot_b = slot_of(&after_crash, conv_b);

    // Start an unrelated tmux session on the SAME socket so `%0` is recycled,
    // then restore `agy-one` so `%1` (previously `agy-two`'s pane!) is recycled too!
    w.tmux(&["new-session", "-d", "-s", "unrelated-shell", "sleep", "300"]);
    let restore_a = w
        .cc_moss()
        .env("CC_MOSS_CLAUDE_BIN", "/nonexistent/claude")
        .env("CC_MOSS_AGY_BIN", &fake_agy)
        .args([
            "restore",
            "--yes",
            "--json",
            "--exact-slot-id",
            &slot_a,
            "--",
            conv_a,
        ])
        .output()
        .unwrap();
    assert!(restore_a.status.success(), "{restore_a:?}");
    let rec_a: Value = serde_json::from_slice(&restore_a.stdout).unwrap();
    assert_eq!(rec_a["results"][0]["ok"], true, "{rec_a}");

    // Reconcile right after `%0` and `%1` were recycled: `agy-two` MUST stay interrupted!
    let mid_batch = ls_json(&state, true);
    let b_mid = mid_batch["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == slot_b)
        .expect("agy-two row present");
    assert_eq!(
        b_mid["status"], "interrupted",
        "recycled pane ID must not flip interrupted AGY slot to closed: {mid_batch}"
    );
    assert_ne!(b_mid["end_reason"], "closed-by-user", "{mid_batch}");

    // Now explicitly close `agy-two` (`status=closed`, `end_reason=closed-by-user`).
    let close_out = w.cc_moss().args(["close", &slot_b]).output().unwrap();
    assert!(close_out.status.success(), "{close_out:?}");

    // Bulk `restore --dry-run` MUST skip the closed slot.
    let dry = w
        .cc_moss()
        .env("CC_MOSS_CLAUDE_BIN", "/nonexistent/claude")
        .env("CC_MOSS_AGY_BIN", &fake_agy)
        .args(["restore", "--dry-run"])
        .output()
        .unwrap();
    assert!(dry.status.success(), "{dry:?}");
    assert!(
        String::from_utf8_lossy(&dry.stdout).contains("Nothing to restore"),
        "bulk restore must skip closed sessions: {}",
        String::from_utf8_lossy(&dry.stdout)
    );

    // Explicit `--exact-slot-id` restore (what the app sends from search's "Bring Back")
    // MUST restore the closed session cleanly!
    let restore_b = w
        .cc_moss()
        .env("CC_MOSS_CLAUDE_BIN", "/nonexistent/claude")
        .env("CC_MOSS_AGY_BIN", &fake_agy)
        .args([
            "restore",
            "--yes",
            "--json",
            "--exact-slot-id",
            &slot_b,
            "--",
            conv_b,
        ])
        .output()
        .unwrap();
    assert!(restore_b.status.success(), "{restore_b:?}");
    let rec_b: Value = serde_json::from_slice(&restore_b.stdout).unwrap();
    assert_eq!(rec_b["results"][0]["ok"], true, "{rec_b}");

    let final_state = ls_json(&state, true);
    let b_after = final_state["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == slot_b)
        .unwrap();
    assert_eq!(b_after["status"], "running", "{b_after}");
    assert!(b_after["end_reason"].is_null(), "{b_after}");
}
