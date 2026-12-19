//! Hermetic end-to-end tests for `cc-moss watch` subcommands.
//!
//! All tests isolate `HOME`, `CC_MOSS_CONFIG`, `CC_MOSS_STATE_DIR`, and
//! `CC_MOSS_HOST_PREFIX` inside a `tempfile::TempDir` and never touch live user directories.

mod common;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::Output;

use serde_json::Value;

struct WatchEnv {
    dir: tempfile::TempDir,
}

impl WatchEnv {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("home")).unwrap();
        fs::create_dir_all(dir.path().join("state")).unwrap();
        Self { dir }
    }

    fn state(&self) -> PathBuf {
        self.dir.path().join("state")
    }

    fn cc(&self, args: &[&str]) -> Output {
        self.cc_with_env(&[], args)
    }

    fn cc_with_env(&self, extra_env: &[(&str, &str)], args: &[&str]) -> Output {
        let mut cmd = common::bin();
        cmd.env("HOME", self.dir.path().join("home"))
            .env("CC_MOSS_CONFIG", self.dir.path().join("conf/config.toml"))
            .env("CC_MOSS_STATE_DIR", self.state())
            .env("CC_MOSS_NO_UPDATE_CHECK", "1")
            .env("CC_MOSS_HOST_PREFIX", "demo-host")
            .env_remove("CC_MOSS_SLOT_ID")
            .env_remove("CC_MOSS_SESSION_NAME")
            .env_remove("CC_MOSS_ROLE")
            .env_remove("TMUX")
            .env_remove("TMUX_PANE");
        for (k, v) in extra_env {
            cmd.env(k, v);
        }
        cmd.args(args).output().unwrap()
    }

    fn json_ok(&self, args: &[&str]) -> Value {
        self.json_ok_with_env(&[], args)
    }

    fn json_ok_with_env(&self, extra_env: &[(&str, &str)], args: &[&str]) -> Value {
        let out = self.cc_with_env(extra_env, args);
        assert!(
            out.status.success(),
            "{args:?} failed:\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).unwrap_or_else(|e| {
            panic!(
                "{args:?} returned non-JSON ({e}): {}",
                String::from_utf8_lossy(&out.stdout)
            )
        })
    }
}

#[test]
fn watch_register_heartbeat_status_complete_remove_lifecycle() {
    let env = WatchEnv::new();

    // 1. Register a watchdog with explicit flags and check schema + private permissions.
    let reg = env.json_ok(&[
        "watch",
        "register",
        "fleet-soak",
        "--mode",
        "fleet",
        "--interval",
        "10m",
        "--grace",
        "2.5",
        "--max-strikes",
        "3",
        "--slot",
        "demo-slot",
        "--probe",
        "check-fleet.sh",
        "--note",
        "nightly soak",
        "--json",
    ]);
    assert_eq!(reg["schema"], 1);
    assert_eq!(reg["watchdog"]["id"], "fleet-soak");
    assert_eq!(reg["watchdog"]["mode"], "fleet");
    assert_eq!(reg["watchdog"]["interval_secs"], 600);
    assert_eq!(reg["watchdog"]["max_strikes"], 3);
    assert_eq!(reg["watchdog"]["status"], "active");
    assert_eq!(reg["watchdog"]["epoch"], 1);
    assert_eq!(reg["watchdog"]["slot_name"], "demo-slot");
    assert_eq!(reg["watchdog"]["holder_host"], "demo-host");
    assert_eq!(reg["watchdog"]["probe_cmd"], "check-fleet.sh");
    assert_eq!(reg["watchdog"]["notes"], "nightly soak");

    let reg_file = env.state().join("watchdogs/registry.json");
    let file_mode = fs::metadata(&reg_file).unwrap().permissions().mode() & 0o777;
    assert_eq!(file_mode, 0o600);

    // 2. Steady-state Ok heartbeat is quiet (`should_alert = false`, `suppress_reason = steady_state_ok`).
    let hb_ok = env.json_ok(&[
        "watch",
        "heartbeat",
        "fleet-soak",
        "--verdict",
        "ok",
        "--summary",
        "all 4 nodes green",
        "--epoch",
        "1",
        "--json",
    ]);
    assert_eq!(hb_ok["schema"], 1);
    assert_eq!(hb_ok["should_alert"], false);
    assert_eq!(hb_ok["suppress_reason"], "steady_state_ok");
    assert_eq!(hb_ok["circuit_tripped"], false);
    assert_eq!(hb_ok["allow_self_heal"], true);
    assert_eq!(hb_ok["watchdog"]["last_verdict"], "ok");

    // 3. Status reports live age_secs, deadline_secs (600 * 2.5 = 1500), and is_overdue = false.
    let st = env.json_ok(&["watch", "status", "fleet-soak", "--json"]);
    assert_eq!(st["schema"], 1);
    assert_eq!(st["count"], 1);
    assert_eq!(st["watchdog"]["id"], "fleet-soak");
    assert_eq!(st["watchdog"]["deadline_secs"], 1500);
    assert_eq!(st["watchdog"]["is_overdue"], false);
    assert!(st["watchdog"]["age_secs"].as_i64().unwrap() >= 0);

    // 4. Complete hides record from default `status`, but `--all` and explicit `<id>` show it.
    let done = env.json_ok(&[
        "watch",
        "complete",
        "fleet-soak",
        "--summary",
        "soak passed",
        "--json",
    ]);
    assert_eq!(done["watchdog"]["status"], "completed");
    assert_eq!(done["watchdog"]["last_summary"], "soak passed");

    let list_default = env.json_ok(&["watch", "status", "--json"]);
    assert_eq!(list_default["count"], 0);

    let list_all = env.json_ok(&["watch", "status", "--all", "--json"]);
    assert_eq!(list_all["count"], 1);
    assert_eq!(list_all["watchdogs"][0]["status"], "completed");

    let by_id = env.json_ok(&["watch", "status", "fleet-soak", "--json"]);
    assert_eq!(by_id["watchdog"]["status"], "completed");

    // 5. Remove deletes record cleanly; second remove fails.
    let rm = env.json_ok(&["watch", "remove", "fleet-soak", "--json"]);
    assert_eq!(rm["schema"], 1);
    assert_eq!(rm["id"], "fleet-soak");
    assert_eq!(rm["removed"], true);

    let rm_again = env.cc(&["watch", "remove", "fleet-soak", "--json"]);
    assert!(!rm_again.status.success());
}

#[test]
fn watch_fencing_handoff_and_three_strike_circuit_breaker() {
    let env = WatchEnv::new();

    // Auto-detects slot from CC_MOSS_SLOT_ID / CC_MOSS_SESSION_NAME when --slot omitted.
    let reg = env.json_ok_with_env(
        &[
            ("CC_MOSS_SLOT_ID", "01JSLOTDEMO000000000000001"),
            ("CC_MOSS_SESSION_NAME", "demo-slot"),
        ],
        &[
            "watch",
            "register",
            "supervisor-check",
            "--mode",
            "supervisor",
            "--interval",
            "300",
            "--max-strikes",
            "3",
            "--json",
        ],
    );
    assert_eq!(reg["watchdog"]["epoch"], 1);
    assert_eq!(reg["watchdog"]["slot_id"], "01JSLOTDEMO000000000000001");
    assert_eq!(reg["watchdog"]["slot_name"], "demo-slot");

    // Handoff bumps epoch to 2 and updates slot_name.
    let ho = env.json_ok(&[
        "watch",
        "handoff",
        "supervisor-check",
        "--to",
        "slot-next",
        "--json",
    ]);
    assert_eq!(ho["watchdog"]["epoch"], 2);
    assert_eq!(ho["watchdog"]["slot_name"], "slot-next");

    // Old epoch 1 heartbeat is rejected by fencing token!
    let zombie = env.cc(&[
        "watch",
        "heartbeat",
        "supervisor-check",
        "--verdict",
        "ok",
        "--epoch",
        "1",
        "--json",
    ]);
    assert!(!zombie.status.success());
    let stderr = String::from_utf8_lossy(&zombie.stderr);
    assert!(
        stderr.contains("fencing_rejected"),
        "expected fencing_rejected in stderr, got: {stderr}"
    );

    // Strike 1 fail (epoch 2): alerts.
    let f1 = env.json_ok(&[
        "watch",
        "heartbeat",
        "supervisor-check",
        "--verdict",
        "fail",
        "--fingerprint",
        "api-503",
        "--cooldown",
        "30m",
        "--epoch",
        "2",
        "--json",
    ]);
    assert_eq!(f1["should_alert"], true);
    assert_eq!(f1["circuit_tripped"], false);
    assert_eq!(f1["allow_self_heal"], true);
    assert_eq!(f1["watchdog"]["consecutive_failures"], 1);

    // Strike 2 fail (same fingerprint within 30m): suppressed by cooldown_dedup.
    let f2 = env.json_ok(&[
        "watch",
        "heartbeat",
        "supervisor-check",
        "--verdict",
        "fail",
        "--fingerprint",
        "api-503",
        "--cooldown",
        "30m",
        "--epoch",
        "2",
        "--json",
    ]);
    assert_eq!(f2["should_alert"], false);
    assert_eq!(f2["suppress_reason"], "cooldown_dedup");
    assert_eq!(f2["circuit_tripped"], false);
    assert_eq!(f2["allow_self_heal"], true);
    assert_eq!(f2["watchdog"]["consecutive_failures"], 2);

    // Strike 3 fail (same fingerprint STILL in cooldown): trips breaker & bypasses cooldown!
    let f3 = env.json_ok(&[
        "watch",
        "heartbeat",
        "supervisor-check",
        "--verdict",
        "fail",
        "--fingerprint",
        "api-503",
        "--cooldown",
        "30m",
        "--epoch",
        "2",
        "--json",
    ]);
    assert_eq!(f3["should_alert"], true);
    assert_eq!(f3["circuit_tripped"], true);
    assert_eq!(f3["allow_self_heal"], false);
    assert_eq!(f3["watchdog"]["status"], "circuit_open");
    assert_eq!(f3["watchdog"]["consecutive_failures"], 3);

    // Strike 4 while CircuitOpen: suppressed by circuit_open even with fresh fingerprint.
    let f4 = env.json_ok(&[
        "watch",
        "heartbeat",
        "supervisor-check",
        "--verdict",
        "fail",
        "--fingerprint",
        "different-err",
        "--epoch",
        "2",
        "--json",
    ]);
    assert_eq!(f4["should_alert"], false);
    assert_eq!(f4["suppress_reason"], "circuit_open");
    assert_eq!(f4["allow_self_heal"], false);

    // `resume` without `--reset-breaker` fails while CircuitOpen.
    let bad_resume = env.cc(&["watch", "resume", "supervisor-check", "--json"]);
    assert!(!bad_resume.status.success());

    // `resume --reset-breaker` clears strikes, restores Active, and bumps epoch to 3.
    let good_resume = env.json_ok(&[
        "watch",
        "resume",
        "supervisor-check",
        "--reset-breaker",
        "--json",
    ]);
    assert_eq!(good_resume["watchdog"]["status"], "active");
    assert_eq!(good_resume["watchdog"]["epoch"], 3);
    assert_eq!(good_resume["watchdog"]["consecutive_failures"], 0);
}

#[test]
fn watch_pause_resume_slot_filter_and_invalid_id() {
    let env = WatchEnv::new();

    let _ = env.json_ok(&[
        "watch", "register", "audit-a", "--mode", "audit", "--slot", "slot-a", "--json",
    ]);
    let _ = env.json_ok(&[
        "watch", "register", "audit-b", "--mode", "audit", "--slot", "slot-b", "--json",
    ]);

    // Filter by `--slot`.
    let filtered = env.json_ok(&["watch", "status", "--slot", "slot-b", "--json"]);
    assert_eq!(filtered["count"], 1);
    assert_eq!(filtered["watchdogs"][0]["id"], "audit-b");

    // Pause blocks heartbeats until resumed.
    let paused = env.json_ok(&["watch", "pause", "audit-a", "--json"]);
    assert_eq!(paused["watchdog"]["status"], "paused");

    let blocked_hb = env.cc(&["watch", "heartbeat", "audit-a", "--verdict", "ok", "--json"]);
    assert!(!blocked_hb.status.success());

    let resumed = env.json_ok(&["watch", "resume", "audit-a", "--json"]);
    assert_eq!(resumed["watchdog"]["status"], "active");
    assert_eq!(resumed["watchdog"]["epoch"], 2);

    // Invalid ID with path traversal is rejected.
    let bad_id = env.cc(&["watch", "register", "../evil", "--json"]);
    assert!(!bad_id.status.success());
}
