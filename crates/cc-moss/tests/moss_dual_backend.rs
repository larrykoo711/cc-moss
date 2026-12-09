//! Isolated end-to-end and CLI tests for T2.1: daemon Moss strictly mutually
//! exclusive dual-backend (`claude` XOR `agy`) with auto-restart, shared memory
//! preservation, AGY `moss-guard` / `moss-stop` wire contract, canonicalized
//! Steward `settings.json`, and `moss status --json` (`backend` & `mode`).
//!
//! Every test runs against a temporary `HOME`, temporary `CC_MOSS_STATE_DIR`,
//! fake `claude`/`agy` scripts, and an isolated tmux socket destroyed on drop.

mod common;

use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

use common::{bin, World};
use serde_json::{json, Value};

struct Daemon(Child);

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn write_executable(path: &Path, script: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, script).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn moss_cmd(w: &World, fake_claude: &Path, fake_agy: &Path) -> Command {
    common::debug_only();
    let mut cmd = w.cc_moss();
    cmd.env("CC_MOSS_CLAUDE_BIN", fake_claude)
        .env("CC_MOSS_AGY_BIN", fake_agy)
        .env("CC_MOSS_MOSS_SOCKET", &w.socket)
        .env("CC_MOSS_MOSS_CHECK_MS", "200")
        .env("CC_MOSS_MOSS_STEPS_MS", "300,600")
        .env("CC_MOSS_DAEMON_HEARTBEAT_MS", "500")
        .env("CC_MOSS_STARTUP_GRACE_MS", "150");
    cmd
}

fn status_json(w: &World, fake_claude: &Path, fake_agy: &Path) -> Value {
    let out = moss_cmd(w, fake_claude, fake_agy)
        .args(["moss", "status", "--json"])
        .output()
        .unwrap();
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

fn run_agy_guard(home: &Path, extra_args: &[&str], stdin: &str) -> Output {
    let mut cmd = bin();
    cmd.args(["hook", "moss-guard", "--agent", "agy"]);
    if extra_args.is_empty() {
        cmd.arg("--home").arg(home);
    } else {
        cmd.args(extra_args);
    }
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().expect("spawn moss-guard --agent agy");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stdin.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

/// Mutation red signal #1:
/// Switching `moss.backend` stops the old backend before starting the new one,
/// swaps `.claude/` <-> `.agents/` (and `CLAUDE.md` <-> `AGENTS.md`) exclusively,
/// and preserves `IDENTITY.md`, `SOUL.md`, `USER.md`, `journal/`, `memory/`, and `chat.jsonl`.
#[test]
fn moss_backend_switch_is_mutually_exclusive_and_preserves_shared_memory() {
    let w = World::new("moss-dual");
    let claude_pid_file = w.path("claude.pid");
    let agy_pid_file = w.path("agy.pid");
    let agy_argv_file = w.path("agy.argv");
    let fake_claude = make_fake_claude(&w, &claude_pid_file);
    let fake_agy = make_fake_agy(&w, &agy_pid_file, &agy_argv_file);

    let _daemon = Daemon(
        moss_cmd(&w, &fake_claude, &fake_agy)
            .args(["daemon", "run"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn daemon"),
    );

    // 1. Default backend is Claude.
    wait_until("Claude Moss to start", 15, || {
        let st = status_json(&w, &fake_claude, &fake_agy);
        (st["running"] == true && st["backend"] == "claude").then_some(())
    });
    let claude_pid = wait_until("claude pid recorded", 10, || read_pid(&claude_pid_file));
    assert!(pid_alive(claude_pid), "claude process should be running");

    let home = w.state().join("moss");
    assert!(home.join(".claude/settings.json").is_file());
    assert!(home.join("CLAUDE.md").is_file());
    assert!(!home.join(".agents").exists());
    assert!(!home.join("AGENTS.md").exists());

    // Populate shared persona, journal, memory, and chat history.
    let shared_files = [
        ("IDENTITY.md", "# Identity\nName: Moss Prime\n"),
        ("SOUL.md", "# Soul\nCalm and steady.\n"),
        ("USER.md", "# User\nPrefers concise answers.\n"),
        ("journal/2026-12-01.md", "- Checked all sessions.\n"),
        ("memory/projects.md", "- Main workspace lives here.\n"),
        (
            "chat.jsonl",
            "{\"schema\":1,\"id\":\"1\",\"at\":\"2026-12-01T00:00:00Z\",\"from\":\"you\",\"text\":\"hi\"}\n",
        ),
    ];
    for (rel, body) in shared_files {
        let p = home.join(rel);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&p, body).unwrap();
    }

    // 2. Switch config to AGY and run `cc-moss moss restart`.
    let set = moss_cmd(&w, &fake_claude, &fake_agy)
        .args(["config", "set", "moss.backend", "agy"])
        .output()
        .unwrap();
    assert!(set.status.success(), "{set:?}");

    let restart = moss_cmd(&w, &fake_claude, &fake_agy)
        .args(["moss", "restart"])
        .output()
        .unwrap();
    assert!(restart.status.success(), "moss restart failed: {restart:?}");

    // Wait for the post-restart live AGY process (daemon Looker may also race to
    // switch right after `config set`, so filter on an actually-alive PID).
    let agy_pid = wait_until("live agy pid recorded", 10, || {
        read_pid(&agy_pid_file).filter(|&pid| pid_alive(pid))
    });
    wait_until("old claude pid dead", 10, || {
        (!pid_alive(claude_pid)).then_some(())
    });
    assert!(pid_alive(agy_pid), "agy process should be running");

    // Verify strictly 1 live pane on Moss's tmux socket.
    let panes = w.tmux(&["list-panes", "-a", "-F", "#{pane_id}|#{@cc-moss-role}"]);
    let moss_panes: Vec<_> = panes.lines().filter(|l| l.ends_with("|moss")).collect();
    assert_eq!(
        moss_panes.len(),
        1,
        "must have exactly 1 moss pane: {panes}"
    );

    // Verify AGY launch arguments: --sandbox --settings <canonical>, no --session-id.
    let agy_argv: Vec<String> = fs::read_to_string(&agy_argv_file)
        .unwrap()
        .lines()
        .map(String::from)
        .collect();
    assert_eq!(agy_argv.first().map(String::as_str), Some("--sandbox"));
    assert_eq!(agy_argv.get(1).map(String::as_str), Some("--settings"));
    let expected_settings = home
        .canonicalize()
        .unwrap()
        .join(".agents/settings.json")
        .to_string_lossy()
        .into_owned();
    assert_eq!(agy_argv.get(2), Some(&expected_settings), "{agy_argv:?}");
    assert!(
        !agy_argv.iter().any(|a| a == "--session-id"),
        "agy must not receive --session-id: {agy_argv:?}"
    );

    // Verify mutually exclusive home layout: .agents/ present, .claude/ gone.
    assert!(home.join(".agents/hooks.json").is_file());
    assert!(home.join(".agents/settings.json").is_file());
    assert!(home.join("AGENTS.md").is_file());
    assert!(!home.join(".claude").exists(), ".claude must be removed");
    assert!(
        !home.join("CLAUDE.md").exists(),
        "CLAUDE.md must be removed"
    );

    // Verify shared user files are byte-for-byte intact.
    for (rel, body) in shared_files {
        assert_eq!(fs::read_to_string(home.join(rel)).unwrap(), body, "{rel}");
    }

    let st_agy = status_json(&w, &fake_claude, &fake_agy);
    assert_eq!(st_agy["running"], true);
    assert_eq!(st_agy["backend"], "agy");
    assert_eq!(st_agy["mode"], "steward");

    // 3. Switch back to Claude via config ONLY (daemon Looker must detect drift
    // and auto-restart exclusively without needing manual `moss restart`).
    let _ = fs::remove_file(&claude_pid_file);
    let set_back = moss_cmd(&w, &fake_claude, &fake_agy)
        .args(["config", "set", "moss.backend", "claude"])
        .output()
        .unwrap();
    assert!(set_back.status.success(), "{set_back:?}");

    wait_until("daemon to auto-switch back to Claude", 15, || {
        let st = status_json(&w, &fake_claude, &fake_agy);
        (st["running"] == true && st["backend"] == "claude").then_some(())
    });
    let new_claude_pid = wait_until("new claude pid recorded", 10, || read_pid(&claude_pid_file));
    wait_until("old agy pid dead", 10, || {
        (!pid_alive(agy_pid)).then_some(())
    });
    assert!(pid_alive(new_claude_pid));

    // Verify .claude/ is back and .agents/ is completely gone.
    assert!(home.join(".claude/settings.json").is_file());
    assert!(home.join("CLAUDE.md").is_file());
    assert!(!home.join(".agents").exists(), ".agents must be removed");
    assert!(
        !home.join("AGENTS.md").exists(),
        "AGENTS.md must be removed"
    );

    // Shared memory/journal/persona/chat STILL byte-for-byte intact.
    for (rel, body) in shared_files {
        assert_eq!(fs::read_to_string(home.join(rel)).unwrap(), body, "{rel}");
    }
}

/// Mutation red signal #2:
/// AGY `moss-guard` Allow outputs strictly 0 bytes (empty stdout) and exits 0;
/// Deny and fail-closed errors output `{"decision":"deny","reason":...}` and exit 0.
/// AGY `moss-stop` marks stop and outputs `"{}\n"`.
#[test]
fn agy_moss_guard_allow_is_empty_stdout_and_deny_is_json_decision() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("moss");
    fs::create_dir_all(&home).unwrap();

    // Allow: safe run_command -> exit 0, strictly 0 bytes stdout!
    for cmd_line in [
        "cat SESSIONS.md",
        "echo note >> journal/2026-12-01.md",
        "cc-moss ls --json",
    ] {
        let payload = json!({
            "hookEventName": "PreToolUse",
            "toolCall": {
                "id": "call_1",
                "name": "run_command",
                "args": { "CommandLine": cmd_line }
            }
        })
        .to_string();
        let out = run_agy_guard(&home, &[], &payload);
        assert!(out.status.success(), "{cmd_line}: {out:?}");
        assert!(
            out.stdout.is_empty(),
            "AGY moss-guard Allow MUST output 0 bytes (got {:?}) for {cmd_line}",
            String::from_utf8_lossy(&out.stdout)
        );
        assert!(out.stderr.is_empty(), "{out:?}");
    }

    // Deny: AGY file tools, MCP tools, ask_question, and protected file writes.
    let denied_payloads = [
        json!({
            "hookEventName": "PreToolUse",
            "toolCall": { "name": "read_file", "args": { "Path": "SESSIONS.md" } }
        }),
        json!({
            "hookEventName": "PreToolUse",
            "toolCall": { "name": "write_file", "args": { "Path": "journal/today.md", "Content": "x" } }
        }),
        json!({
            "hookEventName": "PreToolUse",
            "toolCall": { "name": "edit_file", "args": { "Path": "SOUL.md" } }
        }),
        json!({
            "hookEventName": "PreToolUse",
            "toolCall": { "name": "replace_file_content", "args": { "TargetFile": "SOUL.md" } }
        }),
        json!({
            "hookEventName": "PreToolUse",
            "toolCall": { "name": "mcp__fs__read_file", "args": { "path": "/etc/passwd" } }
        }),
        json!({
            "hookEventName": "PreToolUse",
            "toolCall": { "name": "run_command", "args": { "CommandLine": "echo x > AGENTS.md" } }
        }),
        json!({
            "hookEventName": "PreToolUse",
            "toolCall": { "name": "run_command", "args": { "CommandLine": "rm -rf .agents" } }
        }),
        json!({
            "hookEventName": "PreToolUse",
            "toolCall": { "name": "run_command", "args": { "CommandLine": "cc-moss moss say -- spoof" } }
        }),
    ];
    for payload in denied_payloads {
        let out = run_agy_guard(&home, &[], &payload.to_string());
        assert!(out.status.success(), "{payload}: {out:?}");
        let v: Value = serde_json::from_slice(&out.stdout)
            .unwrap_or_else(|e| panic!("deny stdout must be JSON ({e}): {out:?}"));
        assert_eq!(v["decision"], "deny", "{payload} -> {v}");
        assert!(
            v["reason"].as_str().is_some_and(|r| !r.is_empty()),
            "{payload} -> {v}"
        );
    }

    // Fail-closed: malformed JSON, empty input, missing toolCall, missing --home.
    for (extra_args, bad_stdin) in [
        (&[][..], "not json at all"),
        (&[][..], ""),
        (&[][..], "{}"),
        (
            &["--no-home"][..],
            r#"{"toolCall":{"name":"run_command","args":{"CommandLine":"ls"}}}"#,
        ),
    ] {
        let out = run_agy_guard(&home, extra_args, bad_stdin);
        assert!(out.status.success(), "{bad_stdin:?}: {out:?}");
        let v: Value = serde_json::from_slice(&out.stdout)
            .unwrap_or_else(|e| panic!("fail-closed stdout must be JSON ({e}): {out:?}"));
        assert_eq!(v["decision"], "deny", "{bad_stdin:?} -> {v}");
        assert!(v["reason"].as_str().is_some_and(|r| !r.is_empty()));
    }

    // AGY moss-stop records a stop marker and outputs `{}\n`.
    let stop_out = bin()
        .args(["hook", "moss-stop", "--agent", "agy", "--home"])
        .arg(&home)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(stop_out.status.success(), "{stop_out:?}");
    assert_eq!(String::from_utf8_lossy(&stop_out.stdout), "{}\n");
    let stops: Vec<_> = fs::read_dir(home.join("stop"))
        .unwrap()
        .filter_map(Result::ok)
        .collect();
    assert!(!stops.is_empty(), "moss-stop must write a stop marker");
}

/// Mutation red signal #3:
/// AGY Moss Steward `settings.json` canonicalizes the workspace path (even when
/// accessed through a symlink like macOS `/tmp` -> `/private/tmp`) and denies
/// `mcp(*)` plus private Claude, Gemini, and cc-moss state paths.
#[test]
fn agy_moss_settings_canonicalizes_home_and_denies_mcp_and_private_paths() {
    let dir = tempfile::tempdir().unwrap();
    let real_state = dir.path().join("real-state");
    fs::create_dir_all(&real_state).unwrap();
    let link_state = dir.path().join("link-state");
    std::os::unix::fs::symlink(&real_state, &link_state).unwrap();

    let custom_claude = dir.path().join("custom-claude");
    let custom_gemini = dir.path().join("custom-gemini");
    fs::create_dir_all(&custom_claude).unwrap();
    fs::create_dir_all(&custom_gemini).unwrap();

    let config_file = dir.path().join("config.toml");
    fs::write(&config_file, "[moss]\nenabled = false\nbackend = \"agy\"\n").unwrap();

    let out = bin()
        .env("HOME", dir.path())
        .env("CC_MOSS_STATE_DIR", &link_state)
        .env("CC_MOSS_CONFIG", &config_file)
        .env("CLAUDE_CONFIG_DIR", &custom_claude)
        .env("GEMINI_CONFIG_DIR", &custom_gemini)
        .args(["moss", "restart"])
        .output()
        .unwrap();
    assert!(out.status.success(), "moss restart failed: {out:?}");

    let canonical_state = real_state.canonicalize().unwrap();
    let canonical_home = canonical_state.join("moss");
    let settings_path = canonical_home.join(".agents/settings.json");
    assert!(
        settings_path.is_file(),
        "missing {}",
        settings_path.display()
    );

    let settings: Value =
        serde_json::from_str(&fs::read_to_string(&settings_path).unwrap()).unwrap();
    let trusted = settings["trustedWorkspaces"].as_array().unwrap();
    assert_eq!(
        trusted,
        &vec![Value::String(canonical_home.to_string_lossy().into_owned())],
        "trustedWorkspaces must hold canonical path, not symlink: {trusted:?}"
    );
    assert_ne!(
        trusted[0].as_str().unwrap(),
        link_state.join("moss").to_string_lossy(),
        "symlink path must have been canonicalized"
    );
    assert_eq!(settings["enableTerminalSandbox"], true);
    assert_eq!(settings["allowNonWorkspaceAccess"], false);
    assert_eq!(settings["toolPermission"], "proceed-in-sandbox");

    let deny = settings["permissions"]["deny"].as_array().unwrap();
    let canon_user_home = dir.path().canonicalize().unwrap();
    for required in [
        "mcp(*)".to_string(),
        format!("read_file({}/.claude)", canon_user_home.display()),
        format!("read_file({}/.claude.json)", canon_user_home.display()),
        format!("read_file({}/.gemini)", canon_user_home.display()),
        format!("read_file({}/registry.db)", canonical_state.display()),
        format!("read_file({}/registry.db-wal)", canonical_state.display()),
        format!("read_file({}/search.db)", canonical_state.display()),
        format!("read_file({}/daemon)", canonical_state.display()),
        format!("read_file({}/ask)", canonical_state.display()),
        format!("read_file({}/hook.log)", canonical_state.display()),
        format!(
            "read_file({})",
            custom_claude.canonicalize().unwrap().display()
        ),
        format!(
            "read_file({})",
            custom_gemini.canonicalize().unwrap().display()
        ),
    ] {
        assert!(
            deny.contains(&Value::String(required.clone())),
            "missing deny rule `{required}` in {deny:?}"
        );
    }
    for rule in deny.iter().filter_map(Value::as_str) {
        if let Some(inner) = rule
            .strip_prefix("read_file(")
            .and_then(|s| s.strip_suffix(')'))
        {
            assert!(
                inner.starts_with('/') && !inner.contains('*'),
                "AGY sandbox rejects non-absolute or glob read_file deny rules: {rule}"
            );
        }
    }

    // Verify .agents/hooks.json uses the canonical home path and flat Stop array.
    let hooks: Value = serde_json::from_str(
        &fs::read_to_string(canonical_home.join(".agents/hooks.json")).unwrap(),
    )
    .unwrap();
    let group = &hooks["cc-moss-moss"];
    assert_eq!(group["enabled"], true);
    assert_eq!(group["PreToolUse"][0]["matcher"], "*");
    let guard_cmd = group["PreToolUse"][0]["hooks"][0]["command"]
        .as_str()
        .unwrap();
    assert!(
        guard_cmd.contains(&canonical_home.to_string_lossy().into_owned()),
        "hooks.json must reference canonical home: {guard_cmd}"
    );
    let stop_cmd = group["Stop"][0]["command"].as_str().unwrap();
    assert!(
        stop_cmd.contains("hook moss-stop --agent agy --home"),
        "{stop_cmd}"
    );
}

/// Mutation red signal #4:
/// `cc-moss moss status --json` includes `backend` and `mode` fields matching
/// the `MossKit/MossStatus.swift` contract.
#[test]
fn moss_status_json_reports_backend_and_mode() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let config_file = dir.path().join("config.toml");

    let read_status = || -> Value {
        let out = bin()
            .env("HOME", dir.path())
            .env("CC_MOSS_STATE_DIR", &state)
            .env("CC_MOSS_CONFIG", &config_file)
            .args(["moss", "status", "--json"])
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        serde_json::from_slice(&out.stdout).expect("status is valid JSON")
    };

    // Default config: claude + steward.
    let initial = read_status();
    assert_eq!(initial["schema"], 1);
    assert_eq!(initial["backend"], "claude");
    assert_eq!(initial["mode"], "steward");

    // Update config to agy + host.
    for (k, v) in [("moss.backend", "agy"), ("moss.mode", "host")] {
        let out = bin()
            .env("HOME", dir.path())
            .env("CC_MOSS_STATE_DIR", &state)
            .env("CC_MOSS_CONFIG", &config_file)
            .args(["config", "set", k, v])
            .output()
            .unwrap();
        assert!(out.status.success(), "{k}={v}: {out:?}");
    }

    let updated = read_status();
    assert_eq!(updated["backend"], "agy");
    assert_eq!(updated["mode"], "host");
}
