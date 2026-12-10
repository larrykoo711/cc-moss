//! Isolated CLI integration tests for protocol-first `ActivityState`
//! (`Hook > OSC 7501 > Heuristic`) across `ls --json`, `moss inspect --json`,
//! and `wait --json`.

mod common;

use std::path::Path;

use common::{bin, dead_pid, end_json, hook, ls_json, said, start_json, FakeProcess};
use moss_core::event::{Context, Event, StartSource};
use moss_core::registry::Registry;
use moss_core::slot::now_ms;
use moss_core::status::{ActivityState, STALE_HOOK_WORKING_MS};
use serde_json::{json, Value};

fn ok_hook(state: &Path, event: &str, payload: &str, pid: Option<u32>) {
    let out = hook(state, event, payload, pid);
    assert!(out.status.success(), "{event} hook failed: {out:?}");
}

fn prompt_json(id: &str, title: Option<&str>) -> String {
    json!({
        "session_id": id,
        "hook_event_name": "UserPromptSubmit",
        "session_title": title,
        "prompt": "implement protocol-first activity state"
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
        "message": "needs user response",
        "notification_type": kind
    })
    .to_string()
}

fn find_session<'a>(v: &'a Value, name: &str) -> &'a Value {
    v["sessions"]
        .as_array()
        .expect("sessions array")
        .iter()
        .find(|s| s["name"].as_str() == Some(name))
        .unwrap_or_else(|| panic!("session `{name}` not found in {v}"))
}

#[test]
fn ls_json_outputs_activity_across_hook_osc7501_and_heuristic_sources() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");

    let p_work = FakeProcess::spawn();
    let p_blocked = FakeProcess::spawn();
    let p_osc = FakeProcess::spawn();
    let p_stale = FakeProcess::spawn();
    let p_closed = FakeProcess::spawn();

    // 1. Hook working (SessionStart + UserPromptSubmit).
    ok_hook(
        &state,
        "session-start",
        &start_json("S-WORK", "startup", Some("s-work")),
        p_work.pid(),
    );
    ok_hook(
        &state,
        "user-prompt-submit",
        &prompt_json("S-WORK", Some("s-work")),
        p_work.pid(),
    );

    // 2. Hook blocked with permission reason.
    ok_hook(
        &state,
        "session-start",
        &start_json("S-BLOCK", "startup", Some("s-block")),
        p_blocked.pid(),
    );
    ok_hook(
        &state,
        "notification",
        &notification_json("S-BLOCK", "permission_prompt"),
        p_blocked.pid(),
    );

    // 3. Stale Hook::Working (>= 120s) with completed transcript demoting to Heuristic Idle,
    //    and an idle slot (`s-osc`) upgraded by a strictly newer (explicitly past) OSC 7501 signal.
    let stale_transcript = dir.path().join("stale.jsonl");
    std::fs::write(
        &stale_transcript,
        concat!(
            r#"{"type":"assistant","message":{"role":"assistant","stop_reason":"end_turn","content":[{"type":"text","text":"all done"}]}}"#,
            "\n",
            r#"{"type":"system","subtype":"turn_duration","durationMs":300}"#,
            "\n",
        ),
    )
    .unwrap();
    {
        let db_path = state.join("registry.db");
        let mut reg = Registry::open(&db_path).unwrap();
        let base_now = now_ms();
        let stale_ts = base_now - STALE_HOOK_WORKING_MS - 15_000;
        let stale_ctx = Context {
            pid: p_stale.pid(),
            pid_start: None,
            tmux: None,
            launch_args: None,
            provider: None,
            now_ms: stale_ts,
        };
        reg.apply(
            &Event::Start {
                source: StartSource::Startup,
                session_id: "S-STALE".into(),
                cwd: "/work".into(),
                title: Some("s-stale".into()),
                transcript_path: Some(stale_transcript.to_string_lossy().into_owned()),
            },
            &stale_ctx,
        )
        .unwrap();
        reg.apply(
            &Event::Prompt {
                session_id: "S-STALE".into(),
                title: None,
                prompt: Some("stale prompt".into()),
            },
            &stale_ctx,
        )
        .unwrap();

        // Seed `s-osc` at an explicit past timestamp (now - 5s) and inject a strictly newer
        // yet still past OSC 7501 Working signal (now - 2s) to avoid future timestamps or sleeps.
        let osc_past_ctx = Context {
            pid: p_osc.pid(),
            pid_start: None,
            tmux: None,
            launch_args: None,
            provider: None,
            now_ms: base_now - 5_000,
        };
        reg.apply(
            &Event::Start {
                source: StartSource::Startup,
                session_id: "S-OSC".into(),
                cwd: "/work".into(),
                title: Some("s-osc".into()),
                transcript_path: None,
            },
            &osc_past_ctx,
        )
        .unwrap();
        reg.apply(
            &Event::Prompt {
                session_id: "S-OSC".into(),
                title: None,
                prompt: Some("fix the login page".into()),
            },
            &osc_past_ctx,
        )
        .unwrap();
        reg.apply(
            &Event::Stop {
                session_id: "S-OSC".into(),
            },
            &osc_past_ctx,
        )
        .unwrap();
        let osc_slot = reg
            .slots()
            .unwrap()
            .into_iter()
            .find(|s| s.session_id == "S-OSC")
            .unwrap();
        assert!(reg
            .apply_osc_status(&osc_slot.slot_id, ActivityState::Working, base_now - 2_000)
            .unwrap());
    }

    // 5. Closed slot -> Done (hook).
    ok_hook(
        &state,
        "session-start",
        &start_json("S-CLOSED", "startup", Some("s-closed")),
        p_closed.pid(),
    );
    ok_hook(
        &state,
        "session-end",
        &end_json("S-CLOSED", "prompt_input_exit"),
        p_closed.pid(),
    );

    // 6. Interrupted slot (dead PID without SessionEnd) -> Failed (heuristic).
    let gone_pid = dead_pid();
    ok_hook(
        &state,
        "session-start",
        &start_json("S-DEAD", "startup", Some("s-dead")),
        Some(gone_pid),
    );
    said(&state, "S-DEAD", Some("s-dead"), Some(gone_pid));

    let v = ls_json(&state, true);
    assert_eq!(v["schema"], 1);

    // Verify all existing schema-1 fields remain intact alongside `activity`.
    let s_work = find_session(&v, "s-work");
    for key in [
        "id",
        "agent",
        "name",
        "status",
        "session_id",
        "session_ids",
        "cwd",
        "tmux",
        "pid",
        "busy",
        "attention",
        "notes",
        "created_at",
        "last_active_at",
        "ended_at",
        "activity",
    ] {
        assert!(
            s_work.get(key).is_some(),
            "missing schema-1 key `{key}` in {s_work}"
        );
    }
    assert_eq!(s_work["status"], "running");
    assert_eq!(s_work["busy"], true);
    assert_eq!(
        s_work["activity"],
        json!({ "state": "working", "source": "hook" })
    );
    assert!(s_work["activity"].get("reason").is_none());

    let s_block = find_session(&v, "s-block");
    assert_eq!(s_block["attention"], "permission");
    assert_eq!(
        s_block["activity"],
        json!({ "state": "blocked", "reason": "permission", "source": "hook" })
    );

    let s_osc = find_session(&v, "s-osc");
    assert_eq!(s_osc["busy"], false);
    assert_eq!(
        s_osc["activity"],
        json!({ "state": "working", "source": "osc7501" })
    );
    assert!(s_osc["activity"].get("reason").is_none());

    let s_stale = find_session(&v, "s-stale");
    assert_eq!(s_stale["status"], "running");
    assert_eq!(s_stale["busy"], true);
    assert_eq!(
        s_stale["activity"],
        json!({ "state": "idle", "source": "heuristic" })
    );
    assert!(s_stale["activity"].get("reason").is_none());

    let s_closed = find_session(&v, "s-closed");
    assert_eq!(s_closed["status"], "closed");
    assert_eq!(
        s_closed["activity"],
        json!({ "state": "done", "source": "hook" })
    );
    assert!(s_closed["activity"].get("reason").is_none());

    let s_dead = find_session(&v, "s-dead");
    assert_eq!(s_dead["status"], "interrupted");
    assert_eq!(
        s_dead["activity"],
        json!({ "state": "failed", "source": "heuristic" })
    );
    assert!(s_dead["activity"].get("reason").is_none());

    // Now send a real-time Stop hook on `s-osc`: because the OSC timestamp was seeded in the
    // past (now - 2s), Hook::Idle immediately supersedes it without sleeping.
    ok_hook(&state, "stop", &stop_json("S-OSC"), p_osc.pid());
    let v_after = ls_json(&state, true);
    let s_osc_after = find_session(&v_after, "s-osc");
    assert_eq!(
        s_osc_after["activity"],
        json!({ "state": "idle", "source": "hook" })
    );
}

#[test]
fn moss_inspect_json_includes_activity_and_preserves_schema1_fields() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");

    let p_q = FakeProcess::spawn();
    let p_osc = FakeProcess::spawn();

    // 1. Running slot waiting on a question (`elicitation_dialog` -> blocked:question via hook).
    ok_hook(
        &state,
        "session-start",
        &start_json("S-INSPECT-Q", "startup", Some("inspect-q")),
        p_q.pid(),
    );
    ok_hook(
        &state,
        "notification",
        &notification_json("S-INSPECT-Q", "elicitation_dialog"),
        p_q.pid(),
    );

    // 2. Running idle slot (seeded at now - 5s) with strictly newer past OSC 7501 working status (now - 2s).
    {
        let mut reg = Registry::open(&state.join("registry.db")).unwrap();
        let base_now = now_ms();
        let past_ctx = Context {
            pid: p_osc.pid(),
            pid_start: None,
            tmux: None,
            launch_args: None,
            provider: None,
            now_ms: base_now - 5_000,
        };
        reg.apply(
            &Event::Start {
                source: StartSource::Startup,
                session_id: "S-INSPECT-OSC".into(),
                cwd: "/work".into(),
                title: Some("inspect-osc".into()),
                transcript_path: None,
            },
            &past_ctx,
        )
        .unwrap();
        reg.apply(
            &Event::Prompt {
                session_id: "S-INSPECT-OSC".into(),
                title: None,
                prompt: Some("fix the login page".into()),
            },
            &past_ctx,
        )
        .unwrap();
        reg.apply(
            &Event::Stop {
                session_id: "S-INSPECT-OSC".into(),
            },
            &past_ctx,
        )
        .unwrap();
        let slot = reg
            .slots()
            .unwrap()
            .into_iter()
            .find(|s| s.session_id == "S-INSPECT-OSC")
            .unwrap();
        assert!(reg
            .apply_osc_status(&slot.slot_id, ActivityState::Working, base_now - 2_000)
            .unwrap());
    }

    // Inspect question slot (--json).
    let out_q = bin()
        .env("CC_MOSS_STATE_DIR", &state)
        .args(["moss", "inspect", "inspect-q", "--json"])
        .output()
        .unwrap();
    assert!(out_q.status.success(), "moss inspect failed: {out_q:?}");
    let v_q: Value = serde_json::from_slice(&out_q.stdout).unwrap();
    assert_eq!(v_q["schema"], 1);
    for key in [
        "slot_id",
        "session_id",
        "name",
        "agent",
        "status",
        "effective_status",
        "alive",
        "busy",
        "attention",
        "activity",
        "cwd",
        "pid",
        "tmux",
        "last_active_at",
        "notes",
        "archived",
        "recent_events",
        "recent_hook_errors",
    ] {
        assert!(
            v_q.get(key).is_some(),
            "missing inspect key `{key}` in {v_q}"
        );
    }
    assert_eq!(v_q["attention"], "question");
    assert_eq!(
        v_q["activity"],
        json!({ "state": "blocked", "reason": "question", "source": "hook" })
    );

    // Inspect OSC working slot (--json and plain text).
    let out_osc = bin()
        .env("CC_MOSS_STATE_DIR", &state)
        .args(["moss", "inspect", "inspect-osc", "--json"])
        .output()
        .unwrap();
    assert!(
        out_osc.status.success(),
        "moss inspect osc failed: {out_osc:?}"
    );
    let v_osc: Value = serde_json::from_slice(&out_osc.stdout).unwrap();
    assert_eq!(v_osc["schema"], 1);
    assert_eq!(
        v_osc["activity"],
        json!({ "state": "working", "source": "osc7501" })
    );
    assert!(v_osc["activity"].get("reason").is_none());

    let out_text = bin()
        .env("CC_MOSS_STATE_DIR", &state)
        .args(["moss", "inspect", "inspect-osc"])
        .output()
        .unwrap();
    assert!(out_text.status.success());
    let text = String::from_utf8_lossy(&out_text.stdout);
    assert!(
        text.contains("activity: working (source=osc7501)"),
        "expected activity line in text output: {text}"
    );
}

#[test]
fn wait_json_includes_activity_on_match_and_timeout() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");

    let p_idle = FakeProcess::spawn();
    let p_attn = FakeProcess::spawn();
    let p_work = FakeProcess::spawn();

    // 1. Idle slot -> immediate match for `--until idle --json`.
    ok_hook(
        &state,
        "session-start",
        &start_json("S-WAIT-IDLE", "startup", Some("wait-idle")),
        p_idle.pid(),
    );
    said(&state, "S-WAIT-IDLE", Some("wait-idle"), p_idle.pid());

    let out_idle = bin()
        .env("CC_MOSS_STATE_DIR", &state)
        .args(["wait", "wait-idle", "--until", "idle", "--json"])
        .output()
        .unwrap();
    assert!(out_idle.status.success(), "wait idle failed: {out_idle:?}");
    let v_idle: Value = serde_json::from_slice(&out_idle.stdout).unwrap();
    assert_eq!(v_idle["schema"], 1);
    assert_eq!(v_idle["matched"], true);
    assert_eq!(v_idle["timed_out"], false);
    assert_eq!(v_idle["until"], "idle");
    assert_eq!(v_idle["matched_reason"], "idle");
    assert_eq!(v_idle["status"], "running");
    assert_eq!(v_idle["busy"], false);
    assert_eq!(v_idle["in_turn"], false);
    assert_eq!(v_idle["attention"], Value::Null);
    assert_eq!(
        v_idle["activity"],
        json!({ "state": "idle", "source": "hook" })
    );
    assert!(v_idle["activity"].get("reason").is_none());

    // 2. Attention slot -> immediate match for `--until attention --json`.
    ok_hook(
        &state,
        "session-start",
        &start_json("S-WAIT-ATTN", "startup", Some("wait-attn")),
        p_attn.pid(),
    );
    ok_hook(
        &state,
        "notification",
        &notification_json("S-WAIT-ATTN", "permission_prompt"),
        p_attn.pid(),
    );

    let out_attn = bin()
        .env("CC_MOSS_STATE_DIR", &state)
        .args(["wait", "wait-attn", "--until", "attention", "--json"])
        .output()
        .unwrap();
    assert!(out_attn.status.success(), "wait attn failed: {out_attn:?}");
    let v_attn: Value = serde_json::from_slice(&out_attn.stdout).unwrap();
    assert_eq!(v_attn["schema"], 1);
    assert_eq!(v_attn["matched"], true);
    assert_eq!(v_attn["timed_out"], false);
    assert_eq!(v_attn["until"], "attention");
    assert_eq!(v_attn["matched_reason"], "attention");
    assert_eq!(v_attn["attention"], "permission");
    assert_eq!(
        v_attn["activity"],
        json!({ "state": "blocked", "reason": "permission", "source": "hook" })
    );

    // 3. Working slot -> `--until idle --timeout 100ms --json` times out with exit 124 and activity.
    ok_hook(
        &state,
        "session-start",
        &start_json("S-WAIT-WORK", "startup", Some("wait-work")),
        p_work.pid(),
    );
    ok_hook(
        &state,
        "user-prompt-submit",
        &prompt_json("S-WAIT-WORK", Some("wait-work")),
        p_work.pid(),
    );

    let out_timeout = bin()
        .env("CC_MOSS_STATE_DIR", &state)
        .args([
            "wait",
            "wait-work",
            "--until",
            "idle",
            "--timeout",
            "100ms",
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(out_timeout.status.code(), Some(124));
    let v_timeout: Value = serde_json::from_slice(&out_timeout.stdout).unwrap();
    assert_eq!(v_timeout["schema"], 1);
    assert_eq!(v_timeout["matched"], false);
    assert_eq!(v_timeout["timed_out"], true);
    assert_eq!(v_timeout["until"], "idle");
    assert_eq!(v_timeout["matched_reason"], Value::Null);
    assert_eq!(v_timeout["status"], "running");
    assert_eq!(v_timeout["busy"], true);
    assert_eq!(v_timeout["in_turn"], true);
    assert_eq!(v_timeout["attention"], Value::Null);
    assert_eq!(
        v_timeout["activity"],
        json!({ "state": "working", "source": "hook" })
    );
    assert!(v_timeout["activity"].get("reason").is_none());

    // 4. Legacy v2 DB missing `osc_state`/`osc_updated_at`: read-only `wait --json` must not crash.
    {
        let conn = rusqlite::Connection::open(state.join("registry.db")).unwrap();
        conn.execute_batch(
            "ALTER TABLE slots DROP COLUMN osc_state;
             ALTER TABLE slots DROP COLUMN osc_updated_at;",
        )
        .unwrap();
    }
    let out_legacy = bin()
        .env("CC_MOSS_STATE_DIR", &state)
        .args(["wait", "wait-idle", "--until", "idle", "--json"])
        .output()
        .unwrap();
    assert!(
        out_legacy.status.success(),
        "read-only wait on legacy v2 DB failed: {out_legacy:?}"
    );
    let v_legacy: Value = serde_json::from_slice(&out_legacy.stdout).unwrap();
    assert_eq!(
        v_legacy["activity"],
        json!({ "state": "idle", "source": "hook" })
    );
}

#[test]
fn wait_until_idle_matches_immediately_when_fresh_osc7501_idle_or_done_overrides_stale_hook() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let p_idle = FakeProcess::spawn();
    let p_done = FakeProcess::spawn();

    {
        let mut reg = Registry::open(&state.join("registry.db")).unwrap();
        let now = now_ms();
        let stale_ts = now - STALE_HOOK_WORKING_MS - 15_000;

        for (sid, name, pid, osc_state) in [
            (
                "S-STALE-OSC-IDLE",
                "stale-osc-idle",
                p_idle.pid(),
                ActivityState::Idle,
            ),
            (
                "S-STALE-OSC-DONE",
                "stale-osc-done",
                p_done.pid(),
                ActivityState::Done,
            ),
        ] {
            let stale_ctx = Context {
                pid,
                pid_start: None,
                tmux: None,
                launch_args: None,
                provider: None,
                now_ms: stale_ts,
            };
            reg.apply(
                &Event::Start {
                    source: StartSource::Startup,
                    session_id: sid.into(),
                    cwd: "/work".into(),
                    title: Some(name.into()),
                    transcript_path: None,
                },
                &stale_ctx,
            )
            .unwrap();
            reg.apply(
                &Event::Prompt {
                    session_id: sid.into(),
                    title: None,
                    prompt: Some("stale working prompt".into()),
                },
                &stale_ctx,
            )
            .unwrap();
            let slot = reg
                .slots()
                .unwrap()
                .into_iter()
                .find(|s| s.session_id == sid)
                .unwrap();
            assert!(slot.busy, "hook state should stay busy=true");
            assert!(reg
                .apply_osc_status(&slot.slot_id, osc_state, now - 1_000)
                .unwrap());
        }
    }

    for (name, expected_state) in [("stale-osc-idle", "idle"), ("stale-osc-done", "done")] {
        let out = bin()
            .env("CC_MOSS_STATE_DIR", &state)
            .args(["wait", name, "--until", "idle", "--timeout", "2s", "--json"])
            .output()
            .unwrap();
        assert_eq!(
            out.status.code(),
            Some(0),
            "wait --until idle should match immediately for {name}: {out:?}"
        );
        let v: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(v["matched"], true);
        assert_eq!(v["timed_out"], false);
        assert_eq!(v["matched_reason"], "idle");
        assert_eq!(v["busy"], true);
        assert_eq!(v["in_turn"], false);
        assert_eq!(
            v["activity"],
            json!({ "state": expected_state, "source": "osc7501" })
        );
    }
}
