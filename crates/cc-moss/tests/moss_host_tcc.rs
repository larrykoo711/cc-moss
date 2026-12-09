//! Integration tests for T3.2:
//! - Moss Steward/Host dual permission modes (`moss.mode = steward | host`)
//! - Host-mode auto-execution of `StewardGated` `moss act` actions with `"mode"` in `audit.jsonl`,
//!   while `AlwaysGated` (`purge` / `purge-archived`) still require `--because <id>` (Q1 = A)
//! - Immutable baseline `moss-guard` in Host mode (both Claude and AGY backends)
//! - macOS TCC `readdir` probe (`tcc_documents_access` in `moss status --json` and `doctor`)
//!   and no-TCC default-tmux-server launch guardrail
//! - Automatic Moss restart on `moss.mode` drift swapping sandbox settings on both backends
//!
//! Zero live-system touching: uses `tempfile::TempDir`, isolated `CC_MOSS_STATE_DIR`,
//! fake binaries, isolated `TMUX_TMPDIR` / tmux sockets, and `CC_MOSS_TEST_TCC_DOCUMENTS`.

mod common;

use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use common::{bin, dead_pid, fixture, ls_json, World};
use serde_json::{json, Value};

struct Daemon(Child);

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Ensures any default tmux server started under an isolated `TMUX_TMPDIR` is torn down on drop.
/// CRITICAL: NEVER call `tmux kill-server` without BOTH removing `TMUX`/`TMUX_PANE` AND targeting
/// an explicit socket path inside `self.0` (`-S`), because `tmux` ignores `TMUX_TMPDIR` whenever
/// `$TMUX` is inherited from the parent shell!
struct DefaultTmuxGuard(PathBuf);

impl Drop for DefaultTmuxGuard {
    fn drop(&mut self) {
        let uid = unsafe { libc::geteuid() };
        let sock_dir = self.0.join(format!("tmux-{uid}"));
        if let Ok(entries) = fs::read_dir(&sock_dir) {
            for entry in entries.flatten() {
                let socket = entry.path();
                let _ = Command::new("tmux")
                    .env_remove("TMUX")
                    .env_remove("TMUX_PANE")
                    .env("TMUX_TMPDIR", &self.0)
                    .arg("-S")
                    .arg(&socket)
                    .arg("kill-server")
                    .output();
            }
        }
    }
}

fn write_executable(path: &Path, script: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, script).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn moss_cmd(w: &World) -> Command {
    common::debug_only();
    let mut cmd = w.cc_moss();
    cmd.env("CC_MOSS_MOSS_SOCKET", &w.socket)
        .env("CC_MOSS_MOSS_CHECK_MS", "200")
        .env("CC_MOSS_MOSS_STEPS_MS", "300,600")
        .env("CC_MOSS_DAEMON_HEARTBEAT_MS", "500")
        .env("CC_MOSS_STARTUP_GRACE_MS", "150")
        .env("CC_MOSS_MOSS_REGISTRY_MS", "200");
    cmd
}

fn status_json(w: &World, extra_env: &[(&str, &str)]) -> Value {
    let mut cmd = moss_cmd(w);
    for (k, v) in extra_env {
        cmd.env(k, v);
    }
    let out = cmd.args(["moss", "status", "--json"]).output().unwrap();
    assert!(out.status.success(), "moss status failed: {out:?}");
    serde_json::from_slice(&out.stdout).expect("moss status --json is JSON")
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

fn pid_alive(pid: u32) -> bool {
    unsafe { libc::kill(pid as libc::pid_t, 0) == 0 }
}

fn read_pid(path: &Path) -> Option<u32> {
    fs::read_to_string(path)
        .ok()
        .and_then(|s| s.trim().parse().ok())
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

fn session<'a>(all: &'a Value, sid: &str) -> Option<&'a Value> {
    all["sessions"]
        .as_array()?
        .iter()
        .find(|s| s["session_id"] == sid)
}

fn audit(w: &World) -> Vec<Value> {
    fs::read_to_string(w.state().join("audit.jsonl"))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

fn act(w: &World, args: &[&str]) -> (Value, bool) {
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
) -> Value {
    let home = w.state().join("moss");
    fs::create_dir_all(home.join("actions")).unwrap();
    let mut req = json!({
        "schema": 1,
        "id": id,
        "at": rfc3339(now_ms()),
        "action": action,
        "args": args,
    });
    if let Some(b) = because {
        req["because"] = Value::String(b.to_string());
    }
    fs::write(home.join(format!("actions/{id}.json")), req.to_string()).unwrap();
    let result = home.join(format!("actions/{id}.result.json"));
    let out: Value = wait_until(&format!("result for {id}"), 15, || {
        serde_json::from_str(&fs::read_to_string(&result).ok()?).ok()
    });
    let _ = fs::remove_file(&result);
    out
}

fn propose_and_approve(w: &World, tag: &str, action: &str, target: &str, yes: &str) -> String {
    let home = w.state().join("moss");
    fs::create_dir_all(&home).unwrap();
    let now = now_ms();
    let q_id = format!("q-{tag}-{now}");
    let y_id = format!("y-{tag}-{now}");
    let lines = [
        json!({
            "schema": 1,
            "id": q_id,
            "at": rfc3339(now - 5_000),
            "from": "moss",
            "text": format!("Confirm {action}?"),
            "buttons": [yes, "No"],
            "proposals": [{"action": action, "slot_id": target, "yes": [yes]}]
        }),
        json!({
            "schema": 1,
            "id": y_id,
            "at": rfc3339(now - 2_000),
            "from": "you",
            "text": yes
        }),
    ];
    let mut text = String::new();
    for l in lines {
        text.push_str(&l.to_string());
        text.push('\n');
    }
    fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(home.join("chat.jsonl"))
        .unwrap()
        .write_all(text.as_bytes())
        .unwrap();
    y_id
}

const SAID: &str = concat!(
    r#"{"type":"user","timestamp":"2026-11-09T10:00:00Z","message":{"role":"user","content":"investigate issue"}}"#,
    "\n",
    r#"{"type":"system","subtype":"turn_duration"}"#,
    "\n",
);

fn dropped(w: &World, sid: &str, cwd: &Path) {
    fs::create_dir_all(cwd).unwrap();
    let projects = w.path("home/.claude/projects/demo");
    fs::create_dir_all(&projects).unwrap();
    let transcript = projects.join(format!("{sid}.jsonl"));
    fs::write(&transcript, SAID).unwrap();
    let start = json!({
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

/// Captures valid startup source evidence from the isolated fake-claude fixture before simulating a crash.
fn dropped_with_captured_source(w: &World, sid: &str, cwd: &Path) {
    fs::create_dir_all(cwd).unwrap();
    let mut cmd = Command::new(&w.claude);
    for (key, value) in w.cc_moss().get_envs() {
        match value {
            Some(value) => {
                cmd.env(key, value);
            }
            None => {
                cmd.env_remove(key);
            }
        }
    }
    let process = Daemon(
        cmd.args(["--session-id", sid])
            .current_dir(cwd)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    wait_until("captured startup source", 10, || {
        let all = ls_json(&w.state(), true);
        session(&all, sid)?;
        let db = rusqlite::Connection::open(w.state().join("registry.db")).unwrap();
        let snapshot: Option<String> = db
            .query_row(
                "SELECT provider_started FROM slots WHERE session_id=?1",
                [sid],
                |r| r.get(0),
            )
            .unwrap();
        let snapshot = moss_core::provider::Snapshot::from_json(snapshot.as_deref()?)?;
        (snapshot.launch_source != moss_core::provider::LaunchSource::Unknown
            && snapshot.unreplayable_args.is_empty())
        .then_some(())
    });
    fs::write(w.path("fifos").join(format!("{sid}.jsonl")), SAID).unwrap();
    drop(process);
    wait_until("captured session to show as dropped", 10, || {
        let all = ls_json(&w.state(), true);
        (session(&all, sid)?["status"] == "interrupted").then_some(())
    });
}

fn make_fake_claude(w: &World, pid_file: &Path) -> PathBuf {
    let script = w.path("fake-moss-claude");
    let cc_moss = env!("CARGO_BIN_EXE_cc-moss");
    write_executable(
        &script,
        &format!(
            r#"#!/bin/sh
echo $$ > '{pid_file}'
sid=""
prev=""
for a in "$@"; do
  if [ "$prev" = "--session-id" ]; then
    sid="$a"
  fi
  prev="$a"
done
if [ -n "$sid" ]; then
  CLAUDE_PID=$$ printf '{{"session_id":"%s","cwd":"%s","hook_event_name":"SessionStart","source":"startup","transcript_path":"%s/claude.jsonl"}}\n' "$sid" "$PWD" "$PWD" | '{cc_moss}' hook session-start >/dev/null 2>&1 || true
fi
while true; do sleep 60; done
"#,
            pid_file = pid_file.display(),
            cc_moss = cc_moss,
        ),
    );
    script
}

fn make_fake_agy(w: &World, pid_file: &Path, argv_file: &Path) -> PathBuf {
    let script = w.path("fake-moss-agy");
    let cc_moss = env!("CARGO_BIN_EXE_cc-moss");
    write_executable(
        &script,
        &format!(
            r#"#!/bin/sh
echo $$ > '{pid_file}'
printf '%s\n' "$@" > '{argv_file}'
conv="agy-moss-conv-$$"
CC_MOSS_AGY_PID=$$ printf '{{"conversationId":"%s","cwd":"%s","workspacePaths":["%s"],"hookEventName":"SessionStart","lastUserInput":"boot","transcriptPath":"%s/agy.jsonl"}}\n' "$conv" "$PWD" "$PWD" "$PWD" | '{cc_moss}' hook --agent agy session-start >/dev/null 2>&1 || true
while true; do sleep 60; done
"#,
            pid_file = pid_file.display(),
            argv_file = argv_file.display(),
            cc_moss = cc_moss,
        ),
    );
    script
}

fn run_guard(extra_args: &[&str], stdin: &str) -> Output {
    let mut cmd = bin();
    cmd.args(["hook", "moss-guard"])
        .args(extra_args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().expect("spawn moss-guard");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stdin.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

/// Mutation red signal #1 (Q1 = A):
/// Host mode auto-runs `StewardGated` actions (`send`, `new`, `restore`, `restart`, `archive`)
/// WITHOUT `--because` and writes `"mode": "host"` to `audit.jsonl`, while `AlwaysGated`
/// (`purge`, `purge-archived`) STILL require valid `--because <id>`.
#[test]
fn host_mode_auto_runs_routine_actions_but_still_gates_purge_with_audit() {
    let w = World::new("host-act-q1a");

    // Switch to Host mode before starting daemon.
    let set = moss_cmd(&w)
        .args(["config", "set", "moss.mode", "host"])
        .output()
        .unwrap();
    assert!(set.status.success(), "{set:?}");

    let _d = Daemon(
        moss_cmd(&w)
            .env("CC_MOSS_CLAUDE_BIN", fixture("moss-claude"))
            .args(["daemon", "run"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn daemon"),
    );

    wait_until("Host Moss running", 20, || {
        let st = status_json(&w, &[]);
        (st["running"] == true && st["mode"] == "host").then_some(())
    });

    // Live tmux session `api` for `send` and `restart`.
    w.new_session("api");
    wait_until("api running in registry", 15, || {
        ls_json(&w.state(), false)["sessions"]
            .as_array()?
            .iter()
            .find(|s| s["name"] == "api" && s["status"] == "running" && !s["tmux"].is_null())
            .map(|_| ())
    });

    // 1. Host mode auto-runs `send` without `--because`!
    let (out, ok) = act(&w, &["send", "api", "host mode ping"]);
    assert!(ok && out["outcome"] == "done", "send in host mode: {out}");
    wait_until("sent text in api pane", 10, || {
        w.tmux(&["capture-pane", "-p", "-t", "host_api"])
            .contains("host mode ping")
            .then_some(())
    });

    // 2. Host mode auto-runs `new` without `--because`!
    let proj_dir = w.path("host-proj");
    fs::create_dir_all(&proj_dir).unwrap();
    let proj_str = proj_dir.to_string_lossy().into_owned();
    let (out, ok) = act(&w, &["new", &proj_str, "--name", "host-fresh"]);
    assert!(ok && out["outcome"] == "done", "new in host mode: {out}");
    wait_until("host-fresh tmux session", 15, || {
        w.session_names()
            .contains(&"host_host-fresh".to_string())
            .then_some(())
    });

    // 3. Host mode auto-runs `restore` without `--because`!
    let dropped_sid = "dd44ee55-0000-4000-8000-000000000001";
    dropped_with_captured_source(&w, dropped_sid, &w.path("dropped-work"));
    let (out, ok) = act(&w, &["restore", dropped_sid]);
    assert!(
        ok && out["outcome"] == "done",
        "restore in host mode: {out}"
    );

    // 4. Host mode auto-runs `archive` without `--because` on an interrupted session.
    let old_sid = "ee55ff66-0000-4000-8000-000000000002";
    dropped(&w, old_sid, &w.path("old-work"));
    let old_slot_id = session(&ls_json(&w.state(), true), old_sid).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let (out, ok) = act(&w, &["archive", old_sid]);
    assert!(
        ok && out["outcome"] == "done",
        "archive in host mode: {out}"
    );

    // 5. AlwaysGated `purge` and `purge-archived` MUST STILL refuse without `--because`!
    for cli_args in [
        vec!["moss", "act", "purge", old_sid, "--wait"],
        vec!["moss", "act", "purge-archived", "--wait"],
    ] {
        let cli = moss_cmd(&w).args(&cli_args).output().unwrap();
        assert!(
            !cli.status.success(),
            "Host CLI must refuse {cli_args:?} without --because"
        );
        let stderr = String::from_utf8_lossy(&cli.stderr);
        assert!(
            stderr.contains("go-ahead"),
            "expected go-ahead error for {cli_args:?}: {stderr}"
        );
    }

    // Raw daemon requests for `purge` & `purge-archived` without `because` MUST also be refused!
    let raw_purge = drop_raw_request(&w, "0000000000010-p00001", "purge", &[old_sid], None);
    assert_eq!(raw_purge["outcome"], "refused", "{raw_purge}");
    let raw_purge_all = drop_raw_request(&w, "0000000000011-p00002", "purge-archived", &[], None);
    assert_eq!(raw_purge_all["outcome"], "refused", "{raw_purge_all}");
    assert!(
        session(&ls_json(&w.state(), true), old_sid).is_some(),
        "archived session must survive refused purge in Host mode"
    );

    // 6. With valid `--because`, `purge` succeeds in Host mode!
    let yes = propose_and_approve(&w, "purge", "purge", &old_slot_id, "Delete old");
    let (out, ok) = act(&w, &["purge", old_sid, "--because", &yes]);
    assert!(
        ok && out["outcome"] == "done",
        "purge with consent in host mode: {out}"
    );
    assert!(
        session(&ls_json(&w.state(), true), old_sid).is_none(),
        "archived session should be purged after explicit consent"
    );

    // 7. Moss self-protection remains strictly enforced in Host mode.
    let moss_slot_id = ls_json(&w.state(), true)["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["role"] == "moss")
        .expect("moss slot")["id"]
        .as_str()
        .unwrap()
        .to_string();
    let self_act = drop_raw_request(&w, "0000000000012-m00001", "end", &[&moss_slot_id], None);
    assert_eq!(self_act["outcome"], "refused", "{self_act}");
    assert!(
        self_act["message"]
            .as_str()
            .unwrap_or("")
            .contains("Moss does not act on itself"),
        "{self_act}"
    );

    // 8. Every single audit.jsonl line MUST record `"mode": "host"`.
    let audited = audit(&w);
    assert!(audited.len() >= 7, "expected >= 7 audit lines: {audited:?}");
    for line in &audited {
        assert_eq!(
            line["mode"], "host",
            "audit line must record mode=host: {line}"
        );
    }
    assert!(audited
        .iter()
        .any(|l| l["action"] == "send" && l["outcome"] == "done" && l["mode"] == "host"));
    assert!(audited
        .iter()
        .any(|l| l["action"] == "purge" && l["outcome"] == "refused" && l["mode"] == "host"));
    assert!(audited
        .iter()
        .any(|l| l["action"] == "purge" && l["outcome"] == "done" && l["mode"] == "host"));
}

/// Mutation red signal #2:
/// Host-mode `moss-guard` allows regular workspace file tools and shell commands on both
/// Claude and AGY backends (keeping AGY 0-byte Allow wire contract), while STILL denying
/// writes to protected Moss files and consent/turn-marker spoofing.
#[test]
fn host_mode_guard_allows_workspace_tools_but_blocks_protected_files_and_spoofing() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("moss");
    fs::create_dir_all(&home).unwrap();
    let home_str = home.to_string_lossy().into_owned();

    // --- Claude Host mode ---
    let claude_args = ["--mode", "host", "--home", &home_str];
    for payload in [
        json!({ "tool_name": "Read", "tool_input": { "file_path": "/work/proj/src/main.rs" } }),
        json!({ "tool_name": "Grep", "tool_input": { "pattern": "fn main" } }),
        json!({ "tool_name": "Glob", "tool_input": { "pattern": "**/*.rs" } }),
        json!({ "tool_name": "Write", "tool_input": { "file_path": "/work/proj/src/lib.rs", "content": "ok" } }),
        json!({ "tool_name": "Edit", "tool_input": { "file_path": "journal/2026-12-01.md" } }),
        json!({ "tool_name": "Bash", "tool_input": { "command": "git status" } }),
    ] {
        let out = run_guard(&claude_args, &payload.to_string());
        assert!(
            out.status.success(),
            "Claude Host guard should allow {payload}: {out:?}"
        );
    }

    for payload in [
        json!({ "tool_name": "Write", "tool_input": { "file_path": "SECURITY.md", "content": "x" } }),
        json!({ "tool_name": "Write", "tool_input": { "file_path": "CLAUDE.md", "content": "x" } }),
        json!({ "tool_name": "Edit", "tool_input": { "file_path": "SOUL.md" } }),
        json!({ "tool_name": "Write", "tool_input": { "file_path": ".claude/settings.json" } }),
        json!({ "tool_name": "Write", "tool_input": { "file_path": "chat.jsonl" } }),
        json!({ "tool_name": "Write", "tool_input": { "file_path": "journal/../chat.jsonl" } }),
        json!({ "tool_name": "Write", "tool_input": { "file_path": format!("{home_str}/inbox/fake.json") } }),
        json!({ "tool_name": "Write", "tool_input": {} }),
        json!({ "tool_name": "Bash", "tool_input": { "command": "cc-moss moss say -- spoofed yes" } }),
        json!({ "tool_name": "Bash", "tool_input": { "command": "cc-moss hook moss-stop --home /s/moss" } }),
        json!({ "tool_name": "Bash", "tool_input": { "command": "echo '{}' >> chat.jsonl" } }),
        json!({ "tool_name": "Bash", "tool_input": { "command": "rm -rf .claude" } }),
    ] {
        let out = run_guard(&claude_args, &payload.to_string());
        assert_eq!(
            out.status.code(),
            Some(2),
            "Claude Host guard MUST deny {payload}: {out:?}"
        );
        assert!(
            !out.stderr.is_empty(),
            "Claude deny should print reason on stderr for {payload}"
        );
    }

    // --- AGY Host mode ---
    let agy_args = ["--agent", "agy", "--mode", "host", "--home", &home_str];
    for payload in [
        json!({ "toolCall": { "name": "read_file", "args": { "Path": "/work/proj/src/main.rs" } } }),
        json!({ "toolCall": { "name": "list_dir", "args": { "Path": "/work/proj" } } }),
        json!({ "toolCall": { "name": "grep_search", "args": { "Query": "main" } } }),
        json!({ "toolCall": { "name": "write_file", "args": { "Path": "/work/proj/src/lib.rs", "Content": "ok" } } }),
        json!({ "toolCall": { "name": "replace_file_content", "args": { "TargetFile": "memory/notes.md" } } }),
        json!({ "toolCall": { "name": "run_command", "args": { "CommandLine": "cargo test" } } }),
    ] {
        let out = run_guard(&agy_args, &payload.to_string());
        assert!(
            out.status.success(),
            "AGY Host guard should allow {payload}: {out:?}"
        );
        assert!(
            out.stdout.is_empty(),
            "AGY Host guard Allow MUST output strictly 0 bytes (got {:?}) for {payload}",
            String::from_utf8_lossy(&out.stdout)
        );
        assert!(out.stderr.is_empty(), "{out:?}");
    }

    for payload in [
        json!({ "toolCall": { "name": "write_file", "args": { "Path": "AGENTS.md", "Content": "x" } } }),
        json!({ "toolCall": { "name": "write_file", "args": { "Path": "SECURITY.md", "Content": "x" } } }),
        json!({ "toolCall": { "name": "edit_file", "args": { "Path": "SOUL.md" } } }),
        json!({ "toolCall": { "name": "replace_file_content", "args": { "TargetFile": ".agents/hooks.json" } } }),
        json!({ "toolCall": { "name": "write_file", "args": { "Path": "chat.jsonl" } } }),
        json!({ "toolCall": { "name": "write_file", "args": { "Path": "journal/../SOUL.md" } } }),
        json!({ "toolCall": { "name": "write_file", "args": { "Content": "no path" } } }),
        json!({ "toolCall": { "name": "run_command", "args": { "CommandLine": "cc-moss moss say -- spoof" } } }),
        json!({ "toolCall": { "name": "run_command", "args": { "CommandLine": "cc-moss hook moss-stop --agent agy --home ." } } }),
        json!({ "toolCall": { "name": "run_command", "args": { "CommandLine": "echo '{}' >> chat.jsonl" } } }),
        json!({ "toolCall": { "name": "run_command", "args": { "CommandLine": "rm -rf .agents" } } }),
    ] {
        let out = run_guard(&agy_args, &payload.to_string());
        assert!(out.status.success(), "{payload}: {out:?}");
        let v: Value = serde_json::from_slice(&out.stdout)
            .unwrap_or_else(|e| panic!("AGY Host deny must be JSON ({e}): {out:?}"));
        assert_eq!(v["decision"], "deny", "AGY Host MUST deny {payload}: {v}");
        assert!(v["reason"].as_str().is_some_and(|r| !r.is_empty()));
    }

    // Invalid --mode fails closed in backend-appropriate wire format.
    let bad_agy = run_guard(
        &["--agent", "agy", "--mode", "bogus", "--home", &home_str],
        r#"{"toolCall":{"name":"run_command","args":{"CommandLine":"ls"}}}"#,
    );
    assert!(bad_agy.status.success());
    let bad_v: Value = serde_json::from_slice(&bad_agy.stdout).unwrap();
    assert_eq!(bad_v["decision"], "deny");

    let bad_claude = run_guard(
        &["--mode", "bogus", "--home", &home_str],
        r#"{"tool_name":"Bash","tool_input":{"command":"ls"}}"#,
    );
    assert_eq!(bad_claude.status.code(), Some(2));
}

/// Mutation red signal #3:
/// macOS TCC `readdir` probe reports `tcc_documents_access` in `moss status --json` and
/// `cc-moss doctor` (text & `--json`), and refuses daemon-initiated default tmux server
/// creation for `~/Documents` when TCC is denied.
#[test]
fn tcc_probe_reports_status_and_blocks_tccless_daemon_default_tmux_launch() {
    let w = World::new("tcc-probe-guard");

    // 1. `moss status --json` & `doctor --json` & `doctor` text reflect TCC probe states.
    let st_allow = status_json(&w, &[("CC_MOSS_TEST_TCC_DOCUMENTS", "allow")]);
    assert_eq!(st_allow["tcc_documents_access"], true);

    let st_deny = status_json(&w, &[("CC_MOSS_TEST_TCC_DOCUMENTS", "deny")]);
    assert_eq!(st_deny["tcc_documents_access"], false);

    let st_none = status_json(&w, &[("CC_MOSS_TEST_TCC_DOCUMENTS", "none")]);
    assert!(
        st_none.get("tcc_documents_access").is_none(),
        "None must be omitted from moss status --json: {st_none}"
    );

    let doc_deny_json = moss_cmd(&w)
        .env("CC_MOSS_TEST_TCC_DOCUMENTS", "deny")
        .args(["doctor", "--json"])
        .output()
        .unwrap();
    let doc_v: Value = serde_json::from_slice(&doc_deny_json.stdout).unwrap();
    assert_eq!(doc_v["tcc_documents_access"], false, "{doc_v}");
    let tcc_row = doc_v["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "Documents access")
        .expect("doctor --json must include Documents access check");
    assert_eq!(tcc_row["status"], "warn", "{tcc_row}");
    assert!(
        tcc_row["fix"]
            .as_str()
            .unwrap_or("")
            .contains("Full Disk Access"),
        "{tcc_row}"
    );

    let doc_deny_text = moss_cmd(&w)
        .env("CC_MOSS_TEST_TCC_DOCUMENTS", "deny")
        .arg("doctor")
        .output()
        .unwrap();
    let doc_text = String::from_utf8_lossy(&doc_deny_text.stdout);
    assert!(doc_text.contains("Documents access"), "{doc_text}");
    assert!(doc_text.contains("Full Disk Access"), "{doc_text}");

    let doc_allow_json = moss_cmd(&w)
        .env("CC_MOSS_TEST_TCC_DOCUMENTS", "allow")
        .args(["doctor", "--json"])
        .output()
        .unwrap();
    let doc_allow_v: Value = serde_json::from_slice(&doc_allow_json.stdout).unwrap();
    assert_eq!(doc_allow_v["tcc_documents_access"], true, "{doc_allow_v}");

    // 2. Daemon-initiated default tmux launch guardrail under isolated short TMUX_TMPDIR
    // (short /tmp path stays well under macOS's 104-byte sockaddr_un.sun_path limit).
    let tmux_tmp_dir = tempfile::Builder::new()
        .prefix("cm")
        .tempdir_in("/tmp")
        .unwrap();
    let tmux_tmp = tmux_tmp_dir.path().to_path_buf();
    let _tmux_cleanup = DefaultTmuxGuard(tmux_tmp.clone());

    let set_host = moss_cmd(&w)
        .args(["config", "set", "moss.mode", "host"])
        .output()
        .unwrap();
    assert!(set_host.status.success(), "{set_host:?}");

    // Start daemon with NO CC_MOSS_TMUX_SOCKET (targeting default tmux server in `tmux_tmp`)
    // and CC_MOSS_TEST_TCC_DOCUMENTS=deny!
    let mut daemon_cmd = moss_cmd(&w);
    daemon_cmd
        .env_remove("CC_MOSS_TMUX_SOCKET")
        .env("TMUX_TMPDIR", &tmux_tmp)
        .env("CC_MOSS_TEST_TCC_DOCUMENTS", "deny")
        .env("CC_MOSS_CLAUDE_BIN", fixture("moss-claude"));
    let _d = Daemon(
        daemon_cmd
            .args(["daemon", "run"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn daemon"),
    );

    wait_until("Moss up in TCC-denied daemon", 20, || {
        let mut cmd = moss_cmd(&w);
        cmd.env("TMUX_TMPDIR", &tmux_tmp)
            .env("CC_MOSS_TEST_TCC_DOCUMENTS", "deny")
            .args(["moss", "status", "--json"]);
        let out = cmd.output().ok()?;
        let v: Value = serde_json::from_slice(&out.stdout).ok()?;
        (v["running"] == true && v["mode"] == "host" && v["tcc_documents_access"] == false)
            .then_some(())
    });

    // Directory inside ~/Documents vs outside ~/Documents.
    let docs_proj = w.path("home/Documents/secret-proj");
    let outside_proj = w.path("home/code/outside-proj");
    fs::create_dir_all(&docs_proj).unwrap();
    fs::create_dir_all(&outside_proj).unwrap();

    // `moss act new ~/Documents/secret-proj` MUST be refused and MUST NOT start default tmux!
    let res_new = drop_raw_request(
        &w,
        "0000000000001-tcc001",
        "new",
        &[docs_proj.to_string_lossy().as_ref()],
        None,
    );
    assert_eq!(
        res_new["outcome"], "refused",
        "TCC-less daemon must refuse starting default tmux for ~/Documents: {res_new}"
    );
    let msg = res_new["message"].as_str().unwrap_or("");
    assert!(
        msg.contains("TCC") && msg.contains("Full Disk Access"),
        "expected actionable TCC guidance, got: {msg}"
    );

    // Confirm NO default tmux server was spawned inside `tmux_tmp`!
    let uid = unsafe { libc::geteuid() };
    let isolated_default_socket = tmux_tmp.join(format!("tmux-{uid}")).join("default");
    assert!(
        !isolated_default_socket.exists(),
        "default tmux server socket must NOT have been created: {}",
        isolated_default_socket.display()
    );
    let list_default = Command::new("tmux")
        .env_remove("TMUX")
        .env_remove("TMUX_PANE")
        .env("TMUX_TMPDIR", &tmux_tmp)
        .args(["-S"])
        .arg(&isolated_default_socket)
        .args(["list-sessions"])
        .output()
        .unwrap();
    assert!(
        !list_default.status.success(),
        "default tmux server must NOT have been created: {list_default:?}"
    );

    // `moss act restore` for a dropped session under ~/Documents MUST ALSO be refused!
    let docs_sid = "ff66aa77-0000-4000-8000-000000000001";
    dropped(&w, docs_sid, &docs_proj);
    let res_restore = drop_raw_request(&w, "0000000000002-tcc002", "restore", &[docs_sid], None);
    assert_eq!(
        res_restore["outcome"], "refused",
        "TCC-less daemon must refuse restoring ~/Documents session onto unstarted default tmux: {res_restore}"
    );
    assert!(
        res_restore["message"]
            .as_str()
            .unwrap_or("")
            .contains("TCC"),
        "{res_restore}"
    );

    // Launch outside ~/Documents IS allowed (proving the guardrail is scoped to ~/Documents).
    let res_outside = drop_raw_request(
        &w,
        "0000000000003-tcc003",
        "new",
        &[
            outside_proj.to_string_lossy().as_ref(),
            "--name",
            "outside-ok",
        ],
        None,
    );
    assert_eq!(
        res_outside["outcome"], "done",
        "path outside ~/Documents must succeed: {res_outside}"
    );
}

/// Mutation red signal #4:
/// Switching `moss.mode` triggers automatic clean Moss restart via daemon drift detection
/// and swaps Steward sandbox vs Host settings on BOTH Claude and AGY backends.
#[test]
fn moss_mode_drift_triggers_restart_and_swaps_sandbox_settings() {
    let w = World::new("mode-drift-swap");
    let claude_pid_file = w.path("claude.pid");
    let agy_pid_file = w.path("agy.pid");
    let agy_argv_file = w.path("agy.argv");
    let fake_claude = make_fake_claude(&w, &claude_pid_file);
    let fake_agy = make_fake_agy(&w, &agy_pid_file, &agy_argv_file);

    let _d = Daemon(
        moss_cmd(&w)
            .env("CC_MOSS_CLAUDE_BIN", &fake_claude)
            .env("CC_MOSS_AGY_BIN", &fake_agy)
            .args(["daemon", "run"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn daemon"),
    );

    let home = w.state().join("moss");

    // 1. Starts as Claude + Steward.
    wait_until("Claude Steward running", 20, || {
        let st = status_json(&w, &[]);
        (st["running"] == true && st["backend"] == "claude" && st["mode"] == "steward")
            .then_some(())
    });
    let claude_steward_pid = wait_until("claude steward pid", 10, || read_pid(&claude_pid_file));
    assert!(pid_alive(claude_steward_pid));

    let claude_steward_settings: Value =
        serde_json::from_str(&fs::read_to_string(home.join(".claude/settings.json")).unwrap())
            .unwrap();
    assert_eq!(claude_steward_settings["sandbox"]["enabled"], true);
    assert!(claude_steward_settings["permissions"]["deny"]
        .as_array()
        .unwrap()
        .contains(&json!("Read")));
    let steward_guard_cmd = claude_steward_settings["hooks"]["PreToolUse"][0]["hooks"][0]
        ["command"]
        .as_str()
        .unwrap();
    assert!(!steward_guard_cmd.contains("--mode host"));

    // 2. Flip `moss.mode = host` via config ONLY (daemon must auto-restart!).
    let _ = fs::remove_file(&claude_pid_file);
    let set_host = moss_cmd(&w)
        .args(["config", "set", "moss.mode", "host"])
        .output()
        .unwrap();
    assert!(set_host.status.success(), "{set_host:?}");

    wait_until("Claude Host auto-restart", 20, || {
        let st = status_json(&w, &[]);
        (st["running"] == true && st["backend"] == "claude" && st["mode"] == "host").then_some(())
    });
    let claude_host_pid = wait_until("new claude host pid", 10, || {
        read_pid(&claude_pid_file).filter(|&p| p != claude_steward_pid && pid_alive(p))
    });
    wait_until("old claude steward pid dead", 10, || {
        (!pid_alive(claude_steward_pid)).then_some(())
    });
    assert!(pid_alive(claude_host_pid));

    let claude_host_settings: Value =
        serde_json::from_str(&fs::read_to_string(home.join(".claude/settings.json")).unwrap())
            .unwrap();
    assert!(
        claude_host_settings.get("sandbox").is_none(),
        "Claude Host must lift sandbox: {claude_host_settings}"
    );
    assert!(
        claude_host_settings.get("permissions").is_none(),
        "Claude Host must lift file-tool deny list: {claude_host_settings}"
    );
    let host_guard_cmd = claude_host_settings["hooks"]["PreToolUse"][0]["hooks"][0]["command"]
        .as_str()
        .unwrap();
    assert!(
        host_guard_cmd.contains("hook moss-guard --mode host --home"),
        "{host_guard_cmd}"
    );

    // 3. Switch backend to AGY (still Host mode) -> verify AGY Host settings & no `--sandbox`.
    let set_agy = moss_cmd(&w)
        .args(["config", "set", "moss.backend", "agy"])
        .output()
        .unwrap();
    assert!(set_agy.status.success(), "{set_agy:?}");

    wait_until("AGY Host running", 20, || {
        let st = status_json(&w, &[]);
        (st["running"] == true && st["backend"] == "agy" && st["mode"] == "host").then_some(())
    });
    let agy_host_pid = wait_until("agy host pid", 10, || {
        read_pid(&agy_pid_file).filter(|&p| pid_alive(p))
    });
    wait_until("claude host pid dead", 10, || {
        (!pid_alive(claude_host_pid)).then_some(())
    });

    let agy_host_settings: Value =
        serde_json::from_str(&fs::read_to_string(home.join(".agents/settings.json")).unwrap())
            .unwrap();
    assert_eq!(agy_host_settings["enableTerminalSandbox"], false);
    assert_eq!(agy_host_settings["allowNonWorkspaceAccess"], true);
    assert_eq!(agy_host_settings["toolPermission"], "always-proceed");
    let agy_host_hooks: Value =
        serde_json::from_str(&fs::read_to_string(home.join(".agents/hooks.json")).unwrap())
            .unwrap();
    assert!(
        agy_host_hooks["cc-moss-moss"]["PreToolUse"][0]["hooks"][0]["command"]
            .as_str()
            .unwrap()
            .contains("hook moss-guard --agent agy --mode host --home")
    );
    let agy_host_argv: Vec<String> = fs::read_to_string(&agy_argv_file)
        .unwrap()
        .lines()
        .map(String::from)
        .collect();
    assert!(
        !agy_host_argv.iter().any(|a| a == "--sandbox"),
        "AGY Host must NOT pass --sandbox: {agy_host_argv:?}"
    );

    // 4. Flip `moss.mode = steward` via config ONLY -> AGY auto-restarts back to sandboxed Steward!
    let _ = fs::remove_file(&agy_pid_file);
    let _ = fs::remove_file(&agy_argv_file);
    let set_steward = moss_cmd(&w)
        .args(["config", "set", "moss.mode", "steward"])
        .output()
        .unwrap();
    assert!(set_steward.status.success(), "{set_steward:?}");

    wait_until("AGY Steward auto-restart", 20, || {
        let st = status_json(&w, &[]);
        (st["running"] == true && st["backend"] == "agy" && st["mode"] == "steward").then_some(())
    });
    let agy_steward_pid = wait_until("new agy steward pid", 10, || {
        read_pid(&agy_pid_file).filter(|&p| p != agy_host_pid && pid_alive(p))
    });
    wait_until("old agy host pid dead", 10, || {
        (!pid_alive(agy_host_pid)).then_some(())
    });
    assert!(pid_alive(agy_steward_pid));

    let agy_steward_settings: Value =
        serde_json::from_str(&fs::read_to_string(home.join(".agents/settings.json")).unwrap())
            .unwrap();
    assert_eq!(agy_steward_settings["enableTerminalSandbox"], true);
    assert_eq!(agy_steward_settings["allowNonWorkspaceAccess"], false);
    assert_eq!(agy_steward_settings["toolPermission"], "proceed-in-sandbox");
    assert!(agy_steward_settings["permissions"]["deny"]
        .as_array()
        .unwrap()
        .contains(&json!("mcp(*)")));
    let agy_steward_argv: Vec<String> = fs::read_to_string(&agy_argv_file)
        .unwrap()
        .lines()
        .map(String::from)
        .collect();
    assert_eq!(
        agy_steward_argv.first().map(String::as_str),
        Some("--sandbox"),
        "AGY Steward must pass --sandbox: {agy_steward_argv:?}"
    );
}

#[test]
fn fresh_device_missing_agents_status_is_fast_and_reports_clear_error() {
    let w = World::new("moss-missing-agents");

    // 1. Fresh device: neither agent installed, Moss off -> `moss status --json`
    //    succeeds quickly (<2s) and never fails.
    fs::write(w.config_path(), "[moss]\nenabled = false\n").unwrap();
    let start = Instant::now();
    let st = status_json(
        &w,
        &[
            ("CC_MOSS_CLAUDE_BIN", "claude-missing-for-test"),
            ("CC_MOSS_AGY_BIN", "agy-missing-for-test"),
        ],
    );
    let elapsed = start.elapsed();
    assert!(
        elapsed < Duration::from_secs(2),
        "moss status --json stalled on fresh device: {elapsed:?}"
    );
    assert_eq!(st["enabled"], false);
    assert_eq!(st["running"], false);

    // 2. Moss enabled with missing Claude Code -> clear assistant-named error,
    //    no raw ENOENT, backed off cleanly.
    fs::write(
        w.config_path(),
        "[moss]\nenabled = true\nbackend = \"claude\"\n",
    )
    .unwrap();
    let _d = Daemon(
        moss_cmd(&w)
            .env("CC_MOSS_CLAUDE_BIN", "claude-missing-for-test")
            .env("CC_MOSS_AGY_BIN", "agy-missing-for-test")
            .env("CC_MOSS_LANG", "en")
            .args(["daemon", "run"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn daemon"),
    );

    let claude_err = wait_until("Claude missing error", 10, || {
        let st = status_json(&w, &[]);
        st["last_error"].as_str().map(String::from)
    });
    assert!(
        claude_err.contains("Claude Code") && claude_err.contains("was not found"),
        "unexpected missing-claude error: {claude_err}"
    );
    assert!(
        !claude_err.contains("No such file or directory"),
        "must not leak raw ENOENT: {claude_err}"
    );

    // 3. Switch backend to AGY (also missing) -> `moss restart` fails cleanly
    //    naming Antigravity rather than Claude Code or raw ENOENT.
    fs::write(
        w.config_path(),
        "[moss]\nenabled = true\nbackend = \"agy\"\n",
    )
    .unwrap();
    let restart_out = moss_cmd(&w)
        .env("CC_MOSS_CLAUDE_BIN", "claude-missing-for-test")
        .env("CC_MOSS_AGY_BIN", "agy-missing-for-test")
        .env("CC_MOSS_LANG", "en")
        .args(["moss", "restart"])
        .output()
        .unwrap();
    assert!(!restart_out.status.success());
    let stderr = String::from_utf8_lossy(&restart_out.stderr);
    assert!(
        stderr.contains("Antigravity") && stderr.contains("was not found"),
        "unexpected missing-agy error: {stderr}"
    );
    assert!(
        !stderr.contains("Claude Code"),
        "missing-agy error must not blame Claude Code: {stderr}"
    );
}
