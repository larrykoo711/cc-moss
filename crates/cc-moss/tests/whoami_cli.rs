//! Isolated end-to-end tests for dual-agent slot environment injection
//! (`CC_MOSS_SLOT_ID`, `CC_MOSS_SESSION_ID`, `CC_MOSS_SESSION_NAME`),
//! subshell slot-hijack prevention, and `cc-moss whoami [--json]`.

mod common;

use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use common::{bin, ls_json, wait_for, FakeProcess, World};
use serde_json::Value;

fn write_executable(path: &Path, script: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, script).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn hook_with_env(
    state: &Path,
    event: &str,
    stdin: &str,
    pid: Option<u32>,
    extra_env: &[(&str, &str)],
) -> Output {
    let mut cmd = bin();
    cmd.env("CC_MOSS_STATE_DIR", state)
        .args(["hook", event])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(pid) = pid {
        cmd.env("CLAUDE_PID", pid.to_string());
    }
    for (k, v) in extra_env {
        cmd.env(k, v);
    }
    let mut child = cmd.spawn().expect("spawn cc-moss hook");
    match child.stdin.take().unwrap().write_all(stdin.as_bytes()) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => {}
        Err(e) => panic!("write hook stdin: {e}"),
    }
    child.wait_with_output().unwrap()
}

fn parse_kv_file(path: &Path) -> std::collections::HashMap<String, String> {
    let text = fs::read_to_string(path).unwrap();
    text.lines()
        .filter_map(|line| {
            let (k, v) = line.split_once('=')?;
            Some((k.to_string(), v.to_string()))
        })
        .collect()
}

fn is_canonical_ulid(s: &str) -> bool {
    let bytes = s.as_bytes();
    bytes.len() == 26
        && matches!(bytes[0], b'0'..=b'7')
        && bytes
            .iter()
            .all(|b| matches!(b, b'0'..=b'9' | b'A'..=b'H' | b'J'..=b'K' | b'M'..=b'N' | b'P'..=b'T' | b'V'..=b'Z'))
}

#[test]
fn new_restore_restart_inject_dual_agent_env_and_claude_adopts_slot_id() {
    let mut w = World::new("whoami-dual-env");
    let log_dir = w.path("env-logs");
    fs::create_dir_all(&log_dir).unwrap();

    // Fake Claude that dumps CC_MOSS_* env on each launch (new / restart / restore),
    // emits SessionStart + UserPromptSubmit + Stop, creates a transcript, and stays alive.
    let claude_script = w.path("bin/fake-claude-env");
    write_executable(
        &claude_script,
        r#"#!/bin/bash
[ "$1" = agents ] && { echo '[]'; exit 0; }
name="" sid="" source=startup
while [ $# -gt 0 ]; do
  case "$1" in
    --name=*) name="${1#--name=}"; shift ;;
    --session-id) sid="$2"; shift 2 ;;
    --resume) sid="$2"; source=resume; shift 2 ;;
    *) shift ;;
  esac
done
export CLAUDE_PID=$$ CLAUDE_CODE_SESSION_ATTENDED=1 CLAUDE_CODE_ENTRYPOINT=cli
transcript="$CC_MOSS_FAKE_DIR/$sid.jsonl"
printf '{"session_id":"%s","cwd":"%s","source":"%s","session_title":"%s","transcript_path":"%s"}' \
  "$sid" "$PWD" "$source" "$name" "$transcript" | "$CC_MOSS_BIN" hook session-start >/dev/null
if [ "$source" = startup ]; then
  printf '{"session_id":"%s","session_title":"%s","prompt":"initial work"}' "$sid" "$name" \
    | "$CC_MOSS_BIN" hook user-prompt-submit >/dev/null
  echo '{}' >> "$transcript"
  printf '{"session_id":"%s","hook_event_name":"Stop"}' "$sid" \
    | "$CC_MOSS_BIN" hook stop >/dev/null
fi
seq=1
while [ -e "$CC_MOSS_ENV_LOG_DIR/claude-${source}-${seq}.env" ]; do
  seq=$((seq + 1))
done
{
  printf 'SLOT_ID=%s\n' "$CC_MOSS_SLOT_ID"
  printf 'SESSION_ID=%s\n' "$CC_MOSS_SESSION_ID"
  printf 'SESSION_NAME=%s\n' "$CC_MOSS_SESSION_NAME"
  printf 'SOURCE=%s\n' "$source"
  printf 'SID=%s\n' "$sid"
} > "$CC_MOSS_ENV_LOG_DIR/claude-${source}-${seq}.env.tmp"
mv "$CC_MOSS_ENV_LOG_DIR/claude-${source}-${seq}.env.tmp" "$CC_MOSS_ENV_LOG_DIR/claude-${source}-${seq}.env"
trap 'exit 0' TERM INT
while true; do sleep 1; done
"#,
    );
    w.claude = claude_script.clone();

    // Fake AGY that records CC_MOSS_* env + argv, emits AGY hooks with its own conv UUID on new
    // or the `--conversation <id>` argument on restart/restore, and stays alive.
    let agy_script = w.path("bin/fake-agy-env");
    write_executable(
        &agy_script,
        r#"#!/bin/bash
conv="" mode=new
args_joined="$*"
while [ $# -gt 0 ]; do
  case "$1" in
    --conversation) conv="$2"; mode=resume; shift 2 ;;
    *) shift ;;
  esac
done
if [ -z "$conv" ]; then
  conv="aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa"
fi
export CC_MOSS_AGY_PID=$$
transcript="$CC_MOSS_FAKE_DIR/agy-$conv.jsonl"
echo '{}' >> "$transcript"
if [ "$mode" = new ]; then
  printf '{"conversationId":"%s","cwd":"%s","workspacePaths":["%s"],"hookEventName":"SessionStart","lastUserInput":"hi","transcriptPath":"%s"}' \
    "$conv" "$PWD" "$PWD" "$transcript" | "$CC_MOSS_BIN" hook --agent agy session-start >/dev/null
  printf '{"conversationId":"%s","cwd":"%s","workspacePaths":["%s"],"hookEventName":"PreInvocation","invocationNum":0,"lastUserInput":"work","transcriptPath":"%s"}' \
    "$conv" "$PWD" "$PWD" "$transcript" | "$CC_MOSS_BIN" hook --agent agy pre-invocation >/dev/null
  printf '{"conversationId":"%s","cwd":"%s","hookEventName":"Stop","terminationReason":"NO_TOOL_CALL","fullyIdle":true}' \
    "$conv" "$PWD" | "$CC_MOSS_BIN" hook --agent agy stop >/dev/null
else
  printf '{"conversationId":"%s","cwd":"%s","workspacePaths":["%s"],"hookEventName":"PreInvocation","invocationNum":0,"lastUserInput":"resumed","transcriptPath":"%s"}' \
    "$conv" "$PWD" "$PWD" "$transcript" | "$CC_MOSS_BIN" hook --agent agy pre-invocation >/dev/null
  printf '{"conversationId":"%s","cwd":"%s","hookEventName":"Stop","terminationReason":"NO_TOOL_CALL","fullyIdle":true}' \
    "$conv" "$PWD" | "$CC_MOSS_BIN" hook --agent agy stop >/dev/null
fi
seq=1
while [ -e "$CC_MOSS_ENV_LOG_DIR/agy-${mode}-${seq}.env" ]; do
  seq=$((seq + 1))
done
{
  printf 'SLOT_ID=%s\n' "$CC_MOSS_SLOT_ID"
  printf 'SESSION_ID=%s\n' "$CC_MOSS_SESSION_ID"
  printf 'SESSION_NAME=%s\n' "$CC_MOSS_SESSION_NAME"
  printf 'MODE=%s\n' "$mode"
  printf 'CONV=%s\n' "$conv"
  printf 'ARGS=%s\n' "$args_joined"
} > "$CC_MOSS_ENV_LOG_DIR/agy-${mode}-${seq}.env.tmp"
mv "$CC_MOSS_ENV_LOG_DIR/agy-${mode}-${seq}.env.tmp" "$CC_MOSS_ENV_LOG_DIR/agy-${mode}-${seq}.env"
trap 'exit 0' TERM INT
while true; do sleep 1; done
"#,
    );

    let work = w.path("work");

    // 1. Claude `new --detach --json`: receipt keeps `"slot_id": null`, env receives all 3 vars,
    //    and registry adopts the exact pre-generated ULID `CC_MOSS_SLOT_ID`.
    let out_c = w
        .cc_moss()
        .env("CC_MOSS_ENV_LOG_DIR", &log_dir)
        .args(["new", "claude-worker", "--detach", "--json", "-C"])
        .arg(&work)
        .output()
        .unwrap();
    assert!(out_c.status.success(), "{out_c:?}");
    let receipt_c: Value = serde_json::from_slice(&out_c.stdout).unwrap();
    assert!(
        receipt_c["slot_id"].is_null(),
        "new --json must keep slot_id null: {receipt_c}"
    );
    let claude_sid = receipt_c["session_id"].as_str().unwrap().to_string();

    let c_new_log = log_dir.join("claude-startup-1.env");
    wait_for(|| c_new_log.exists().then_some(()));
    let c_new_kv = parse_kv_file(&c_new_log);
    let injected_claude_slot = c_new_kv["SLOT_ID"].clone();
    assert!(
        is_canonical_ulid(&injected_claude_slot),
        "invalid pre-generated ULID: {c_new_kv:?}"
    );
    assert_eq!(c_new_kv["SESSION_ID"], claude_sid);
    assert_eq!(c_new_kv["SESSION_NAME"], "claude-worker");

    let recorded_claude_slot = wait_for(|| {
        ls_json(&w.state(), true)["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| {
                s["name"] == "claude-worker" && s["status"] == "running" && s["busy"] == false
            })
            .map(|s| s["id"].as_str().unwrap().to_string())
    });
    assert_eq!(
        recorded_claude_slot, injected_claude_slot,
        "Claude SessionStart must adopt injected CC_MOSS_SLOT_ID"
    );

    // 2. Claude `restart`: restarted process receives the exact same 3 env vars.
    let out_c_restart = w
        .cc_moss()
        .env("CC_MOSS_ENV_LOG_DIR", &log_dir)
        .args(["restart", "claude-worker", "--now", "--yes", "--json"])
        .output()
        .unwrap();
    assert!(out_c_restart.status.success(), "{out_c_restart:?}");
    let c_restart_json: Value = serde_json::from_slice(&out_c_restart.stdout).unwrap();
    assert!(
        matches!(
            c_restart_json["results"][0]["result"].as_str(),
            Some("restarted" | "starting")
        ),
        "claude restart failed: {c_restart_json}"
    );
    let c_restart_log = log_dir.join("claude-resume-1.env");
    wait_for(|| c_restart_log.exists().then_some(()));
    let c_restart_kv = parse_kv_file(&c_restart_log);
    assert_eq!(c_restart_kv["SLOT_ID"], injected_claude_slot);
    assert_eq!(c_restart_kv["SESSION_ID"], claude_sid);
    assert_eq!(c_restart_kv["SESSION_NAME"], "claude-worker");

    // 3. Claude `restore`: kill tmux session to simulate crash, then restore.
    let c_tmux = receipt_c["tmux"]["session_id"].as_str().unwrap();
    let _ = w.tmux(&["kill-session", "-t", c_tmux]);
    wait_for(|| {
        ls_json(&w.state(), true)["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["id"] == injected_claude_slot && s["status"] == "interrupted")
            .map(|_| ())
    });
    let out_c_restore = w
        .cc_moss()
        .env("CC_MOSS_ENV_LOG_DIR", &log_dir)
        .args(["restore", "--yes", "--json", "claude-worker"])
        .output()
        .unwrap();
    assert!(out_c_restore.status.success(), "{out_c_restore:?}");
    let c_restore_json: Value = serde_json::from_slice(&out_c_restore.stdout).unwrap();
    assert_eq!(
        c_restore_json["results"][0]["ok"], true,
        "claude restore failed: {c_restore_json}"
    );
    let c_restore_log = log_dir.join("claude-resume-2.env");
    wait_for(|| c_restore_log.exists().then_some(()));
    let c_restore_kv = parse_kv_file(&c_restore_log);
    assert_eq!(c_restore_kv["SLOT_ID"], injected_claude_slot);
    assert_eq!(c_restore_kv["SESSION_ID"], claude_sid);
    assert_eq!(c_restore_kv["SESSION_NAME"], "claude-worker");

    // 4. AGY `new --agent agy --detach --json`: receives all 3 env vars without --session-id/--name=.
    let out_a = w
        .cc_moss()
        .env("CC_MOSS_ENV_LOG_DIR", &log_dir)
        .env("CC_MOSS_AGY_BIN", &agy_script)
        .args([
            "new",
            "agy-worker",
            "--agent",
            "agy",
            "--detach",
            "--json",
            "-C",
        ])
        .arg(&work)
        .output()
        .unwrap();
    assert!(out_a.status.success(), "{out_a:?}");
    let receipt_a: Value = serde_json::from_slice(&out_a.stdout).unwrap();
    assert!(receipt_a["slot_id"].is_null());
    let a_new_log = log_dir.join("agy-new-1.env");
    wait_for(|| a_new_log.exists().then_some(()));
    let a_new_kv = parse_kv_file(&a_new_log);
    assert!(is_canonical_ulid(&a_new_kv["SLOT_ID"]), "{a_new_kv:?}");
    assert_eq!(
        a_new_kv["SESSION_ID"],
        receipt_a["session_id"].as_str().unwrap()
    );
    assert_eq!(a_new_kv["SESSION_NAME"], "agy-worker");
    assert!(!a_new_kv["ARGS"].contains("--session-id"), "{a_new_kv:?}");
    assert!(!a_new_kv["ARGS"].contains("--name="), "{a_new_kv:?}");

    // AGY chose its own conversation_id (`aaaaaaaa-...`), so registry safely generates a real slot_id.
    let (agy_slot_id, agy_conv_id) = wait_for(|| {
        ls_json(&w.state(), true)["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["name"] == "agy-worker" && s["status"] == "running" && s["busy"] == false)
            .map(|s| {
                (
                    s["id"].as_str().unwrap().to_string(),
                    s["session_id"].as_str().unwrap().to_string(),
                )
            })
    });
    assert_eq!(agy_conv_id, "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa");
    assert_ne!(
        agy_slot_id, a_new_kv["SLOT_ID"],
        "AGY new with mismatched conversation_id must safely fall back to a fresh ULID"
    );

    // 5. AGY `restart`: injects real `agy_slot_id` + real `agy_conv_id` + `agy-worker`.
    let out_a_restart = w
        .cc_moss()
        .env("CC_MOSS_ENV_LOG_DIR", &log_dir)
        .env("CC_MOSS_AGY_BIN", &agy_script)
        .args(["restart", "agy-worker", "--now", "--yes", "--json"])
        .output()
        .unwrap();
    assert!(out_a_restart.status.success(), "{out_a_restart:?}");
    let a_restart_json: Value = serde_json::from_slice(&out_a_restart.stdout).unwrap();
    assert!(
        matches!(
            a_restart_json["results"][0]["result"].as_str(),
            Some("restarted" | "starting")
        ),
        "agy restart failed: {a_restart_json}"
    );
    let a_restart_log = log_dir.join("agy-resume-1.env");
    wait_for(|| a_restart_log.exists().then_some(()));
    let a_restart_kv = parse_kv_file(&a_restart_log);
    assert_eq!(a_restart_kv["SLOT_ID"], agy_slot_id);
    assert_eq!(a_restart_kv["SESSION_ID"], agy_conv_id);
    assert_eq!(a_restart_kv["SESSION_NAME"], "agy-worker");

    // 6. AGY `restore`: kill tmux session, then restore and verify exact 3 env vars.
    let a_tmux = receipt_a["tmux"]["session_id"].as_str().unwrap();
    let _ = w.tmux(&["kill-session", "-t", a_tmux]);
    wait_for(|| {
        ls_json(&w.state(), true)["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["id"] == agy_slot_id && s["status"] == "interrupted")
            .map(|_| ())
    });
    let out_a_restore = w
        .cc_moss()
        .env("CC_MOSS_ENV_LOG_DIR", &log_dir)
        .env("CC_MOSS_AGY_BIN", &agy_script)
        .args(["restore", "--yes", "--json", "agy-worker"])
        .output()
        .unwrap();
    assert!(out_a_restore.status.success(), "{out_a_restore:?}");
    let a_restore_json: Value = serde_json::from_slice(&out_a_restore.stdout).unwrap();
    assert_eq!(
        a_restore_json["results"][0]["ok"], true,
        "agy restore failed: {a_restore_json}"
    );
    let a_restore_log = log_dir.join("agy-resume-2.env");
    wait_for(|| a_restore_log.exists().then_some(()));
    let a_restore_kv = parse_kv_file(&a_restore_log);
    assert_eq!(a_restore_kv["SLOT_ID"], agy_slot_id);
    assert_eq!(a_restore_kv["SESSION_ID"], agy_conv_id);
    assert_eq!(a_restore_kv["SESSION_NAME"], "agy-worker");
}

#[test]
fn subshell_inherited_slot_env_cannot_hijack_parent_slot() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");

    let parent_proc = FakeProcess::spawn();
    let child_proc = FakeProcess::spawn();
    let clone_proc = FakeProcess::spawn();

    let parent_slot = moss_core::registry::generate_slot_id();
    let parent_sid = "11111111-1111-4111-8111-111111111111";
    let child_sid = "22222222-2222-4222-8222-222222222222";

    // 1. Parent starts with matching CC_MOSS_SLOT_ID + CC_MOSS_SESSION_ID -> adopts parent_slot.
    let out1 = hook_with_env(
        &state,
        "session-start",
        &common::start_json(parent_sid, "startup", Some("parent")),
        parent_proc.pid(),
        &[
            ("CC_MOSS_SLOT_ID", &parent_slot),
            ("CC_MOSS_SESSION_ID", parent_sid),
        ],
    );
    assert!(out1.status.success());

    // 2. Subshell inherits parent's CC_MOSS_SLOT_ID & CC_MOSS_SESSION_ID but starts a new session_id.
    let out2 = hook_with_env(
        &state,
        "session-start",
        &common::start_json(child_sid, "startup", Some("subshell-child")),
        child_proc.pid(),
        &[
            ("CC_MOSS_SLOT_ID", &parent_slot),
            ("CC_MOSS_SESSION_ID", parent_sid),
        ],
    );
    assert!(out2.status.success());

    // 3. Another live process starts the SAME parent_sid with inherited hint (collision with live parent).
    let out3 = hook_with_env(
        &state,
        "session-start",
        &common::start_json(parent_sid, "startup", Some("clone")),
        clone_proc.pid(),
        &[
            ("CC_MOSS_SLOT_ID", &parent_slot),
            ("CC_MOSS_SESSION_ID", parent_sid),
        ],
    );
    assert!(out3.status.success());

    let listed = ls_json(&state, true);
    let sessions = listed["sessions"].as_array().unwrap();
    assert_eq!(sessions.len(), 3, "{listed}");

    let parent = sessions
        .iter()
        .find(|s| s["pid"] == parent_proc.pid().unwrap())
        .unwrap();
    let child = sessions
        .iter()
        .find(|s| s["pid"] == child_proc.pid().unwrap())
        .unwrap();
    let clone = sessions
        .iter()
        .find(|s| s["pid"] == clone_proc.pid().unwrap())
        .unwrap();

    assert_eq!(parent["id"], parent_slot);
    assert_eq!(parent["session_id"], parent_sid);
    assert_ne!(child["id"], parent_slot);
    assert_eq!(child["session_id"], child_sid);
    assert_ne!(clone["id"], parent_slot);
    assert_ne!(child["id"], clone["id"]);
    assert!(is_canonical_ulid(child["id"].as_str().unwrap()));
    assert!(is_canonical_ulid(clone["id"].as_str().unwrap()));
}

#[test]
fn whoami_resolves_env_tmux_ancestor_rejects_stale_env_and_stays_readonly() {
    // 1. Unmanaged when registry.db does not exist yet: exit 0, managed=false, creates nothing.
    let empty_dir = tempfile::tempdir().unwrap();
    let empty_state = empty_dir.path().join("state");
    let out_empty = bin()
        .env("CC_MOSS_STATE_DIR", &empty_state)
        .args(["whoami", "--json"])
        .output()
        .unwrap();
    assert!(out_empty.status.success(), "{out_empty:?}");
    let v_empty: Value = serde_json::from_slice(&out_empty.stdout).unwrap();
    assert_eq!(v_empty["schema"], 1);
    assert_eq!(v_empty["managed"], false);
    assert!(v_empty["matched_by"].is_null());
    assert!(v_empty["slot_id"].is_null());
    assert!(v_empty["session_id"].is_null());
    assert!(v_empty["name"].is_null());
    assert!(v_empty["agent"].is_null());
    assert!(v_empty["status"].is_null());
    assert!(v_empty["tmux"].is_null());
    assert!(!empty_state.exists(), "whoami must never create state dir");

    // 2. Managed tmux session: test Level 1 (`env`), Level 2 (`tmux_pane`),
    //    cross-pane spoof rejection, and zero `registry.changed` touch.
    let w = World::new("whoami-tiers");
    let out_new = w
        .cc_moss()
        .args(["new", "alpha", "--detach", "--json", "-C"])
        .arg(w.path("work"))
        .output()
        .unwrap();
    assert!(out_new.status.success(), "{out_new:?}");
    let receipt: Value = serde_json::from_slice(&out_new.stdout).unwrap();
    let socket = receipt["tmux"]["socket"].as_str().unwrap().to_string();
    let pane_a = receipt["tmux"]["pane_id"].as_str().unwrap().to_string();
    let slot_a = wait_for(|| {
        ls_json(&w.state(), true)["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["name"] == "alpha" && s["status"] == "running")
            .map(|s| s["id"].as_str().unwrap().to_string())
    });

    // Spawn an unmanaged tmux session B on the same isolated tmux server.
    let pane_b = w
        .tmux(&[
            "new-session",
            "-d",
            "-s",
            "unmanaged-b",
            "-P",
            "-F",
            "#{pane_id}",
            "sleep 60",
        ])
        .trim()
        .to_string();
    assert!(pane_b.starts_with('%'), "pane_b={pane_b:?}");
    assert_ne!(pane_a, pane_b);

    let changed_marker: PathBuf = w.state().join("registry.changed");
    let _ = fs::remove_file(&changed_marker);
    assert!(!changed_marker.exists());

    let tmux_env = format!("{socket},12345,0");

    // 2a. Level 1 (`env`): CC_MOSS_SLOT_ID verified against matching tmux pane.
    let out_l1 = w
        .cc_moss()
        .env("TMUX", &tmux_env)
        .env("TMUX_PANE", &pane_a)
        .env("CC_MOSS_SLOT_ID", &slot_a)
        .args(["whoami", "--json"])
        .output()
        .unwrap();
    assert!(out_l1.status.success(), "{out_l1:?}");
    let v_l1: Value = serde_json::from_slice(&out_l1.stdout).unwrap();
    assert_eq!(v_l1["schema"], 1);
    assert_eq!(v_l1["managed"], true);
    assert_eq!(v_l1["matched_by"], "env");
    assert_eq!(v_l1["slot_id"], slot_a);
    assert_eq!(v_l1["name"], "alpha");
    assert_eq!(v_l1["agent"], "claude");
    assert_eq!(v_l1["status"], "running");
    assert_eq!(v_l1["tmux"]["pane_id"], pane_a);
    assert!(
        !changed_marker.exists(),
        "whoami must never touch registry.changed"
    );

    // 2b. Level 2 (`tmux_pane`): no CC_MOSS_SLOT_ID -> matches by tmux pane.
    let out_l2 = w
        .cc_moss()
        .env("TMUX", &tmux_env)
        .env("TMUX_PANE", &pane_a)
        .args(["whoami", "--json"])
        .output()
        .unwrap();
    assert!(out_l2.status.success(), "{out_l2:?}");
    let v_l2: Value = serde_json::from_slice(&out_l2.stdout).unwrap();
    assert_eq!(v_l2["managed"], true);
    assert_eq!(v_l2["matched_by"], "tmux_pane");
    assert_eq!(v_l2["slot_id"], slot_a);
    assert!(!changed_marker.exists());

    // 2c. Cross-pane stale/spoofed CC_MOSS_SLOT_ID in unmanaged pane B is rejected -> managed: false.
    let out_spoof = w
        .cc_moss()
        .env("TMUX", &tmux_env)
        .env("TMUX_PANE", &pane_b)
        .env("CC_MOSS_SLOT_ID", &slot_a)
        .args(["whoami", "--json"])
        .output()
        .unwrap();
    assert!(out_spoof.status.success(), "{out_spoof:?}");
    let v_spoof: Value = serde_json::from_slice(&out_spoof.stdout).unwrap();
    assert_eq!(v_spoof["managed"], false, "{v_spoof}");
    assert!(v_spoof["matched_by"].is_null());
    assert!(v_spoof["slot_id"].is_null());
    assert!(!changed_marker.exists());

    // 3. Level 3 (`ancestor_pid`) and Level 1 (`env` verified via ancestor PID) outside tmux.
    let anc_dir = tempfile::tempdir().unwrap();
    let anc_state = anc_dir.path().join("state");
    let anc_slot = moss_core::registry::generate_slot_id();
    let anc_sid = "33333333-3333-4333-8333-333333333333";
    let cc_moss_bin = env!("CARGO_BIN_EXE_cc-moss");

    // Run a shell that registers its own PID ($$) as a Claude session outside tmux,
    // removes `registry.changed`, and runs `cc-moss whoami --json` (both without and with CC_MOSS_SLOT_ID).
    let script = format!(
        r#"
set -eu
export CLAUDE_PID=$$
export CLAUDE_CODE_SESSION_ATTENDED=1
export CLAUDE_CODE_ENTRYPOINT=cli
export CC_MOSS_STATE_DIR="{state}"
export HOME="{home}"
export CC_MOSS_LANG=en
export CC_MOSS_NO_UPDATE_CHECK=1
export CC_MOSS_FORBID_LAUNCHCTL=1
export CC_MOSS_FORBID_KEYCHAIN=1
unset TMUX TMUX_PANE CC_MOSS_SLOT_ID CC_MOSS_SESSION_ID CC_MOSS_ROLE CC_MOSS_SUBTASK

CC_MOSS_SLOT_ID="{slot}" CC_MOSS_SESSION_ID="{sid}" "{bin}" hook session-start <<EOF
{{"session_id":"{sid}","cwd":"/work","source":"startup","session_title":"anc-session","transcript_path":"/nonexistent/{sid}.jsonl"}}
EOF
rm -f "{state}/registry.changed"

"{bin}" whoami --json > "{out_l3}"
CC_MOSS_SLOT_ID="{slot}" "{bin}" whoami --json > "{out_l1_pid}"
"{bin}" whoami > "{out_text}"
echo "$$" > "{out_pid}"
"#,
        state = anc_state.display(),
        home = anc_dir.path().display(),
        slot = anc_slot,
        sid = anc_sid,
        bin = cc_moss_bin,
        out_l3 = anc_dir.path().join("l3.json").display(),
        out_l1_pid = anc_dir.path().join("l1_pid.json").display(),
        out_text = anc_dir.path().join("text.out").display(),
        out_pid = anc_dir.path().join("sh.pid").display(),
    );

    let sh_out = Command::new("/bin/sh")
        .args(["-c", &script])
        .output()
        .unwrap();
    assert!(
        sh_out.status.success(),
        "ancestor test shell failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&sh_out.stdout),
        String::from_utf8_lossy(&sh_out.stderr)
    );

    let sh_pid: u64 = fs::read_to_string(anc_dir.path().join("sh.pid"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let v_l3: Value =
        serde_json::from_str(&fs::read_to_string(anc_dir.path().join("l3.json")).unwrap()).unwrap();
    assert_eq!(v_l3["schema"], 1);
    assert_eq!(v_l3["managed"], true);
    assert_eq!(v_l3["matched_by"], "ancestor_pid");
    assert_eq!(v_l3["slot_id"], anc_slot);
    assert_eq!(v_l3["session_id"], anc_sid);
    assert_eq!(v_l3["name"], "anc-session");
    assert_eq!(v_l3["pid"], sh_pid);
    assert!(v_l3["tmux"].is_null());

    let v_l1_pid: Value =
        serde_json::from_str(&fs::read_to_string(anc_dir.path().join("l1_pid.json")).unwrap())
            .unwrap();
    assert_eq!(v_l1_pid["managed"], true);
    assert_eq!(v_l1_pid["matched_by"], "env");
    assert_eq!(v_l1_pid["slot_id"], anc_slot);
    assert_eq!(v_l1_pid["pid"], sh_pid);

    let text_out = fs::read_to_string(anc_dir.path().join("text.out")).unwrap();
    assert!(text_out.contains("anc-session"), "{text_out}");
    assert!(text_out.contains(&anc_slot), "{text_out}");

    assert!(
        !anc_state.join("registry.changed").exists(),
        "whoami must never recreate registry.changed"
    );
}

#[test]
fn whoami_succeeds_on_readonly_non_wal_registry_and_state_dir() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let slot_id = moss_core::registry::generate_slot_id();
    let sid = "44444444-4444-4444-8444-444444444444";

    // Register the current test process PID as a running slot so spawned `whoami`
    // sees it as its immediate parent in the ancestor chain.
    let out_start = hook_with_env(
        &state,
        "session-start",
        &common::start_json(sid, "startup", Some("ro-whoami")),
        Some(std::process::id()),
        &[("CC_MOSS_SLOT_ID", &slot_id), ("CC_MOSS_SESSION_ID", sid)],
    );
    assert!(out_start.status.success(), "{out_start:?}");

    let db = state.join("registry.db");
    let stamp = state.join("registry.changed");
    let _ = fs::remove_file(&stamp);
    assert!(!stamp.exists());

    // Non-root DAC read-only enforcement (Mutation #3 guard): switch `registry.db` to
    // DELETE journal mode (non-WAL) and lock BOTH `registry.db` (`0o444`) and `state`
    // (`0o555`) read-only. `whoami --json` MUST exit 0 with zero writes, while
    // `Registry::open` MUST fail with `SQLITE_READONLY`.
    // SAFETY: `geteuid()` takes no pointers and has no preconditions.
    if unsafe { libc::geteuid() } != 0 {
        struct PermGuard(Vec<(PathBuf, u32)>);
        impl Drop for PermGuard {
            fn drop(&mut self) {
                for (p, mode) in self.0.iter().rev() {
                    let _ = fs::set_permissions(p, fs::Permissions::from_mode(*mode));
                }
            }
        }

        {
            let conn = rusqlite::Connection::open(&db).unwrap();
            let mode: String = conn
                .query_row("PRAGMA journal_mode = DELETE", [], |r| r.get(0))
                .unwrap();
            assert_eq!(mode.to_ascii_lowercase(), "delete");
        }

        // Drop restores `state` (`0o700`) before `db` (`0o600`) because `PermGuard` iterates in reverse.
        let restore = vec![(db.clone(), 0o600), (state.clone(), 0o700)];
        fs::set_permissions(&db, fs::Permissions::from_mode(0o444)).unwrap();
        fs::set_permissions(&state, fs::Permissions::from_mode(0o555)).unwrap();
        let _dir_guard = PermGuard(restore);

        let ro_l3 = bin()
            .env("CC_MOSS_STATE_DIR", &state)
            .env_remove("TMUX")
            .env_remove("TMUX_PANE")
            .env_remove("CC_MOSS_SLOT_ID")
            .args(["whoami", "--json"])
            .output()
            .unwrap();
        assert_eq!(
            ro_l3.status.code(),
            Some(0),
            "whoami --json (ancestor_pid) must exit 0 on 0o555 dir + 0o444 non-WAL db: {ro_l3:?}"
        );
        let v_l3: Value = serde_json::from_slice(&ro_l3.stdout).unwrap();
        assert_eq!(v_l3["managed"], true);
        assert_eq!(v_l3["matched_by"], "ancestor_pid");
        assert_eq!(v_l3["slot_id"], slot_id);

        let ro_l1 = bin()
            .env("CC_MOSS_STATE_DIR", &state)
            .env_remove("TMUX")
            .env_remove("TMUX_PANE")
            .env("CC_MOSS_SLOT_ID", &slot_id)
            .args(["whoami", "--json"])
            .output()
            .unwrap();
        assert_eq!(
            ro_l1.status.code(),
            Some(0),
            "whoami --json (env) must exit 0 on 0o555 dir + 0o444 non-WAL db: {ro_l1:?}"
        );
        let v_l1: Value = serde_json::from_slice(&ro_l1.stdout).unwrap();
        assert_eq!(v_l1["managed"], true);
        assert_eq!(v_l1["matched_by"], "env");
        assert_eq!(v_l1["slot_id"], slot_id);

        assert_eq!(
            fs::metadata(&state).unwrap().permissions().mode() & 0o777,
            0o555,
            "whoami must not chmod state dir"
        );
        assert_eq!(
            fs::metadata(&db).unwrap().permissions().mode() & 0o777,
            0o444,
            "whoami must not chmod registry.db"
        );
        assert!(!stamp.exists(), "whoami must not recreate registry.changed");
        assert!(
            moss_core::registry::Registry::open_read_only(&db).is_ok(),
            "open_read_only must succeed on 0o555 dir + 0o444 non-WAL db"
        );
        let rw_err = match moss_core::registry::Registry::open(&db) {
            Ok(_) => panic!("Registry::open (RW) must fail on 0o444 non-WAL db + 0o555 state dir"),
            Err(err) => err,
        };
        let is_readonly = rw_err.chain().any(|cause| {
            matches!(
                cause.downcast_ref::<rusqlite::Error>(),
                Some(rusqlite::Error::SqliteFailure(fe, _))
                    if fe.code == rusqlite::ErrorCode::ReadOnly
            )
        }) || format!("{rw_err:#}")
            .to_ascii_lowercase()
            .contains("readonly");
        assert!(
            is_readonly,
            "expected SQLITE_READONLY from Registry::open, got: {rw_err:#}"
        );
    }
}
