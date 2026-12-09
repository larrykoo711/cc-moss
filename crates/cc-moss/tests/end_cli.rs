//! `cc-moss end`: cleanly stop running sessions (including SIGHUP-ignoring
//! backends like AGY) without triggering false `interrupted` alerts.

mod common;

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use common::{bin, hook, said, start_json, FakeProcess};
use moss_core::registry::Registry;
use moss_core::slot::now_ms;

fn is_alive(pid: i32) -> bool {
    let rc = unsafe { libc::kill(pid, 0) };
    rc == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

fn cc_moss(state: &std::path::Path, args: &[&str]) -> std::process::Output {
    bin()
        .env("CC_MOSS_STATE_DIR", state)
        .env("CC_MOSS_LANG", "en")
        .args(args)
        .stdin(Stdio::null())
        .output()
        .expect("run cc-moss")
}

#[test]
fn end_running_tmux_session_marks_closed_first_and_reaps_sighup_ignoring_child() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path();
    let sock = format!("cc-moss-end-test-{}", std::process::id());
    let sock_path = format!("/private/tmp/tmux-{}/{sock}", unsafe { libc::geteuid() });

    // Start an isolated tmux server running a SIGHUP-ignoring process (like `agy`).
    let status = Command::new("tmux")
        .args([
            "-L",
            &sock,
            "-f",
            "/dev/null",
            "new-session",
            "-d",
            "-s",
            "worker-turnstile",
            "/bin/sh -c \"trap '' HUP; sleep 60\"",
        ])
        .status()
        .expect("start tmux session");
    assert!(status.success(), "tmux new-session failed");

    struct Cleanup(String);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = Command::new("tmux")
                .args(["-L", &self.0, "kill-server"])
                .status();
        }
    }
    let _guard = Cleanup(sock.clone());

    let info_out = Command::new("tmux")
        .args([
            "-L",
            &sock,
            "list-panes",
            "-t",
            "worker-turnstile",
            "-F",
            "#{socket_path}|#{session_id}|#{pane_id}|#{pane_pid}",
        ])
        .output()
        .expect("list-panes");
    assert!(info_out.status.success());
    let line = String::from_utf8_lossy(&info_out.stdout).trim().to_string();
    let parts: Vec<&str> = line.split('|').collect();
    assert_eq!(parts.len(), 4, "unexpected tmux info: {line}");
    let actual_sock = if parts[0].is_empty() {
        sock_path.as_str()
    } else {
        parts[0]
    };
    let tmux_sid = parts[1];
    let tmux_pane = parts[2];
    let pane_pid: u32 = parts[3].parse().expect("pane pid");
    let pid_start = moss_core::proc::start_time(pane_pid);

    // Wait briefly so `/bin/sh` has installed its `trap '' HUP`.
    std::thread::sleep(Duration::from_millis(150));

    // Register this live tmux session as an AGY slot via registry API.
    let mut reg = Registry::open(&state.join("registry.db")).unwrap();
    let ctx = moss_core::event::Context {
        pid: Some(pane_pid),
        pid_start,
        tmux: Some(moss_core::event::TmuxLoc {
            socket: actual_sock.to_string(),
            session_id: Some(tmux_sid.to_string()),
            session_name: Some("worker-turnstile".to_string()),
            pane_id: tmux_pane.to_string(),
        }),
        now_ms: now_ms(),
        launch_args: None,
        provider: None,
    };
    reg.apply_for(
        moss_core::agent::AgentKind::Agy,
        &moss_core::event::Event::Start {
            source: moss_core::event::StartSource::Startup,
            session_id: "agy-turnstile-01".into(),
            cwd: dir.path().display().to_string(),
            title: Some("worker-turnstile".into()),
            transcript_path: None,
        },
        &ctx,
    )
    .unwrap();

    // Run `cc-moss end worker-turnstile --json`.
    let out = cc_moss(state, &["end", "worker-turnstile", "--json"]);
    assert!(
        out.status.success(),
        "end failed: stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["schema"], 1);
    assert_eq!(report["results"][0]["ok"], true);
    assert_eq!(report["results"][0]["result"], "ended");
    assert_eq!(report["results"][0]["archived"], false);

    // Slot must be closed-by-user with NO interrupted event.
    let slots = reg.slots().unwrap();
    let slot = slots
        .iter()
        .find(|s| s.name.as_deref() == Some("worker-turnstile"))
        .unwrap();
    assert_eq!(slot.status, moss_core::slot::Status::Closed);
    assert_eq!(slot.end_reason.as_deref(), Some("closed-by-user"));

    let events = cc_moss(state, &["events", "--json"]);
    let ev_json: serde_json::Value = serde_json::from_slice(&events.stdout).unwrap();
    let has_interrupted = ev_json["events"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["kind"] == "interrupted");
    assert!(
        !has_interrupted,
        "must not emit interrupted event: {ev_json}"
    );

    // Tmux session must be gone and the SIGHUP-ignoring process must be dead.
    let has = Command::new("tmux")
        .args(["-L", &sock, "has-session", "-t", "worker-turnstile"])
        .status()
        .unwrap();
    assert!(!has.success(), "tmux session should be gone");

    let deadline = Instant::now() + Duration::from_secs(2);
    while is_alive(pane_pid as i32) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(
        !is_alive(pane_pid as i32),
        "SIGHUP-ignoring pane process {pane_pid} leaked as orphan"
    );
}

#[test]
fn end_archive_idempotent_and_protects_moss() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path();

    // Create a running session, then drop its process so it becomes interrupted.
    let p = FakeProcess::spawn();
    hook(
        state,
        "session-start",
        &start_json("s-int", "startup", Some("s-int")),
        p.pid(),
    );
    said(state, "s-int", None, p.pid());
    drop(p);

    // `end --archive` on an interrupted session closes and archives it cleanly.
    let out = cc_moss(state, &["end", "s-int", "--archive", "--json"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["results"][0]["ok"], true);
    assert_eq!(v["results"][0]["result"], "closed");
    assert_eq!(v["results"][0]["archived"], true);

    // Second `end` is idempotent.
    let again = cc_moss(state, &["end", "s-int", "--json"]);
    assert!(again.status.success());
    let v2: serde_json::Value = serde_json::from_slice(&again.stdout).unwrap();
    assert_eq!(v2["results"][0]["ok"], true);
    assert_eq!(v2["results"][0]["result"], "already-closed");

    // Register a Moss slot and verify `end` refuses to stop it.
    let p_moss = FakeProcess::spawn();
    hook(
        state,
        "session-start",
        &start_json("s-moss", "startup", Some("Moss")),
        p_moss.pid(),
    );
    let reg = Registry::open(&state.join("registry.db")).unwrap();
    let moss_slot = reg
        .slots()
        .unwrap()
        .into_iter()
        .find(|s| s.name.as_deref() == Some("Moss"))
        .unwrap();
    reg.set_role(&moss_slot.slot_id, "moss").unwrap();

    let denied = cc_moss(state, &["end", "Moss", "--json"]);
    assert!(!denied.status.success());
    let v3: serde_json::Value = serde_json::from_slice(&denied.stdout).unwrap();
    assert_eq!(v3["results"][0]["ok"], false);
    assert_eq!(v3["results"][0]["reason"], "protected");

    // `close` on a running session points users to `cc-moss end`.
    let p_run = FakeProcess::spawn();
    hook(
        state,
        "session-start",
        &start_json("s-run", "startup", Some("s-run")),
        p_run.pid(),
    );
    let close_out = cc_moss(state, &["close", "s-run"]);
    assert!(close_out.status.success());
    let msg = String::from_utf8_lossy(&close_out.stdout);
    assert!(
        msg.contains("cc-moss end s-run"),
        "unexpected close msg: {msg}"
    );
}
