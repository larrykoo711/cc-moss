//! Isolated CLI integration tests for `cc-moss ls --json` `active_tasks`
//! reporting across Claude and AGY sessions.

mod common;

use std::io::Write;
use std::path::Path;
use std::process::{Child, Command, Stdio};

use common::{bin, dead_pid, end_json, hook, ls_json, said, wait_for, FakeProcess};
use rusqlite::Connection;
use serde_json::{json, Value};

/// A parent shell holding one real background child workload (`sleep 60`),
/// cleaning up both processes on drop so no orphans leak.
struct ParentWithChildWorkload {
    parent: Child,
    child_pid: u32,
}

impl ParentWithChildWorkload {
    fn spawn(dir: &Path) -> Self {
        let pidfile = dir.join("bg-child.pid");
        let parent = Command::new("/bin/sh")
            .args([
                "-c",
                "sleep 60 & echo $! > \"$1\"; wait",
                "_",
                &pidfile.to_string_lossy(),
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn parent shell with child workload");
        let parent_pid = parent.id();
        let child_pid = wait_for(|| {
            let text = std::fs::read_to_string(&pidfile).ok()?;
            text.trim().parse::<u32>().ok()
        });
        wait_for(|| {
            let table = moss_core::proc::process_table();
            table
                .iter()
                .any(|r| r.pid == child_pid && r.ppid == parent_pid)
                .then_some(())
        });
        Self { parent, child_pid }
    }

    fn pid(&self) -> u32 {
        self.parent.id()
    }
}

impl Drop for ParentWithChildWorkload {
    fn drop(&mut self) {
        // SAFETY: sending SIGKILL to a test-owned child PID before reaping parent.
        unsafe {
            libc::kill(self.child_pid as libc::pid_t, libc::SIGKILL);
        }
        let _ = self.parent.kill();
        let _ = self.parent.wait();
    }
}

fn start_with_transcript(session_id: &str, title: &str, cwd: &Path, transcript: &Path) -> String {
    json!({
        "session_id": session_id,
        "transcript_path": transcript,
        "cwd": cwd,
        "hook_event_name": "SessionStart",
        "source": "startup",
        "session_title": title,
    })
    .to_string()
}

fn find_session<'a>(ls: &'a Value, session_id: &str) -> &'a Value {
    ls["sessions"]
        .as_array()
        .expect("sessions array")
        .iter()
        .find(|s| s["session_id"] == session_id)
        .unwrap_or_else(|| panic!("session {session_id} not found in {ls}"))
}

#[test]
fn ls_json_reports_active_tasks_for_running_sessions_and_zero_for_stopped() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let proj = dir.path().join("claude-proj");
    let work = dir.path().join("work");
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&work).unwrap();

    // Populate Moss global cron/jobs.json to verify strict isolation from session crons.
    let moss_cron_dir = state.join("moss").join("cron");
    std::fs::create_dir_all(&moss_cron_dir).unwrap();
    std::fs::write(
        moss_cron_dir.join("jobs.json"),
        json!([{
            "id": "moss-global-job",
            "schedule": "*/5 * * * *",
            "enabled": true,
            "mode": "no_agent"
        }])
        .to_string(),
    )
    .unwrap();

    let open_subagent_turn =
        "{\"type\":\"user\",\"message\":{\"role\":\"user\",\"content\":\"working\"}}\n";
    let now = moss_core::slot::now_ms();
    let ts_stale = moss_core::slot::rfc3339(now - 7_200_000);
    let ts_create = moss_core::slot::rfc3339(now);
    let ts_result = moss_core::slot::rfc3339(now + 1_000);
    let ts_delete = moss_core::slot::rfc3339(now + 2_000);
    let cron_transcript = format!(
        concat!(
            // Pre-process-start stale CronCreate from an earlier Claude run must be ignored.
            r#"{{"type":"assistant","timestamp":"{ts_stale}","message":{{"role":"assistant","content":[{{"type":"tool_use","id":"tu_stale","name":"CronCreate","input":{{"cron":"*/5 * * * *","prompt":"stale","recurring":true}}}}]}}}}"#,
            "\n",
            r#"{{"type":"assistant","timestamp":"{ts_create}","message":{{"role":"assistant","content":[{{"type":"tool_use","id":"tu_keep","name":"CronCreate","input":{{"cron":"*/5 * * * *","prompt":"keep","recurring":true}}}},{{"type":"tool_use","id":"tu_drop","name":"CronCreate","input":{{"cron":"*/10 * * * *","prompt":"drop","recurring":true}}}}]}}}}"#,
            "\n",
            r#"{{"type":"user","timestamp":"{ts_result}","message":{{"role":"user","content":[{{"type":"tool_result","tool_use_id":"tu_keep","content":"{{\"id\":\"job-keep\"}}"}},{{"type":"tool_result","tool_use_id":"tu_drop","content":"{{\"id\":\"job-drop\"}}"}}]}}}}"#,
            "\n",
            r#"{{"type":"assistant","timestamp":"{ts_delete}","message":{{"role":"assistant","content":[{{"type":"tool_use","id":"tu_del","name":"CronDelete","input":{{"id":"job-drop"}}}}]}}}}"#,
            "\n"
        ),
        ts_stale = ts_stale,
        ts_create = ts_create,
        ts_result = ts_result,
        ts_delete = ts_delete,
    );

    // Shared `parent/subagents` directory must NEVER be scanned when session_id is known.
    let shared_sub = proj.join("subagents");
    std::fs::create_dir_all(&shared_sub).unwrap();
    std::fs::write(shared_sub.join("shared.jsonl"), open_subagent_turn).unwrap();

    // 1. Running session with 1 real background child, 2 active subagents, and 1 active cron.
    let active_proc = ParentWithChildWorkload::spawn(dir.path());
    let tp_active = proj.join("S-ACTIVE.jsonl");
    std::fs::write(&tp_active, &cron_transcript).unwrap();
    let sub_active = proj.join("S-ACTIVE").join("subagents");
    std::fs::create_dir_all(&sub_active).unwrap();
    std::fs::write(sub_active.join("agent-1.jsonl"), open_subagent_turn).unwrap();
    std::fs::write(sub_active.join("agent-2.jsonl"), open_subagent_turn).unwrap();
    hook(
        &state,
        "session-start",
        &start_with_transcript("S-ACTIVE", "active-one", &work, &tp_active),
        Some(active_proc.pid()),
    );

    // 2. Running clean session with no background children, no subagents, no session crons.
    let idle_proc = FakeProcess::spawn();
    let tp_idle = proj.join("S-IDLE.jsonl");
    std::fs::write(&tp_idle, "{}\n").unwrap();
    hook(
        &state,
        "session-start",
        &start_with_transcript("S-IDLE", "idle-one", &work, &tp_idle),
        idle_proc.pid(),
    );

    // 3. Closed session (even with subagent + cron artifacts on disk -> all zeros).
    let closed_proc = FakeProcess::spawn();
    let tp_closed = proj.join("S-CLOSED.jsonl");
    std::fs::write(&tp_closed, &cron_transcript).unwrap();
    let sub_closed = proj.join("S-CLOSED").join("subagents");
    std::fs::create_dir_all(&sub_closed).unwrap();
    std::fs::write(sub_closed.join("agent-c.jsonl"), open_subagent_turn).unwrap();
    hook(
        &state,
        "session-start",
        &start_with_transcript("S-CLOSED", "closed-one", &work, &tp_closed),
        closed_proc.pid(),
    );
    hook(
        &state,
        "session-end",
        &end_json("S-CLOSED", "prompt_input_exit"),
        closed_proc.pid(),
    );

    // 4. Interrupted session (dead PID + subagent + cron artifacts on disk -> all zeros).
    let dead = dead_pid();
    let tp_dead = proj.join("S-DEAD.jsonl");
    std::fs::write(&tp_dead, &cron_transcript).unwrap();
    let sub_dead = proj.join("S-DEAD").join("subagents");
    std::fs::create_dir_all(&sub_dead).unwrap();
    std::fs::write(sub_dead.join("agent-d.jsonl"), open_subagent_turn).unwrap();
    hook(
        &state,
        "session-start",
        &start_with_transcript("S-DEAD", "dead-one", &work, &tp_dead),
        Some(dead),
    );
    said(&state, "S-DEAD", None, Some(dead));

    let v = ls_json(&state, true);
    assert_eq!(v["schema"], 1);

    let s_active = find_session(&v, "S-ACTIVE");
    assert_eq!(s_active["status"], "running");
    assert_eq!(
        s_active["active_tasks"],
        json!({ "background": 1, "subagent": 2, "cron": 1 })
    );

    let s_idle = find_session(&v, "S-IDLE");
    assert_eq!(s_idle["status"], "running");
    assert_eq!(
        s_idle["active_tasks"],
        json!({ "background": 0, "subagent": 0, "cron": 0 }),
        "shared parent/subagents and Moss global cron/jobs.json must never leak into clean sessions"
    );

    let s_closed = find_session(&v, "S-CLOSED");
    assert_eq!(s_closed["status"], "closed");
    assert_eq!(
        s_closed["active_tasks"],
        json!({ "background": 0, "subagent": 0, "cron": 0 })
    );

    let s_dead = find_session(&v, "S-DEAD");
    assert_eq!(s_dead["status"], "interrupted");
    assert_eq!(
        s_dead["active_tasks"],
        json!({ "background": 0, "subagent": 0, "cron": 0 })
    );
}

#[test]
fn ls_json_isolates_sibling_agy_sessions_in_same_workspace() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let gemini_dir = dir.path().join("gemini");
    let agy_data = gemini_dir.join("antigravity-cli");
    let ws = dir.path().join("shared-workspace");
    std::fs::create_dir_all(&agy_data).unwrap();
    std::fs::create_dir_all(&ws).unwrap();

    let tp_a = agy_data.join("brain/agy-a/.system_generated/logs/transcript.jsonl");
    let tp_b = agy_data.join("brain/agy-b/.system_generated/logs/transcript.jsonl");
    std::fs::create_dir_all(tp_a.parent().unwrap()).unwrap();
    std::fs::create_dir_all(tp_b.parent().unwrap()).unwrap();
    std::fs::write(
        &tp_a,
        r#"{"step_index":1,"type":"PLANNER_RESPONSE","status":"DONE","created_at":"2026-12-09T10:00:00Z","tool_calls":[{"id":"sched-1","name":"schedule","args":{"CronExpression":"*/5 * * * *","Prompt":"check"}}]}"#,
    )
    .unwrap();
    std::fs::write(&tp_b, "{}\n").unwrap();

    // Write isolated conversation_summaries.db: only `agy-a` owns active subagent `agy-sub-a`.
    let ws_uri = format!("[\"file://{}\"]", ws.display());
    let db = agy_data.join("conversation_summaries.db");
    let conn = Connection::open(&db).unwrap();
    conn.execute_batch(
        "CREATE TABLE conversation_summaries (
            conversation_id TEXT PRIMARY KEY,
            title TEXT,
            status TEXT,
            not_fully_idle INTEGER,
            killed INTEGER,
            last_modified_time TEXT,
            workspace_uris TEXT,
            preview TEXT,
            parent_conversation_id TEXT,
            nesting_depth INTEGER
        );",
    )
    .unwrap();
    conn.execute(
        "INSERT INTO conversation_summaries VALUES
            ('agy-a', 'Session A', 'CASCADE_RUN_STATUS_IDLE', 1, 0, '2026-12-09T10:00:00Z', ?1, '', '', 0),
            ('agy-b', 'Session B', 'CASCADE_RUN_STATUS_IDLE', 0, 0, '2026-12-09T10:00:00Z', ?1, '', '', 0),
            ('agy-sub-a', 'Sub A', 'CASCADE_RUN_STATUS_RUNNING', 1, 0, '2026-12-09T10:00:01Z', ?1, '', 'agy-a', 1);",
        rusqlite::params![ws_uri],
    )
    .unwrap();
    drop(conn);

    let proc_a = FakeProcess::spawn();
    let proc_b = FakeProcess::spawn();

    for (cid, tp, pid) in [
        ("agy-a", &tp_a, proc_a.pid().unwrap()),
        ("agy-b", &tp_b, proc_b.pid().unwrap()),
    ] {
        let payload = json!({
            "conversationId": cid,
            "cwd": ws,
            "workspacePaths": [ws],
            "hookEventName": "SessionStart",
            "transcriptPath": tp,
        })
        .to_string();
        let mut cmd = bin();
        cmd.env("CC_MOSS_STATE_DIR", &state)
            .env("GEMINI_CONFIG_DIR", &gemini_dir)
            .env("CC_MOSS_AGY_PID", pid.to_string())
            .args(["hook", "--agent", "agy", "session-start"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = cmd.spawn().expect("spawn agy hook");
        child
            .stdin
            .take()
            .unwrap()
            .write_all(payload.as_bytes())
            .unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success(), "agy hook failed: {out:?}");
    }

    let out = bin()
        .env("CC_MOSS_STATE_DIR", &state)
        .env("GEMINI_CONFIG_DIR", &gemini_dir)
        .args(["ls", "--json", "--all"])
        .output()
        .unwrap();
    assert!(out.status.success(), "ls failed: {out:?}");
    let v: Value = serde_json::from_slice(&out.stdout).expect("valid JSON");

    let sa = find_session(&v, "agy-a");
    let sb = find_session(&v, "agy-b");
    assert_eq!(
        sa["active_tasks"],
        json!({ "background": 0, "subagent": 1, "cron": 1 })
    );
    assert_eq!(
        sb["active_tasks"],
        json!({ "background": 0, "subagent": 0, "cron": 0 }),
        "sibling AGY session in the same workspace must not inherit A's subagent"
    );
}
