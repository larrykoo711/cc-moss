//! Isolated CLI integration tests for `cc-moss events --follow`, `--slot`,
//! read-only registry safety, and `cc-moss wait`.

mod common;

use std::io::{BufRead, BufReader};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use common::{bin, hook, ls_json, start_json, FakeProcess};
use serde_json::{json, Value};

/// `common::bin()` with additional Plane B / subtask environment isolation.
fn clean_bin() -> Command {
    let mut cmd = bin();
    for var in ["CC_MOSS_ROLE", "CC_MOSS_SUBTASK", "CC_MOSS_BRAIN_SCOPE"] {
        cmd.env_remove(var);
    }
    cmd
}

fn ok_hook(state: &Path, event: &str, payload: &str, pid: Option<u32>) {
    let out = hook(state, event, payload, pid);
    assert!(out.status.success(), "{event} hook failed: {out:?}");
}

fn prompt_json(id: &str, title: &str) -> String {
    json!({
        "session_id": id,
        "hook_event_name": "UserPromptSubmit",
        "session_title": title,
        "prompt": "working on a task"
    })
    .to_string()
}

fn stop_json(id: &str) -> String {
    json!({
        "session_id": id,
        "hook_event_name": "Stop"
    })
    .to_string()
}

fn notification_json(id: &str, kind: &str) -> String {
    json!({
        "session_id": id,
        "cwd": "/work",
        "hook_event_name": "Notification",
        "message": "Claude needs your permission",
        "notification_type": kind
    })
    .to_string()
}

fn send_sigterm(child: &Child) {
    let pid = child.id() as libc::pid_t;
    // SAFETY: `pid` is the live child process id spawned by this test.
    unsafe {
        let _ = libc::kill(pid, libc::SIGTERM);
    }
}

/// Spawn a reader thread returning individual lines from a child's stdout so
/// tests can enforce strict timeouts without blocking forever.
fn spawn_line_reader(stdout: std::process::ChildStdout) -> mpsc::Receiver<String> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut reader = BufReader::new(stdout);
        let mut line = String::new();
        loop {
            line.clear();
            match reader.read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    if tx.send(line.trim_end_matches('\n').to_string()).is_err() {
                        break;
                    }
                }
            }
        }
    });
    rx
}

fn wait_child_exit(child: &mut Child, timeout: Duration) -> std::process::ExitStatus {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            return status;
        }
        assert!(
            Instant::now() < deadline,
            "child process did not exit within {timeout:?}"
        );
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn events_follow_streams_ndjson_live_and_filters_by_slot() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let proc_a = FakeProcess::spawn();
    let proc_b = FakeProcess::spawn();

    ok_hook(
        &state,
        "session-start",
        &start_json("U-A", "startup", Some("job-a")),
        proc_a.pid(),
    );
    ok_hook(
        &state,
        "session-start",
        &start_json("U-B", "startup", Some("job-b")),
        proc_b.pid(),
    );

    let sessions = ls_json(&state, true)["sessions"]
        .as_array()
        .unwrap()
        .clone();
    let slot_a = sessions.iter().find(|s| s["name"] == "job-a").unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();

    let mut child = clean_bin()
        .env("CC_MOSS_STATE_DIR", &state)
        .args([
            "events", "--follow", "--since", "0", "--slot", "job-a", "--json",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    let rx = spawn_line_reader(child.stdout.take().unwrap());

    // Backlog line for job-a arrives immediately (compact single-line NDJSON).
    let line1 = rx
        .recv_timeout(Duration::from_secs(2))
        .expect("expected initial backlog event for job-a");
    assert!(!line1.contains('\n'));
    let v1: Value = serde_json::from_str(&line1).expect("valid NDJSON line");
    assert_eq!(v1["schema"], 1);
    assert_eq!(v1["slot_id"], slot_a);
    assert_eq!(v1["kind"], "started");
    assert_eq!(v1["name"], "job-a");
    let mut keys: Vec<&str> = v1.as_object().unwrap().keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        ["at", "detail", "kind", "name", "schema", "seq", "slot_id"]
    );

    // Write events for job-b (must be filtered out) and then job-a (must stream live).
    ok_hook(
        &state,
        "user-prompt-submit",
        &prompt_json("U-B", "job-b"),
        proc_b.pid(),
    );
    ok_hook(&state, "stop", &stop_json("U-B"), proc_b.pid());

    let live_start = Instant::now();
    ok_hook(
        &state,
        "user-prompt-submit",
        &prompt_json("U-A", "job-a"),
        proc_a.pid(),
    );

    let line2 = rx
        .recv_timeout(Duration::from_secs(2))
        .expect("expected live working event for job-a");
    assert!(
        live_start.elapsed() < Duration::from_secs(1),
        "live follow latency too high: {:?}",
        live_start.elapsed()
    );
    let v2: Value = serde_json::from_str(&line2).unwrap();
    assert_eq!(v2["schema"], 1);
    assert_eq!(v2["slot_id"], slot_a);
    assert_eq!(v2["kind"], "working");
    assert!(v2["seq"].as_i64().unwrap() > v1["seq"].as_i64().unwrap());

    ok_hook(&state, "stop", &stop_json("U-A"), proc_a.pid());
    let line3 = rx
        .recv_timeout(Duration::from_secs(2))
        .expect("expected live finished event for job-a");
    let v3: Value = serde_json::from_str(&line3).unwrap();
    assert_eq!(v3["schema"], 1);
    assert_eq!(v3["slot_id"], slot_a);
    assert_eq!(v3["kind"], "finished");

    // No job-b events leaked into the stream.
    assert!(rx.recv_timeout(Duration::from_millis(120)).is_err());

    send_sigterm(&child);
    let status = wait_child_exit(&mut child, Duration::from_secs(2));
    assert_eq!(status.code(), Some(0));
}

#[test]
fn events_follow_without_since_only_emits_new_events() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let proc_a = FakeProcess::spawn();

    // Seed historical events BEFORE launching `events --follow`.
    ok_hook(
        &state,
        "session-start",
        &start_json("U-HIST", "startup", Some("job-hist")),
        proc_a.pid(),
    );
    ok_hook(
        &state,
        "user-prompt-submit",
        &prompt_json("U-HIST", "job-hist"),
        proc_a.pid(),
    );
    ok_hook(&state, "stop", &stop_json("U-HIST"), proc_a.pid());

    let hist_out = clean_bin()
        .env("CC_MOSS_STATE_DIR", &state)
        .args(["events", "--json"])
        .output()
        .unwrap();
    assert!(hist_out.status.success());
    let hist_json: Value = serde_json::from_slice(&hist_out.stdout).unwrap();
    let hist_last_seq = hist_json["last_seq"].as_i64().unwrap();
    assert!(hist_last_seq >= 3);

    let mut child = clean_bin()
        .env("CC_MOSS_STATE_DIR", &state)
        .args(["events", "--follow", "--json"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let rx = spawn_line_reader(child.stdout.take().unwrap());

    // Give follow process time to settle on `last_event_seq()` and confirm no replay.
    assert!(
        rx.recv_timeout(Duration::from_millis(200)).is_err(),
        "events --follow without --since must not replay historical events"
    );

    ok_hook(
        &state,
        "user-prompt-submit",
        &prompt_json("U-HIST", "job-hist"),
        proc_a.pid(),
    );

    let first_line = rx
        .recv_timeout(Duration::from_secs(2))
        .expect("expected new event after follow started");
    let v: Value = serde_json::from_str(&first_line).unwrap();
    assert_eq!(v["schema"], 1);
    assert_eq!(v["kind"], "working");
    assert!(
        v["seq"].as_i64().unwrap() > hist_last_seq,
        "first streamed event must be strictly newer than history ({hist_last_seq}): {v}"
    );

    send_sigterm(&child);
    let status = wait_child_exit(&mut child, Duration::from_secs(2));
    assert_eq!(status.code(), Some(0));

    // Also verify starting `events --follow` when no registry exists yet waits and streams first event.
    let fresh_dir = tempfile::tempdir().unwrap();
    let fresh_state = fresh_dir.path().join("state");
    let mut fresh_child = clean_bin()
        .env("CC_MOSS_STATE_DIR", &fresh_state)
        .args(["events", "--follow", "--json"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let fresh_rx = spawn_line_reader(fresh_child.stdout.take().unwrap());
    thread::sleep(Duration::from_millis(120));

    ok_hook(
        &fresh_state,
        "session-start",
        &start_json("U-FRESH", "startup", Some("job-fresh")),
        proc_a.pid(),
    );
    let fresh_line = fresh_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("expected first event after registry creation");
    let fv: Value = serde_json::from_str(&fresh_line).unwrap();
    assert_eq!(fv["schema"], 1);
    assert_eq!(fv["kind"], "started");
    assert_eq!(fv["name"], "job-fresh");

    send_sigterm(&fresh_child);
    assert_eq!(
        wait_child_exit(&mut fresh_child, Duration::from_secs(2)).code(),
        Some(0)
    );
}

#[test]
fn events_follow_readonly_does_not_touch_changed_stamp() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let proc_a = FakeProcess::spawn();

    ok_hook(
        &state,
        "session-start",
        &start_json("U-RO", "startup", Some("job-ro")),
        proc_a.pid(),
    );

    let stamp = state.join("registry.changed");
    std::fs::write(&stamp, b"sentinel-untouched").unwrap();
    let mtime_before = std::fs::metadata(&stamp).unwrap().modified().unwrap();
    thread::sleep(Duration::from_millis(30));

    // 1. One-shot `events --json` must not touch `registry.changed`.
    let out = clean_bin()
        .env("CC_MOSS_STATE_DIR", &state)
        .args(["events", "--json"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(std::fs::read(&stamp).unwrap(), b"sentinel-untouched");
    assert_eq!(
        std::fs::metadata(&stamp).unwrap().modified().unwrap(),
        mtime_before
    );

    // 2. Streaming `events --follow --since 0 --json` must not touch `registry.changed`.
    let mut follow = clean_bin()
        .env("CC_MOSS_STATE_DIR", &state)
        .args(["events", "--follow", "--since", "0", "--json"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let rx = spawn_line_reader(follow.stdout.take().unwrap());
    let _ = rx
        .recv_timeout(Duration::from_secs(2))
        .expect("expected initial event");
    send_sigterm(&follow);
    assert_eq!(
        wait_child_exit(&mut follow, Duration::from_secs(2)).code(),
        Some(0)
    );
    assert_eq!(std::fs::read(&stamp).unwrap(), b"sentinel-untouched");
    assert_eq!(
        std::fs::metadata(&stamp).unwrap().modified().unwrap(),
        mtime_before
    );

    // 3. `wait` must not touch `registry.changed`.
    let wait_out = clean_bin()
        .env("CC_MOSS_STATE_DIR", &state)
        .args([
            "wait",
            "job-ro",
            "--until",
            "idle",
            "--timeout",
            "0s",
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(wait_out.status.code(), Some(0), "{wait_out:?}");
    assert_eq!(std::fs::read(&stamp).unwrap(), b"sentinel-untouched");
    assert_eq!(
        std::fs::metadata(&stamp).unwrap().modified().unwrap(),
        mtime_before
    );

    // 4. If `registry.changed` is absent, none of them recreate it.
    std::fs::remove_file(&stamp).unwrap();
    assert!(!stamp.exists());

    let out2 = clean_bin()
        .env("CC_MOSS_STATE_DIR", &state)
        .args(["events", "--json"])
        .output()
        .unwrap();
    assert!(out2.status.success());
    assert!(
        !stamp.exists(),
        "events --json must not create registry.changed"
    );

    let wait_out2 = clean_bin()
        .env("CC_MOSS_STATE_DIR", &state)
        .args([
            "wait",
            "job-ro",
            "--until",
            "idle",
            "--timeout",
            "0s",
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(wait_out2.status.code(), Some(0));
    assert!(!stamp.exists(), "wait must not create registry.changed");

    // 5. Non-root DAC read-only enforcement (Mutation #1 guard): chmod `registry.db`
    //    (and any WAL sidecars) to `0o444` so `Registry::open` (read-write) MUST fail,
    //    while `events`, `events --follow`, and `wait` all succeed via `open_read_only`.
    // SAFETY: `geteuid()` takes no pointers and has no preconditions.
    if unsafe { libc::geteuid() } != 0 {
        struct PermGuard(Vec<(PathBuf, u32)>);
        impl Drop for PermGuard {
            fn drop(&mut self) {
                for (p, mode) in self.0.iter().rev() {
                    let _ = std::fs::set_permissions(p, std::fs::Permissions::from_mode(*mode));
                }
            }
        }

        let db = state.join("registry.db");
        let wal = state.join("registry.db-wal");
        let shm = state.join("registry.db-shm");
        let mut restore = Vec::new();
        for path in [&db, &wal, &shm] {
            if path.exists() {
                restore.push((path.clone(), 0o600));
                std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o444)).unwrap();
            }
        }
        let _guard = PermGuard(restore);

        // First prove `events`, `events --follow`, and `wait` all succeed on `0o444` db
        // without altering its permissions or recreating `registry.changed`.
        let ro_events = clean_bin()
            .env("CC_MOSS_STATE_DIR", &state)
            .args(["events", "--json"])
            .output()
            .unwrap();
        assert!(
            ro_events.status.success(),
            "events --json must succeed on 0o444 registry.db: {ro_events:?}"
        );
        let ro_ev_json: Value = serde_json::from_slice(&ro_events.stdout).unwrap();
        assert!(
            !ro_ev_json["events"].as_array().unwrap().is_empty(),
            "events --json on 0o444 db must return recorded events: {ro_ev_json}"
        );
        assert_eq!(
            std::fs::metadata(&db).unwrap().permissions().mode() & 0o777,
            0o444,
            "events --json must not chmod registry.db"
        );

        let mut ro_follow = clean_bin()
            .env("CC_MOSS_STATE_DIR", &state)
            .args(["events", "--follow", "--since", "0", "--json"])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let ro_rx = spawn_line_reader(ro_follow.stdout.take().unwrap());
        let ro_line = ro_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("events --follow must stream from 0o444 registry.db");
        let ro_v: Value = serde_json::from_str(&ro_line).unwrap();
        assert_eq!(ro_v["kind"], "started");
        send_sigterm(&ro_follow);
        assert_eq!(
            wait_child_exit(&mut ro_follow, Duration::from_secs(2)).code(),
            Some(0)
        );
        assert_eq!(
            std::fs::metadata(&db).unwrap().permissions().mode() & 0o777,
            0o444,
            "events --follow must not chmod registry.db"
        );

        let ro_wait = clean_bin()
            .env("CC_MOSS_STATE_DIR", &state)
            .args([
                "wait",
                "job-ro",
                "--until",
                "idle",
                "--timeout",
                "0s",
                "--json",
            ])
            .output()
            .unwrap();
        assert_eq!(
            ro_wait.status.code(),
            Some(0),
            "wait must succeed on 0o444 registry.db: {ro_wait:?}"
        );
        assert_eq!(
            std::fs::metadata(&db).unwrap().permissions().mode() & 0o777,
            0o444,
            "wait must not chmod registry.db"
        );
        assert!(
            !stamp.exists(),
            "read-only CLI commands must not recreate registry.changed"
        );

        // 5b. Switch journal_mode to DELETE (non-WAL) and lock BOTH `registry.db` (`0o444`)
        //     and the `state` directory (`0o555`) read-only: `open_read_only` (and `events`,
        //     `events --follow`, `wait`) MUST succeed with zero writes, while read-write
        //     `Registry::open` MUST fail (`SQLITE_READONLY` on `enable_wal`).
        drop(_guard);
        {
            let conn = rusqlite::Connection::open(&db).unwrap();
            let mode: String = conn
                .query_row("PRAGMA journal_mode = DELETE", [], |r| r.get(0))
                .unwrap();
            assert_eq!(mode.to_ascii_lowercase(), "delete");
        }
        let mut ro_dir_restore = vec![(db.clone(), 0o600), (state.clone(), 0o700)];
        std::fs::set_permissions(&db, std::fs::Permissions::from_mode(0o444)).unwrap();
        std::fs::set_permissions(&state, std::fs::Permissions::from_mode(0o555)).unwrap();
        // Drop restores `state` (0o700) before `db` (0o600) because `PermGuard` iterates in reverse.
        let _dir_guard = PermGuard(std::mem::take(&mut ro_dir_restore));

        let ro_dir_events = clean_bin()
            .env("CC_MOSS_STATE_DIR", &state)
            .args(["events", "--json"])
            .output()
            .unwrap();
        assert!(
            ro_dir_events.status.success(),
            "events --json must succeed on 0o555 dir + 0o444 non-WAL db: {ro_dir_events:?}"
        );
        let ro_dir_wait = clean_bin()
            .env("CC_MOSS_STATE_DIR", &state)
            .args([
                "wait",
                "job-ro",
                "--until",
                "idle",
                "--timeout",
                "0s",
                "--json",
            ])
            .output()
            .unwrap();
        assert_eq!(
            ro_dir_wait.status.code(),
            Some(0),
            "wait must succeed on 0o555 dir + 0o444 non-WAL db: {ro_dir_wait:?}"
        );
        let mut ro_dir_follow = clean_bin()
            .env("CC_MOSS_STATE_DIR", &state)
            .args(["events", "--follow", "--since", "0", "--json"])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let ro_dir_rx = spawn_line_reader(ro_dir_follow.stdout.take().unwrap());
        let _ = ro_dir_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("events --follow must stream on 0o555 dir + 0o444 non-WAL db");
        send_sigterm(&ro_dir_follow);
        assert_eq!(
            wait_child_exit(&mut ro_dir_follow, Duration::from_secs(2)).code(),
            Some(0)
        );
        assert_eq!(
            std::fs::metadata(&state).unwrap().permissions().mode() & 0o777,
            0o555,
            "read-only commands must not chmod state dir"
        );
        assert_eq!(
            std::fs::metadata(&db).unwrap().permissions().mode() & 0o777,
            0o444,
            "read-only commands must not chmod registry.db"
        );
        assert!(
            moss_core::registry::Registry::open_read_only(&db).is_ok(),
            "open_read_only must succeed on 0o555 dir + 0o444 non-WAL db"
        );
        assert!(
            moss_core::registry::Registry::open(&db).is_err(),
            "Registry::open (RW) must fail on 0o444 non-WAL registry.db (proves Mutation #1 is caught)"
        );
    }
}

#[test]
fn events_follow_exits_cleanly_on_sigterm_and_broken_pipe() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let proc_a = FakeProcess::spawn();

    ok_hook(
        &state,
        "session-start",
        &start_json("U-SIG", "startup", Some("job-sig")),
        proc_a.pid(),
    );
    ok_hook(
        &state,
        "user-prompt-submit",
        &prompt_json("U-SIG", "job-sig"),
        proc_a.pid(),
    );

    // Case A: SIGTERM exits cleanly with code 0 and empty stderr.
    let sig_child = clean_bin()
        .env("CC_MOSS_STATE_DIR", &state)
        .args(["events", "--follow", "--json"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    thread::sleep(Duration::from_millis(120));
    send_sigterm(&sig_child);
    let sig_out = sig_child.wait_with_output().unwrap();
    assert_eq!(
        sig_out.status.code(),
        Some(0),
        "SIGTERM output: {sig_out:?}"
    );
    assert!(
        sig_out.stderr.is_empty(),
        "SIGTERM must not print errors: {}",
        String::from_utf8_lossy(&sig_out.stderr)
    );

    // Case B: BrokenPipe (closing read end of stdout after reading one line) exits 0 cleanly.
    let mut pipe_child = clean_bin()
        .env("CC_MOSS_STATE_DIR", &state)
        .args(["events", "--follow", "--since", "0", "--json"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let mut reader = BufReader::new(pipe_child.stdout.take().unwrap());
        let mut first = String::new();
        reader.read_line(&mut first).unwrap();
        assert!(!first.is_empty());
        // Dropping `reader` closes the read end of stdout immediately.
    }
    // Emit one more event to trigger write against closed pipe.
    ok_hook(&state, "stop", &stop_json("U-SIG"), proc_a.pid());

    let status = wait_child_exit(&mut pipe_child, Duration::from_secs(3));
    let mut err_buf = String::new();
    std::io::Read::read_to_string(&mut pipe_child.stderr.take().unwrap(), &mut err_buf).unwrap();
    assert_eq!(
        status.code(),
        Some(0),
        "BrokenPipe must exit 0, stderr={err_buf:?}"
    );
    assert!(
        err_buf.is_empty(),
        "BrokenPipe must not print panic/error: {err_buf:?}"
    );
}

#[test]
fn worker_and_subtask_rejected_on_events_follow_and_wait() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let proc_a = FakeProcess::spawn();
    ok_hook(
        &state,
        "session-start",
        &start_json("U-GUARD", "startup", Some("job-guard")),
        proc_a.pid(),
    );

    for role in ["moss-worker", "moss-subtask"] {
        for args in [
            vec!["events", "--json"],
            vec!["events", "--follow", "--json"],
            vec!["wait", "job-guard", "--timeout", "0s", "--json"],
        ] {
            let out = clean_bin()
                .env("CC_MOSS_STATE_DIR", &state)
                .env("CC_MOSS_ROLE", role)
                .args(&args)
                .output()
                .unwrap();
            assert_eq!(
                out.status.code(),
                Some(1),
                "role={role} args={args:?} must fail closed with exit 1: {out:?}"
            );
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert!(
                stderr.contains("cannot run"),
                "expected refusal message for role={role} args={args:?}, got: {stderr:?}"
            );
        }
    }
}

#[test]
fn wait_immediate_match_and_timeout_exit_124() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let proc_a = FakeProcess::spawn();

    ok_hook(
        &state,
        "session-start",
        &start_json("U-WAIT", "startup", Some("job-wait")),
        proc_a.pid(),
    );

    // Already idle -> immediate match, exit 0 (proves check-before-wait ordering).
    let started = Instant::now();
    let out = clean_bin()
        .env("CC_MOSS_STATE_DIR", &state)
        .args([
            "wait",
            "job-wait",
            "--until",
            "idle",
            "--timeout",
            "5s",
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "already-idle session should match immediately, took {:?}",
        started.elapsed()
    );
    let v: Value = serde_json::from_slice(&out.stdout).expect("valid wait JSON");
    assert_eq!(v["schema"], 1);
    assert_eq!(v["matched"], true);
    assert_eq!(v["timed_out"], false);
    assert_eq!(v["until"], "idle");
    assert_eq!(v["matched_reason"], "idle");
    assert_eq!(v["name"], "job-wait");
    assert_eq!(v["status"], "running");
    assert_eq!(v["busy"], false);
    assert_eq!(v["in_turn"], false);
    assert_eq!(v["attention"], Value::Null);

    // Make session busy, then verify --timeout 0s and --timeout 150ms both exit 124 with JSON.
    ok_hook(
        &state,
        "user-prompt-submit",
        &prompt_json("U-WAIT", "job-wait"),
        proc_a.pid(),
    );

    let zero_out = clean_bin()
        .env("CC_MOSS_STATE_DIR", &state)
        .args([
            "wait",
            "job-wait",
            "--until",
            "idle",
            "--timeout",
            "0s",
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(zero_out.status.code(), Some(124), "{zero_out:?}");
    let zv: Value = serde_json::from_slice(&zero_out.stdout).unwrap();
    assert_eq!(zv["schema"], 1);
    assert_eq!(zv["matched"], false);
    assert_eq!(zv["timed_out"], true);
    assert_eq!(zv["matched_reason"], Value::Null);
    assert_eq!(zv["busy"], true);
    assert_eq!(zv["in_turn"], true);

    let short_out = clean_bin()
        .env("CC_MOSS_STATE_DIR", &state)
        .args([
            "wait",
            "job-wait",
            "--until",
            "idle",
            "--timeout",
            "150ms",
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(short_out.status.code(), Some(124), "{short_out:?}");
    let sv: Value = serde_json::from_slice(&short_out.stdout).unwrap();
    assert_eq!(sv["schema"], 1);
    assert_eq!(sv["matched"], false);
    assert_eq!(sv["timed_out"], true);
    assert_eq!(sv["until"], "idle");
    assert_eq!(sv["matched_reason"], Value::Null);
    assert!(sv["elapsed_ms"].as_u64().unwrap() >= 100);
}

#[test]
fn wait_transitions_idle_attention_stopped_and_any() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let proc_a = FakeProcess::spawn();
    let pid_a = proc_a.pid();

    ok_hook(
        &state,
        "session-start",
        &start_json("U-TR", "startup", Some("job-tr")),
        pid_a,
    );
    ok_hook(
        &state,
        "user-prompt-submit",
        &prompt_json("U-TR", "job-tr"),
        pid_a,
    );

    // 1. Transition working -> idle via `stop` hook.
    let state_clone = state.clone();
    let stop_trigger = thread::spawn(move || {
        thread::sleep(Duration::from_millis(90));
        ok_hook(&state_clone, "stop", &stop_json("U-TR"), pid_a);
    });
    let out = clean_bin()
        .env("CC_MOSS_STATE_DIR", &state)
        .args([
            "wait",
            "job-tr",
            "--until",
            "idle",
            "--timeout",
            "5s",
            "--json",
        ])
        .output()
        .unwrap();
    stop_trigger.join().unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["matched"], true);
    assert_eq!(v["matched_reason"], "idle");
    assert_eq!(v["status"], "running");

    // 2. Transition working -> attention via `notification` hook.
    ok_hook(
        &state,
        "user-prompt-submit",
        &prompt_json("U-TR", "job-tr"),
        pid_a,
    );
    let state_clone = state.clone();
    let attn_trigger = thread::spawn(move || {
        thread::sleep(Duration::from_millis(90));
        ok_hook(
            &state_clone,
            "notification",
            &notification_json("U-TR", "permission_prompt"),
            pid_a,
        );
    });
    let out = clean_bin()
        .env("CC_MOSS_STATE_DIR", &state)
        .args([
            "wait",
            "job-tr",
            "--until",
            "attention",
            "--timeout",
            "5s",
            "--json",
        ])
        .output()
        .unwrap();
    attn_trigger.join().unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["matched"], true);
    assert_eq!(v["matched_reason"], "attention");
    assert_eq!(v["attention"], "permission");

    // 3. `--until any` immediately matches attention while attention is set.
    let any_attn = clean_bin()
        .env("CC_MOSS_STATE_DIR", &state)
        .args([
            "wait",
            "job-tr",
            "--until",
            "any",
            "--timeout",
            "0s",
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(any_attn.status.code(), Some(0), "{any_attn:?}");
    let av: Value = serde_json::from_slice(&any_attn.stdout).unwrap();
    assert_eq!(av["matched_reason"], "attention");

    // 4. Transition running -> stopped via silent process kill (no hook; caught by 1s fallback tick).
    let kill_trigger = thread::spawn(move || {
        thread::sleep(Duration::from_millis(80));
        drop(proc_a);
    });
    let started = Instant::now();
    let stopped_out = clean_bin()
        .env("CC_MOSS_STATE_DIR", &state)
        .args([
            "wait",
            "job-tr",
            "--until",
            "stopped",
            "--timeout",
            "5s",
            "--json",
        ])
        .output()
        .unwrap();
    kill_trigger.join().unwrap();
    assert_eq!(stopped_out.status.code(), Some(0), "{stopped_out:?}");
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "silent death should be caught by 1s fallback tick, took {:?}",
        started.elapsed()
    );
    let sv: Value = serde_json::from_slice(&stopped_out.stdout).unwrap();
    assert_eq!(sv["matched"], true);
    assert_eq!(sv["matched_reason"], "stopped");
    assert_eq!(sv["status"], "interrupted");
    assert_eq!(sv["attention"], Value::Null);

    // 5. `--until any` reports "stopped" on an interrupted session.
    let any_stopped = clean_bin()
        .env("CC_MOSS_STATE_DIR", &state)
        .args([
            "wait",
            "job-tr",
            "--until",
            "any",
            "--timeout",
            "0s",
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(any_stopped.status.code(), Some(0), "{any_stopped:?}");
    let asv: Value = serde_json::from_slice(&any_stopped.stdout).unwrap();
    assert_eq!(asv["matched_reason"], "stopped");
}

#[test]
fn wait_respects_transcript_in_turn_override() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let transcript = dir.path().join("session.jsonl");
    std::fs::write(
        &transcript,
        "{\"type\":\"user\",\"message\":{\"content\":\"hi\"}}\n\
         {\"type\":\"assistant\",\"message\":{\"stop_reason\":\"end_turn\"}}\n",
    )
    .unwrap();

    let proc_a = FakeProcess::spawn();
    let start_payload = json!({
        "session_id": "U-TX",
        "transcript_path": transcript,
        "cwd": "/work",
        "hook_event_name": "SessionStart",
        "source": "startup",
        "session_title": "job-tx"
    })
    .to_string();
    ok_hook(&state, "session-start", &start_payload, proc_a.pid());

    // Mark slot busy via UserPromptSubmit without Stop; transcript still ends on `end_turn`,
    // so `provider::in_turn` returns false and `--until idle` must match immediately.
    ok_hook(
        &state,
        "user-prompt-submit",
        &prompt_json("U-TX", "job-tx"),
        proc_a.pid(),
    );

    let out = clean_bin()
        .env("CC_MOSS_STATE_DIR", &state)
        .args([
            "wait",
            "job-tx",
            "--until",
            "idle",
            "--timeout",
            "0s",
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["matched"], true);
    assert_eq!(v["matched_reason"], "idle");
    assert_eq!(v["busy"], true, "slot.busy preserved for ls parity");
    assert_eq!(v["in_turn"], false, "transcript closed overrides slot.busy");
}

#[test]
fn wait_error_paths_return_exit_1() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");

    // 1. Missing registry -> exit 1.
    let no_reg = clean_bin()
        .env("CC_MOSS_STATE_DIR", &state)
        .args(["wait", "missing", "--timeout", "0s"])
        .output()
        .unwrap();
    assert_eq!(no_reg.status.code(), Some(1), "{no_reg:?}");

    // Seed two sessions sharing an id prefix so we can test unknown & ambiguous targets.
    let proc_a = FakeProcess::spawn();
    let proc_b = FakeProcess::spawn();
    ok_hook(
        &state,
        "session-start",
        &start_json("ABCDEF0001", "startup", Some("job-one")),
        proc_a.pid(),
    );
    ok_hook(
        &state,
        "session-start",
        &start_json("ABCDEF0002", "startup", Some("job-two")),
        proc_b.pid(),
    );

    // 2. Unknown target -> exit 1.
    let unknown = clean_bin()
        .env("CC_MOSS_STATE_DIR", &state)
        .args(["wait", "no-such-session", "--timeout", "0s"])
        .output()
        .unwrap();
    assert_eq!(unknown.status.code(), Some(1), "{unknown:?}");

    // 3. Ambiguous target prefix (`ABCDEF` matches both session ids) -> exit 1.
    let ambiguous = clean_bin()
        .env("CC_MOSS_STATE_DIR", &state)
        .args(["wait", "ABCDEF", "--timeout", "0s"])
        .output()
        .unwrap();
    assert_eq!(ambiguous.status.code(), Some(1), "{ambiguous:?}");

    // 4. Invalid `--timeout` values -> exit 1 (never 0 or 124).
    for bad in ["", "-1s", "abc", "10d", "1.5s"] {
        let out = clean_bin()
            .env("CC_MOSS_STATE_DIR", &state)
            .args(["wait", "job-one", "--timeout", bad])
            .output()
            .unwrap();
        assert_eq!(
            out.status.code(),
            Some(1),
            "invalid timeout `{bad}` must exit 1: {out:?}"
        );
    }

    // 5. SIGTERM while waiting -> exit 1.
    ok_hook(
        &state,
        "user-prompt-submit",
        &prompt_json("ABCDEF0001", "job-one"),
        proc_a.pid(),
    );
    let mut waiting = clean_bin()
        .env("CC_MOSS_STATE_DIR", &state)
        .args(["wait", "job-one", "--until", "idle", "--timeout", "10s"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    thread::sleep(Duration::from_millis(120));
    send_sigterm(&waiting);
    let status = wait_child_exit(&mut waiting, Duration::from_secs(2));
    assert_eq!(status.code(), Some(1), "SIGTERM during wait must exit 1");
}

#[test]
fn wait_readonly_does_not_touch_changed_stamp() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let proc_a = FakeProcess::spawn();

    ok_hook(
        &state,
        "session-start",
        &start_json("U-WRO", "startup", Some("job-wro")),
        proc_a.pid(),
    );
    ok_hook(
        &state,
        "user-prompt-submit",
        &prompt_json("U-WRO", "job-wro"),
        proc_a.pid(),
    );

    let stamp = state.join("registry.changed");
    std::fs::write(&stamp, b"wait-stamp-sentinel").unwrap();
    let mtime_before = std::fs::metadata(&stamp).unwrap().modified().unwrap();
    thread::sleep(Duration::from_millis(30));

    // Timed-out wait does not touch stamp.
    let timeout_out = clean_bin()
        .env("CC_MOSS_STATE_DIR", &state)
        .args([
            "wait",
            "job-wro",
            "--until",
            "idle",
            "--timeout",
            "100ms",
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(timeout_out.status.code(), Some(124));
    assert_eq!(std::fs::read(&stamp).unwrap(), b"wait-stamp-sentinel");
    assert_eq!(
        std::fs::metadata(&stamp).unwrap().modified().unwrap(),
        mtime_before
    );
}
