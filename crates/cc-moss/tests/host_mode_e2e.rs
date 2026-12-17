//! Integration tests for Workstream 1:
//! - `[host]` config keys via CLI (`host.prevent_sleep`, `host.auto_restore_on_boot`, `host.auto_restore_limit`)
//! - `cc-moss host check [--json]` & `cc-moss host tune --print`
//! - `cc-moss doctor` Host Readiness summary when `[moss] mode = "host"`
//! - Daemon `KeepAwake` lifecycle (`caffeinate` start/stop & `keep-awake.pid`)
//! - Daemon `BootRecovery` once-per-boot auto-recovery, limit enforcement, `last-boot-recovery.json`,
//!   and `pending-boot-notice.txt` for Slack Owner DM.

mod common;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Child, Stdio};
use std::time::{Duration, Instant};

use common::{dead_pid, World};
use serde_json::Value;

struct DaemonGuard(Child);

impl Drop for DaemonGuard {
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

fn wait_until<T>(what: &str, secs: u64, mut f: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(secs);
    loop {
        if let Some(v) = f() {
            return v;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn host_tune_prints_recommended_pmset_command_in_en_and_zh() {
    for (lang, expected_word) in [("en", "Recommended"), ("zh", "推荐电源配置")] {
        for args in [&["host", "tune", "--print"][..], &["host", "tune"][..]] {
            let out = common::bin()
                .env("CC_MOSS_LANG", lang)
                .args(args)
                .output()
                .unwrap();
            assert!(out.status.success(), "{out:?}");
            let stdout = String::from_utf8_lossy(&out.stdout);
            assert!(
                stdout.contains(
                    "sudo pmset -a sleep 0 disksleep 0 autorestart 1 womp 1 tcpkeepalive 1"
                ),
                "{stdout}"
            );
            assert!(stdout.contains(expected_word), "{stdout}");
            assert!(stdout.contains("tcpkeepalive 1"), "{stdout}");
        }
    }
}

#[test]
fn host_check_json_schema_and_doctor_host_readiness_line() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let state = dir.path().join("state");
    let cfg = dir.path().join("config.toml");
    fs::create_dir_all(home.join("Documents")).unwrap();
    fs::create_dir_all(home.join("Library/Safari")).unwrap();
    fs::write(
        &cfg,
        "[moss]\nmode = \"host\"\n[host]\nprevent_sleep = true\nauto_restore_on_boot = true\nauto_restore_limit = 6\n",
    )
    .unwrap();

    let out = common::bin()
        .env("HOME", &home)
        .env("CC_MOSS_STATE_DIR", &state)
        .env("CC_MOSS_CONFIG", &cfg)
        .args(["host", "check", "--json"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let v: Value = serde_json::from_slice(&out.stdout).expect("valid JSON");
    assert_eq!(v["schema"], 1);
    assert_eq!(v["mode"], "host");
    assert_eq!(v["prevent_sleep"], true);
    assert_eq!(v["caffeinate_active"], false);
    assert_eq!(v["auto_restore_on_boot"], true);
    assert_eq!(v["auto_restore_limit"], 6);
    assert_eq!(
        v["tune_command"],
        "sudo pmset -a sleep 0 disksleep 0 autorestart 1 womp 1 tcpkeepalive 1"
    );
    assert!(v["last_boot_recovery"].is_null(), "{v}");

    let checks = v["checks"].as_array().expect("checks array");
    let ids: Vec<&str> = checks.iter().filter_map(|c| c["id"].as_str()).collect();
    assert_eq!(
        ids,
        vec![
            "power",
            "keep_awake",
            "daemon_launchd",
            "filevault_autologin",
            "full_disk_access",
            "documents_access",
            "agents"
        ]
    );
    for c in checks {
        assert!(
            matches!(c["status"].as_str(), Some("ok" | "warn" | "unknown")),
            "{c}"
        );
        assert!(c["summary"].is_string(), "{c}");
        assert!(c["detail"].is_string(), "{c}");
    }

    // `doctor --json` includes `Host Readiness` in Host mode.
    let doc_host = common::bin()
        .env("HOME", &home)
        .env("CC_MOSS_STATE_DIR", &state)
        .env("CC_MOSS_CONFIG", &cfg)
        .args(["doctor", "--json"])
        .output()
        .unwrap();
    let doc_v: Value = serde_json::from_slice(&doc_host.stdout).expect("doctor json");
    let names: Vec<&str> = doc_v["checks"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|c| c["name"].as_str())
        .collect();
    assert!(
        names.contains(&"Host Readiness"),
        "expected Host Readiness in Host mode doctor: {names:?}"
    );

    // Switch back to Steward mode -> `doctor --json` omits `Host Readiness`.
    fs::write(&cfg, "[moss]\nmode = \"steward\"\n").unwrap();
    let doc_steward = common::bin()
        .env("HOME", &home)
        .env("CC_MOSS_STATE_DIR", &state)
        .env("CC_MOSS_CONFIG", &cfg)
        .args(["doctor", "--json"])
        .output()
        .unwrap();
    let doc_s: Value = serde_json::from_slice(&doc_steward.stdout).expect("doctor json");
    let names_s: Vec<&str> = doc_s["checks"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|c| c["name"].as_str())
        .collect();
    assert!(
        !names_s.contains(&"Host Readiness"),
        "Host Readiness must not show in Steward mode: {names_s:?}"
    );
}

#[test]
fn daemon_keep_awake_starts_stops_and_reports_in_host_check() {
    common::debug_only();
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let state = dir.path().join("state");
    let cfg = dir.path().join("config.toml");
    let fake_caffeinate = dir.path().join("fake-caffeinate");
    fs::create_dir_all(&home).unwrap();
    write_executable(&fake_caffeinate, "#!/bin/sh\nexec sleep 60\n");

    fs::write(
        &cfg,
        "[moss]\nenabled = false\n[host]\nprevent_sleep = true\n",
    )
    .unwrap();

    let child = common::bin()
        .env("HOME", &home)
        .env("CC_MOSS_STATE_DIR", &state)
        .env("CC_MOSS_CONFIG", &cfg)
        .env("CC_MOSS_CAFFEINATE_BIN", &fake_caffeinate)
        .env("CC_MOSS_KEEP_AWAKE_CHECK_MS", "100")
        .env("CC_MOSS_DAEMON_HEARTBEAT_MS", "500")
        .args(["daemon", "run"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut daemon = DaemonGuard(child);

    let pid_file = state.join("daemon/keep-awake.pid");
    let cpid = wait_until("keep-awake.pid created", 10, || {
        fs::read_to_string(&pid_file)
            .ok()
            .and_then(|s| s.trim().parse::<u32>().ok())
    });
    assert!(moss_core::proc::may_be_running(cpid));

    // `host check --json` reports caffeinate_active = true.
    let out = common::bin()
        .env("HOME", &home)
        .env("CC_MOSS_STATE_DIR", &state)
        .env("CC_MOSS_CONFIG", &cfg)
        .args(["host", "check", "--json"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["prevent_sleep"], true);
    assert_eq!(v["caffeinate_active"], true);

    // Disable prevent_sleep -> daemon stops caffeinate and deletes keep-awake.pid.
    fs::write(
        &cfg,
        "[moss]\nenabled = false\n[host]\nprevent_sleep = false\n",
    )
    .unwrap();
    wait_until("keep-awake.pid removed", 10, || {
        (!pid_file.exists()).then_some(())
    });
    wait_until("caffeinate process stopped", 10, || {
        (!moss_core::proc::may_be_running(cpid)).then_some(())
    });

    // Clean shutdown.
    unsafe {
        libc::kill(daemon.0.id() as libc::pid_t, libc::SIGTERM);
    }
    let _ = daemon.0.wait();
}

#[test]
fn daemon_boot_recovery_restores_once_per_boot_respects_limit_and_queues_slack_notice() {
    common::debug_only();
    let w = World::new("host-boot-recovery");
    let daemon_dir = w.state().join("daemon");
    fs::create_dir_all(&daemon_dir).unwrap();

    // Start 3 real sessions in World's isolated tmux server, speak in each, then crash tmux.
    for i in 1..=3 {
        let name = format!("proj-{i}");
        w.new_session(&name);
        let sid = w.session_id(&name);
        w.first_prompt(&sid, &name);
        std::thread::sleep(Duration::from_millis(20));
    }
    w.tmux(&["kill-server"]);
    wait_until("all 3 sessions marked interrupted", 10, || {
        let sessions = common::ls_json(&w.state(), true)["sessions"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let interrupted = sessions
            .iter()
            .filter(|s| s["status"] == "interrupted")
            .count();
        (interrupted == 3).then_some(())
    });

    let fake_boot_ms: i64 = 1_800_000_000_000;
    // Pre-boot daemon status.json proves a reboot happened since daemon last ran.
    let old_status = serde_json::json!({
        "schema": 1,
        "pid": dead_pid(),
        "pid_start": null,
        "version": "0.1.0",
        "started_ms": fake_boot_ms - 120_000,
        "heartbeat_ms": fake_boot_ms - 60_000,
    });
    fs::write(
        daemon_dir.join("status.json"),
        serde_json::to_string_pretty(&old_status).unwrap(),
    )
    .unwrap();

    // Configure auto_restore_on_boot = true with limit = 2 and Slack enabled (with Owner).
    fs::write(
        w.config_path(),
        "[claude]\ndefault_args = [\"--dangerously-skip-permissions\"]\n[moss]\nenabled = false\n[host]\nauto_restore_on_boot = true\nauto_restore_limit = 2\n[slack]\nenabled = true\nowner_user_id = \"U0123456789\"\n",
    )
    .unwrap();

    let spawn_daemon = || {
        let mut cmd = w.cc_moss();
        cmd.env("CC_MOSS_STARTUP_GRACE_MS", "150")
            .env("CC_MOSS_BOOT_RECOVERY_DELAY_MS", "100")
            .env("CC_MOSS_TEST_BOOT_MS", fake_boot_ms.to_string())
            .env("CC_MOSS_DAEMON_HEARTBEAT_MS", "500")
            .args(["daemon", "run"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap()
    };

    let mut d1 = DaemonGuard(spawn_daemon());
    let record_path = daemon_dir.join("last-boot-recovery.json");
    let rec: Value = wait_until("last-boot-recovery.json written", 20, || {
        fs::read_to_string(&record_path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
    });
    assert_eq!(rec["boot_ms"], fake_boot_ms, "{rec}");
    assert_eq!(rec["attempted"], 2, "{rec}");
    assert_eq!(rec["restored"], 2, "{rec}");
    assert_eq!(rec["failed"], 0, "{rec}");

    // Pending boot notice was queued for Slack Owner DM.
    let notice_path = daemon_dir.join("pending-boot-notice.txt");
    let notice = fs::read_to_string(&notice_path).expect("pending-boot-notice.txt exists");
    assert!(
        (notice.contains("all 2") || notice.contains("2 个"))
            && (notice.contains("My Mac") || notice.contains("我的 Mac"))
            && !notice.contains("Host Mac reboot recovery"),
        "{notice}"
    );

    // `host check --json` surfaces `last_boot_recovery`.
    let hc = w
        .cc_moss()
        .args(["host", "check", "--json"])
        .output()
        .unwrap();
    assert!(hc.status.success(), "{hc:?}");
    let hc_v: Value = serde_json::from_slice(&hc.stdout).unwrap();
    assert_eq!(hc_v["last_boot_recovery"]["boot_ms"], fake_boot_ms);
    assert_eq!(hc_v["last_boot_recovery"]["restored"], 2);

    // Stop daemon 1 cleanly.
    unsafe {
        libc::kill(d1.0.id() as libc::pid_t, libc::SIGTERM);
    }
    let _ = d1.0.wait();

    // Start daemon 2 on the SAME boot_ms: recovery MUST NOT run a second time.
    let first_at = rec["at"].as_str().unwrap().to_string();
    let mut d2 = DaemonGuard(spawn_daemon());
    std::thread::sleep(Duration::from_millis(500));
    let rec2: Value = serde_json::from_str(&fs::read_to_string(&record_path).unwrap()).unwrap();
    assert_eq!(
        rec2["at"].as_str().unwrap(),
        first_at,
        "boot recovery must run at most once per OS boot"
    );
    unsafe {
        libc::kill(d2.0.id() as libc::pid_t, libc::SIGTERM);
    }
    let _ = d2.0.wait();
}
