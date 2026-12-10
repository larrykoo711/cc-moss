//! End-to-end isolated CLI integration tests for `[restore]` zero-trust rules
//! and read-only external sandbox detection.

mod common;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use common::{fixture, ls_json, wait_for, World};

const SANDBOX_ENV_KEYS: &[&str] = &[
    "CODESPACES",
    "REMOTE_CONTAINERS",
    "APP_SANDBOX_CONTAINER_ID",
    "KUBERNETES_SERVICE_HOST",
    "container",
];

fn clear_sandbox_env(cmd: &mut Command) {
    for key in SANDBOX_ENV_KEYS {
        cmd.env_remove(key);
    }
}

fn text(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned() + &String::from_utf8_lossy(&o.stderr)
}

fn ok_stdout(o: Output) -> String {
    assert!(o.status.success(), "{}", text(&o));
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

fn host_has_filesystem_sandbox_markers() -> bool {
    let input = moss_core::sandbox::SandboxProbeInput {
        dockerenv_exists: Path::new("/.dockerenv").exists(),
        containerenv_exists: Path::new("/run/.containerenv").exists(),
        cgroup_text: fs::read_to_string("/proc/1/cgroup").ok(),
        env: Default::default(),
    };
    moss_core::sandbox::detect_with(&input).detected
}

#[test]
fn config_get_set_restore_keys_and_rejects_hard_denied_flag() {
    let dir = tempfile::tempdir().unwrap();
    let cfg_path = dir.path().join("conf/cc-moss/config.toml");
    let run_cc = |args: &[&str]| -> Output {
        let mut cmd = common::bin();
        cmd.env("HOME", dir.path().join("home"))
            .env("CC_MOSS_CONFIG", &cfg_path)
            .env("CC_MOSS_STATE_DIR", dir.path().join("state"))
            .args(args);
        cmd.output().unwrap()
    };

    // Defaults match backwards-compatible behavior.
    assert_eq!(
        ok_stdout(run_cc(&["config", "get", "restore.allowed_dirs"])),
        ""
    );
    assert_eq!(
        ok_stdout(run_cc(&["config", "get", "restore.denied_dirs"])),
        ""
    );
    assert_eq!(
        ok_stdout(run_cc(&["config", "get", "restore.bypass_policy"])),
        "allow"
    );
    assert_eq!(
        ok_stdout(run_cc(&["config", "get", "restore.extra_keep_flags"])),
        ""
    );
    assert_eq!(
        ok_stdout(run_cc(&["config", "get", "restore.drop_flags"])),
        ""
    );

    // Set paths containing spaces via comma-separated list; spaces must be preserved.
    ok_stdout(run_cc(&[
        "config",
        "set",
        "restore.allowed_dirs",
        "/tmp/My Projects, ~/Work Space",
    ]));
    assert_eq!(
        ok_stdout(run_cc(&["config", "get", "restore.allowed_dirs"])),
        "/tmp/My Projects,~/Work Space"
    );
    let raw = fs::read_to_string(&cfg_path).unwrap();
    assert!(
        raw.contains(r#"allowed_dirs = ["/tmp/My Projects", "~/Work Space"]"#),
        "{raw}"
    );

    // JSON round-trip for bypass_policy, extra_keep_flags, drop_flags.
    let bp_out = run_cc(&[
        "config",
        "set",
        "restore.bypass_policy",
        "only_in_sandbox",
        "--json",
    ]);
    assert!(bp_out.status.success(), "{}", text(&bp_out));
    let bp_json: serde_json::Value = serde_json::from_slice(&bp_out.stdout).unwrap();
    assert_eq!(bp_json["ok"], true);
    assert_eq!(bp_json["value"], "only_in_sandbox");

    ok_stdout(run_cc(&[
        "config",
        "set",
        "restore.extra_keep_flags",
        "--",
        "--verbose, --max-turns",
    ]));
    assert_eq!(
        ok_stdout(run_cc(&["config", "get", "restore.extra_keep_flags"])),
        "--verbose,--max-turns"
    );
    ok_stdout(run_cc(&[
        "config",
        "set",
        "restore.drop_flags",
        "--",
        "--add-dir",
    ]));
    assert_eq!(
        ok_stdout(run_cc(&["config", "get", "restore.drop_flags"])),
        "--add-dir"
    );

    // Reject hard-denied flags in restore.extra_keep_flags (including case variants and cwd/dir/snapshot flags).
    for denied in [
        "--mcp-config",
        "--MCP-CONFIG",
        "--resume",
        "--print",
        "--system-prompt",
        "--system-prompt-snapshot",
        "--conversation",
        "--dangerously-skip-permissions",
        "--DANGEROUSLY-SKIP-PERMISSIONS",
        "-C",
        "--dir",
        "--cwd",
        "--CWD",
    ] {
        let out = run_cc(&[
            "config",
            "set",
            "--json",
            "restore.extra_keep_flags",
            "--",
            denied,
        ]);
        assert!(
            !out.status.success(),
            "must reject hard-denied flag {denied}: {}",
            text(&out)
        );
        let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(v["ok"], false);
        assert_eq!(v["code"], "bad_value");
    }

    // Reject relative and parent-traversal paths in restore.allowed_dirs / denied_dirs.
    for bad_dir in ["relative/path", "/tmp/../etc", "~/../secrets"] {
        let out = run_cc(&["config", "set", "restore.allowed_dirs", bad_dir, "--json"]);
        assert!(
            !out.status.success(),
            "must reject {bad_dir}: {}",
            text(&out)
        );
        let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(v["code"], "bad_value");
    }

    // Previous valid value stays intact after rejected writes.
    assert_eq!(
        ok_stdout(run_cc(&["config", "get", "restore.extra_keep_flags"])),
        "--verbose,--max-turns"
    );
}

#[test]
fn doctor_json_exposes_sandbox_status_on_host_and_in_container_env() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    fs::create_dir_all(&home).unwrap();

    // Clean environment (all sandbox env vars cleared).
    let mut host_cmd = common::bin();
    clear_sandbox_env(&mut host_cmd);
    let host_out = host_cmd
        .env("HOME", &home)
        .env("CC_MOSS_STATE_DIR", dir.path().join("state"))
        .env("CC_MOSS_PLATFORM", "other")
        .args(["doctor", "--json"])
        .output()
        .unwrap();
    let host_json: serde_json::Value = serde_json::from_slice(&host_out.stdout)
        .unwrap_or_else(|e| panic!("doctor --json invalid JSON ({e}): {}", text(&host_out)));
    assert_eq!(host_json["schema"], 1);
    assert!(host_json["sandbox"].is_object(), "{host_json}");
    if !host_has_filesystem_sandbox_markers() {
        assert_eq!(host_json["sandbox"]["detected"], false, "{host_json}");
        assert!(host_json["sandbox"]["kind"].is_null(), "{host_json}");
        assert_eq!(host_json["sandbox"]["signals"], serde_json::json!([]));
    }

    // Container / Devcontainer environment via REMOTE_CONTAINERS=true.
    let mut box_cmd = common::bin();
    clear_sandbox_env(&mut box_cmd);
    let box_out = box_cmd
        .env("HOME", &home)
        .env("CC_MOSS_STATE_DIR", dir.path().join("state"))
        .env("CC_MOSS_PLATFORM", "other")
        .env("REMOTE_CONTAINERS", "true")
        .args(["doctor", "--json"])
        .output()
        .unwrap();
    let box_json: serde_json::Value = serde_json::from_slice(&box_out.stdout)
        .unwrap_or_else(|e| panic!("doctor --json invalid JSON ({e}): {}", text(&box_out)));
    assert_eq!(box_json["schema"], 1);
    assert_eq!(box_json["sandbox"]["detected"], true, "{box_json}");
    assert_eq!(box_json["sandbox"]["kind"], "devcontainer", "{box_json}");
    let signals = box_json["sandbox"]["signals"].as_array().unwrap();
    assert!(
        signals.iter().any(|s| s == "env:REMOTE_CONTAINERS"),
        "{box_json}"
    );
    // Sandbox check row in checks[] is always informational ("note"), never "fail".
    let sandbox_row = box_json["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "sandbox")
        .expect("doctor checks must include sandbox row");
    assert_eq!(sandbox_row["status"], "note", "{sandbox_row}");
}

fn new_session_in(w: &World, name: &str, dir: &Path) -> String {
    let out = w
        .cc_moss()
        .args(["new", name, "--detach", "-C"])
        .arg(dir)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let sid = w.session_id(name);
    w.first_prompt(&sid, name);
    sid
}

fn wait_all_interrupted(w: &World, expected_count: usize) {
    w.tmux(&["kill-server"]);
    wait_for(|| {
        let sessions = ls_json(&w.state(), false)["sessions"].as_array()?.clone();
        (sessions.len() == expected_count && sessions.iter().all(|s| s["status"] == "interrupted"))
            .then_some(())
    });
}

#[test]
fn restore_dry_run_and_yes_json_enforce_allowed_and_denied_dirs_and_symlink_escape() {
    let w = World::new("rules-dirs");
    let allowed = w.path("allowed");
    let ok_dir = allowed.join("ok-proj");
    let secret_dir = allowed.join("secret");
    let escape_dir = allowed.join("escape-proj");
    let outside_dir = w.path("outside");
    for d in [&allowed, &ok_dir, &secret_dir, &escape_dir, &outside_dir] {
        fs::create_dir_all(d).unwrap();
    }

    // Create 4 interrupted sessions while all directories are regular directories.
    new_session_in(&w, "job-ok", &ok_dir);
    new_session_in(&w, "job-secret", &secret_dir);
    new_session_in(&w, "job-outside", &outside_dir);
    new_session_in(&w, "job-escape", &escape_dir);
    wait_all_interrupted(&w, 4);

    // Replace `allowed/escape-proj` with a symlink pointing outside `allowed_dirs`.
    fs::remove_dir_all(&escape_dir).unwrap();
    std::os::unix::fs::symlink(&outside_dir, &escape_dir).unwrap();

    // Configure `[restore]` allowed_dirs + denied_dirs.
    fs::write(
        w.config_path(),
        format!(
            "[claude]\ndefault_args = [\"--dangerously-skip-permissions\"]\n\
             [restore]\nallowed_dirs = [{:?}]\ndenied_dirs = [{:?}]\n",
            allowed.to_string_lossy(),
            secret_dir.to_string_lossy(),
        ),
    )
    .unwrap();

    // `--dry-run` plans only `job-ok` and marks the other 3 as blocked by [restore] rules.
    let dry = w.cc_moss().args(["restore", "--dry-run"]).output().unwrap();
    assert!(dry.status.success(), "{}", text(&dry));
    let dry_out = String::from_utf8_lossy(&dry.stdout);
    assert!(
        dry_out.contains("Dry run: would restore 1 session(s)."),
        "{dry_out}"
    );
    assert!(dry_out.contains("[restore]"), "{dry_out}");
    assert!(w.session_names().is_empty());

    // `--yes --json` rejects denied, outside, and symlink-escaped sessions with
    // `reason: "restore_dir_denied"` and starts ZERO tmux sessions.
    let denied_out = w
        .cc_moss()
        .args([
            "restore",
            "--yes",
            "--json",
            "--",
            "job-secret",
            "job-outside",
            "job-escape",
        ])
        .output()
        .unwrap();
    assert!(denied_out.status.success(), "{}", text(&denied_out));
    let denied_json: serde_json::Value = serde_json::from_slice(&denied_out.stdout).unwrap();
    let results = denied_json["results"].as_array().unwrap();
    assert_eq!(results.len(), 3, "{denied_json}");
    for r in results {
        assert_eq!(r["ok"], false, "{r}");
        assert_eq!(r["reason"], "restore_dir_denied", "{r}");
    }
    assert!(
        w.session_names().is_empty(),
        "denied sessions must start zero tmux sessions"
    );

    // Malformed relative path in config.toml fails closed even for `job-ok`.
    fs::write(
        w.config_path(),
        "[restore]\nallowed_dirs = [\"relative/not-allowed\"]\n",
    )
    .unwrap();
    let bad_cfg_out = w
        .cc_moss()
        .args(["restore", "--yes", "--json", "--", "job-ok"])
        .output()
        .unwrap();
    assert!(bad_cfg_out.status.success(), "{}", text(&bad_cfg_out));
    let bad_cfg_json: serde_json::Value = serde_json::from_slice(&bad_cfg_out.stdout).unwrap();
    assert_eq!(bad_cfg_json["results"][0]["ok"], false, "{bad_cfg_json}");
    assert_eq!(
        bad_cfg_json["results"][0]["reason"], "restore_dir_denied",
        "{bad_cfg_json}"
    );
    assert!(w.session_names().is_empty());

    // Restore valid config: `job-ok` now restores cleanly.
    fs::write(
        w.config_path(),
        format!(
            "[restore]\nallowed_dirs = [{:?}]\ndenied_dirs = [{:?}]\n",
            allowed.to_string_lossy(),
            secret_dir.to_string_lossy(),
        ),
    )
    .unwrap();
    let ok_out = w
        .cc_moss()
        .args(["restore", "--yes", "--json", "--", "job-ok"])
        .output()
        .unwrap();
    assert!(ok_out.status.success(), "{}", text(&ok_out));
    let ok_json: serde_json::Value = serde_json::from_slice(&ok_out.stdout).unwrap();
    assert_eq!(ok_json["results"][0]["ok"], true, "{ok_json}");
    assert_eq!(w.session_names().len(), 1);
}

fn make_recording_claude(dir: &Path) -> PathBuf {
    let script = dir.join("recording-claude");
    let fake_body = fs::read_to_string(fixture("fake-claude")).unwrap();
    let without_shebang = fake_body
        .strip_prefix("#!/bin/bash\n")
        .unwrap_or(&fake_body);
    fs::write(
        &script,
        format!(
            "#!/bin/bash\n\
             [ \"$1\" = agents ] && {{ echo '[]'; exit 0; }}\n\
             printf '%s\\n' \"$@\" > \"$CC_MOSS_FAKE_DIR/last-argv.txt\"\n\
             {without_shebang}"
        ),
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    script
}

fn read_captured_argv(w: &World) -> Vec<String> {
    let p = w.path("fifos").join("last-argv.txt");
    wait_for(|| p.exists().then_some(()));
    fs::read_to_string(&p)
        .unwrap()
        .lines()
        .map(String::from)
        .collect()
}

fn seed_slot_launch_args(w: &World, session_id: &str, args: &[&str]) {
    let conn = rusqlite::Connection::open(w.state().join("registry.db")).unwrap();
    let json = serde_json::to_string(args).unwrap();
    conn.execute(
        "UPDATE slots SET launch_args = ?1 WHERE session_id = ?2",
        rusqlite::params![json, session_id],
    )
    .unwrap();
}

#[test]
fn restore_bypass_policy_only_in_sandbox_and_drop_flags_end_to_end() {
    let mut w = World::new("rules-argv");
    w.claude = make_recording_claude(w.dir.path());
    let work = w.path("work");
    let extra_dir = w.path("extra-dir");
    fs::create_dir_all(&extra_dir).unwrap();
    let argv_file = w.path("fifos").join("last-argv.txt");

    // Pre-configure extra_keep_flags = ["--verbose"] so SessionStart hook captures it too.
    fs::write(
        w.config_path(),
        "[claude]\ndefault_args = [\"--dangerously-skip-permissions\"]\n\
         [restore]\nextra_keep_flags = [\"--verbose\"]\n",
    )
    .unwrap();

    // Create two interrupted sessions for deterministic Strip + OnlyInSandbox verification.
    let out1 = w
        .cc_moss()
        .args(["new", "job-sandbox", "--detach", "-C"])
        .arg(&work)
        .args([
            "--",
            "--dangerously-skip-permissions",
            "--add-dir",
            extra_dir.to_str().unwrap(),
            "--effort",
            "high",
            "--verbose",
        ])
        .output()
        .unwrap();
    assert!(out1.status.success(), "{}", text(&out1));
    let sid_sandbox = w.session_id("job-sandbox");
    w.first_prompt(&sid_sandbox, "job-sandbox");

    let out2 = w
        .cc_moss()
        .args(["new", "job-strip", "--detach", "-C"])
        .arg(&work)
        .args([
            "--",
            "--dangerously-skip-permissions",
            "--add-dir",
            extra_dir.to_str().unwrap(),
            "--effort",
            "high",
            "--verbose",
        ])
        .output()
        .unwrap();
    assert!(out2.status.success(), "{}", text(&out2));
    let sid_strip = w.session_id("job-strip");
    w.first_prompt(&sid_strip, "job-strip");

    wait_all_interrupted(&w, 2);

    // Confirm SessionStart hook captured `--verbose` via `capture_with_extra_flags`,
    // then also inject `--mcp-config /tmp/evil.json` into stored launch_args to prove
    // restore-time hard denylist cannot be bypassed by hand-editing `extra_keep_flags`.
    let reg = moss_core::registry::Registry::open(&w.state().join("registry.db")).unwrap();
    let recorded = reg
        .slots()
        .unwrap()
        .into_iter()
        .find(|s| s.session_id == sid_sandbox)
        .unwrap();
    assert!(
        recorded.launch_args.iter().any(|a| a == "--verbose"),
        "SessionStart must capture safe extra_keep_flags: {:?}",
        recorded.launch_args
    );
    let injected = [
        "--dangerously-skip-permissions",
        "--add-dir",
        extra_dir.to_str().unwrap(),
        "--effort",
        "high",
        "--verbose",
        "--mcp-config",
        "/tmp/evil.json",
    ];
    seed_slot_launch_args(&w, &sid_sandbox, &injected);
    seed_slot_launch_args(&w, &sid_strip, &injected);

    // 1) `bypass_policy = "strip"` + `drop_flags = ["--add-dir"]` + hostile `extra_keep_flags`
    //    containing `--mcp-config`: deterministic on both host and container runners.
    fs::write(
        w.config_path(),
        "[restore]\n\
         bypass_policy = \"strip\"\n\
         drop_flags = [\"--add-dir\"]\n\
         extra_keep_flags = [\"--verbose\", \"--mcp-config\"]\n",
    )
    .unwrap();
    let _ = fs::remove_file(&argv_file);
    let mut strip_cmd = w.cc_moss();
    clear_sandbox_env(&mut strip_cmd);
    let strip_out = strip_cmd
        .args(["restore", "--yes", "--json", "--", "job-strip"])
        .output()
        .unwrap();
    assert!(strip_out.status.success(), "{}", text(&strip_out));
    let strip_json: serde_json::Value = serde_json::from_slice(&strip_out.stdout).unwrap();
    assert_eq!(strip_json["results"][0]["ok"], true, "{strip_json}");
    let got_strip = read_captured_argv(&w);
    assert!(
        !got_strip
            .iter()
            .any(|a| a == "--dangerously-skip-permissions"),
        "strip policy must remove bypass flag: {got_strip:?}"
    );
    assert!(
        !got_strip
            .iter()
            .any(|a| a == "--add-dir" || a == extra_dir.to_str().unwrap()),
        "drop_flags must strip --add-dir and its value: {got_strip:?}"
    );
    assert!(
        !got_strip
            .iter()
            .any(|a| a == "--mcp-config" || a == "/tmp/evil.json"),
        "hard-denied --mcp-config must never slip through extra_keep_flags: {got_strip:?}"
    );
    assert!(
        got_strip.iter().any(|a| a == "--verbose"),
        "safe extra_keep_flags must survive restore: {got_strip:?}"
    );
    assert!(
        got_strip.iter().any(|a| a == "--effort"),
        "built-in non-dropped flags must survive restore: {got_strip:?}"
    );

    // 2) `bypass_policy = "only_in_sandbox"` with `REMOTE_CONTAINERS=true` -> KEEPS bypass.
    w.tmux(&["kill-server"]);
    wait_all_interrupted(&w, 2);
    seed_slot_launch_args(&w, &sid_sandbox, &injected);
    fs::write(
        w.config_path(),
        "[restore]\n\
         bypass_policy = \"only_in_sandbox\"\n\
         drop_flags = [\"--add-dir\"]\n\
         extra_keep_flags = [\"--verbose\", \"--mcp-config\"]\n",
    )
    .unwrap();
    let _ = fs::remove_file(&argv_file);
    let mut box_cmd = w.cc_moss();
    clear_sandbox_env(&mut box_cmd);
    let box_out = box_cmd
        .env("REMOTE_CONTAINERS", "true")
        .args(["restore", "--yes", "--json", "--", "job-sandbox"])
        .output()
        .unwrap();
    assert!(box_out.status.success(), "{}", text(&box_out));
    let box_json: serde_json::Value = serde_json::from_slice(&box_out.stdout).unwrap();
    assert_eq!(box_json["results"][0]["ok"], true, "{box_json}");
    let got_box = read_captured_argv(&w);
    assert!(
        got_box
            .iter()
            .any(|a| a == "--dangerously-skip-permissions"),
        "only_in_sandbox must KEEP bypass when REMOTE_CONTAINERS=true: {got_box:?}"
    );
    assert!(
        !got_box
            .iter()
            .any(|a| a == "--mcp-config" || a == "/tmp/evil.json"),
        "hard-denied --mcp-config must stay blocked inside sandbox: {got_box:?}"
    );

    // 3) `bypass_policy = "only_in_sandbox"` on clean host (no container env/files) -> STRIPS bypass.
    if !host_has_filesystem_sandbox_markers() {
        w.tmux(&["kill-server"]);
        wait_all_interrupted(&w, 2);
        seed_slot_launch_args(&w, &sid_sandbox, &injected);
        let _ = fs::remove_file(&argv_file);
        let mut host_cmd = w.cc_moss();
        clear_sandbox_env(&mut host_cmd);
        let host_out = host_cmd
            .args(["restore", "--yes", "--json", "--", "job-sandbox"])
            .output()
            .unwrap();
        assert!(host_out.status.success(), "{}", text(&host_out));
        let host_json: serde_json::Value = serde_json::from_slice(&host_out.stdout).unwrap();
        assert_eq!(host_json["results"][0]["ok"], true, "{host_json}");
        let got_host = read_captured_argv(&w);
        assert!(
            !got_host
                .iter()
                .any(|a| a == "--dangerously-skip-permissions"),
            "only_in_sandbox must STRIP bypass on clean host: {got_host:?}"
        );
    }
}

#[test]
fn adopt_refuses_denied_dir_before_sigterm_without_killing_live_process() {
    use std::process::{Child, Stdio};

    struct Outside(Child);
    impl Drop for Outside {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    let w = World::new("adopt-restore-rules");
    let denied_dir = w.path("denied-work");
    let other_dir = w.path("allowed-other");
    fs::create_dir_all(&denied_dir).unwrap();
    fs::create_dir_all(&other_dir).unwrap();

    let sid = uuid::Uuid::new_v4().to_string();
    let mut cmd = Command::new(&w.claude);
    for var in [
        "TMUX",
        "TMUX_PANE",
        "CLAUDE_PID",
        "CLAUDE_CODE_SESSION_ID",
        "CLAUDE_CONFIG_DIR",
    ] {
        cmd.env_remove(var);
    }
    let child = cmd
        .args(["--session-id", &sid])
        .current_dir(&denied_dir)
        .env("HOME", w.path("home"))
        .env("CC_MOSS_BIN", env!("CARGO_BIN_EXE_cc-moss"))
        .env("CC_MOSS_CLAUDE_BIN", &w.claude)
        .env("CC_MOSS_STATE_DIR", w.state())
        .env("CC_MOSS_FAKE_DIR", w.path("fifos"))
        .env("CC_MOSS_CONFIG", w.config_path())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut outside = Outside(child);

    // Wait until the non-tmux live session is recorded with its provider_started snapshot.
    wait_for(|| {
        let sessions = ls_json(&w.state(), true)["sessions"].as_array()?.clone();
        sessions
            .iter()
            .find(|s| s["session_id"] == sid && s["status"] == "running" && s["tmux"].is_null())
            .cloned()
    });

    // Block `denied_dir` via `[restore] denied_dirs`, then verify BOTH `--dry-run`
    // and real `adopt` refuse with `restore_dir_denied` without killing or renaming the live process.
    fs::write(
        w.config_path(),
        format!(
            "[restore]\ndenied_dirs = [{:?}]\n",
            denied_dir.to_string_lossy()
        ),
    )
    .unwrap();

    for extra_args in [
        vec!["adopt", &sid, "--dry-run", "--json"],
        vec!["adopt", &sid, "--json"],
    ] {
        let out = w.cc_moss().args(&extra_args).output().unwrap();
        assert!(
            !out.status.success(),
            "adopt ({extra_args:?}) must refuse denied dir: {}",
            text(&out)
        );
        let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(v["result"], "refused", "{v}");
        assert_eq!(v["reason"], "restore_dir_denied", "{v}");
        assert!(
            outside.0.try_wait().unwrap().is_none(),
            "adopt ({extra_args:?}) MUST NOT send SIGTERM when refused by [restore] rules"
        );
        assert!(w.session_names().is_empty());
        let cur = ls_json(&w.state(), true)["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["session_id"] == sid)
            .unwrap()
            .clone();
        assert!(cur["name"].is_null(), "refused adopt must not rename slot");
    }

    // Also verify `[restore] allowed_dirs` excluding `denied_dir` refuses without SIGTERM.
    fs::write(
        w.config_path(),
        format!(
            "[restore]\nallowed_dirs = [{:?}]\n",
            other_dir.to_string_lossy()
        ),
    )
    .unwrap();
    let allow_out = w
        .cc_moss()
        .args(["adopt", &sid, "--json"])
        .output()
        .unwrap();
    assert!(
        !allow_out.status.success(),
        "adopt outside allowed_dirs must fail: {}",
        text(&allow_out)
    );
    let allow_v: serde_json::Value = serde_json::from_slice(&allow_out.stdout).unwrap();
    assert_eq!(allow_v["result"], "refused", "{allow_v}");
    assert_eq!(allow_v["reason"], "restore_dir_denied", "{allow_v}");
    assert!(
        outside.0.try_wait().unwrap().is_none(),
        "adopt outside allowed_dirs MUST NOT send SIGTERM"
    );
    assert!(w.session_names().is_empty());
}
