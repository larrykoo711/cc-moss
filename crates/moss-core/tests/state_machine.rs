//! Slot state machine, driven by the event sequences recorded in
//! `.sdd/archive/20261016-001-cli/notes/hook-probe.md` (Claude Code 2.1.300).

use moss_core::agent::claude::ClaudeAgent;
use moss_core::agent::{Agent, HookKind};
use moss_core::event::{AttentionReason, Context, EndReason, Event, StartSource, TmuxLoc};
use moss_core::registry::Registry;
use moss_core::slot::{Slot, Status};
use serde_json::json;

/// A transcript with something you said: a session nobody spoke to is
/// closed when it exits (F62), which is not what these tests are about.
const SAID: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/said.jsonl");

fn ctx(pid: u32, now_ms: i64) -> Context {
    Context {
        pid: Some(pid),
        pid_start: Some(format!("start-{pid}")),
        tmux: Some(TmuxLoc {
            socket: "/tmp/tmux-501/test".into(),
            session_id: Some("$1".into()),
            session_name: Some("host_job-a".into()),
            pane_id: "%0".into(),
        }),
        launch_args: None,
        provider: None,
        now_ms,
    }
}

fn start(source: StartSource, id: &str, title: Option<&str>) -> Event {
    Event::Start {
        source,
        session_id: id.into(),
        cwd: "/work".into(),
        title: title.map(Into::into),
        transcript_path: Some(SAID.into()),
    }
}

fn end(id: &str, reason: &str) -> Event {
    Event::End {
        session_id: id.into(),
        reason: EndReason::parse(reason),
    }
}

fn only_slot(reg: &Registry) -> Slot {
    let slots = reg.slots().unwrap();
    assert_eq!(slots.len(), 1, "expected exactly one slot, got {slots:?}");
    slots.into_iter().next().unwrap()
}

#[test]
fn activity_refreshes_from_a_later_prompt_only() {
    let mut reg = Registry::open_in_memory().unwrap();
    reg.apply(&start(StartSource::Startup, "U1", None), &ctx(100, 1_000))
        .unwrap();
    let id = only_slot(&reg).slot_id;
    // The transcript says more happened since: taken.
    assert!(reg
        .refresh_activity(&id, "fix the login page\nand more", 5_000)
        .unwrap());
    let s = only_slot(&reg);
    assert_eq!(s.last_prompt.as_deref(), Some("fix the login page"));
    assert_eq!(s.last_active_at_ms, 5_000);
    // Older than what the registry has: left alone.
    assert!(!reg.refresh_activity(&id, "old", 2_000).unwrap());
    assert_eq!(only_slot(&reg).last_active_at_ms, 5_000);
}

#[test]
fn start_records_its_provider_with_the_running_slot() {
    // One write: whoever sees the session running also sees where its config
    // came from (a restart in between used to read "unknown" and refuse).
    let mut reg = Registry::open_in_memory().unwrap();
    let started = r#"{"keys":["ANTHROPIC_BASE_URL"],"launch_source":"unset"}"#;
    let mut c = ctx(100, 1_000);
    c.provider = Some(moss_core::event::StartedProvider {
        started: started.into(),
        seen_keys: r#"["ANTHROPIC_BASE_URL"]"#.into(),
    });
    reg.apply(&start(StartSource::Startup, "U1", Some("job-a")), &c)
        .unwrap();
    let s = only_slot(&reg);
    assert_eq!(s.status, Status::Running);
    assert_eq!(s.provider_started.as_deref(), Some(started));
    // Later events carry no provider and keep the one recorded.
    reg.apply(&start(StartSource::Compact, "U1", None), &ctx(100, 2_000))
        .unwrap();
    assert_eq!(only_slot(&reg).provider_started.as_deref(), Some(started));
}

#[test]
fn startup_creates_running_slot() {
    let mut reg = Registry::open_in_memory().unwrap();
    reg.apply(
        &start(StartSource::Startup, "U1", Some("job-a")),
        &ctx(100, 1_000),
    )
    .unwrap();

    let s = only_slot(&reg);
    assert_eq!(s.status, Status::Running);
    assert_eq!(s.session_id, "U1");
    assert_eq!(s.name.as_deref(), Some("job-a"));
    assert_eq!(s.cwd, "/work");
    assert_eq!(s.pid, Some(100));
    assert_eq!(s.tmux.as_ref().unwrap().pane_id, "%0");
    assert_eq!(s.created_at_ms, 1_000);
    assert_eq!(s.last_active_at_ms, 1_000);
}

#[test]
fn startup_outside_tmux_has_null_tmux() {
    let mut reg = Registry::open_in_memory().unwrap();
    let mut c = ctx(100, 1_000);
    c.tmux = None;
    reg.apply(&start(StartSource::Startup, "U1", None), &c)
        .unwrap();
    assert!(only_slot(&reg).tmux.is_none());
}

#[test]
fn clear_rotates_id_in_same_slot() {
    let mut reg = Registry::open_in_memory().unwrap();
    reg.apply(
        &start(StartSource::Startup, "U1", Some("job-b")),
        &ctx(100, 1_000),
    )
    .unwrap();
    // F4: SessionEnd(clear) for the old id, then SessionStart(clear) for the new id, same pid.
    reg.apply(&end("U1", "clear"), &ctx(100, 2_000)).unwrap();
    reg.apply(
        &start(StartSource::Clear, "U2", Some("job-b")),
        &ctx(100, 2_001),
    )
    .unwrap();

    let s = only_slot(&reg);
    assert_eq!(s.status, Status::Running);
    assert_eq!(s.session_id, "U2");
    assert_eq!(s.session_ids, vec!["U1".to_string(), "U2".to_string()]);
    assert_eq!(s.name.as_deref(), Some("job-b"));
}

#[test]
fn compact_rotates_like_clear() {
    let mut reg = Registry::open_in_memory().unwrap();
    reg.apply(&start(StartSource::Startup, "U1", None), &ctx(100, 1_000))
        .unwrap();
    reg.apply(&start(StartSource::Compact, "U2", None), &ctx(100, 2_000))
        .unwrap();
    let s = only_slot(&reg);
    assert_eq!(s.session_ids, vec!["U1".to_string(), "U2".to_string()]);
}

#[test]
fn clear_and_compact_keep_the_folder_it_started_in() {
    // The process has moved into a worktree since; `claude --resume` still
    // needs the folder it started in.
    let moved = |source, id: &str| Event::Start {
        source,
        session_id: id.into(),
        cwd: "/work/.claude/worktrees/agent-1".into(),
        title: None,
        transcript_path: Some(SAID.into()),
    };
    let mut reg = Registry::open_in_memory().unwrap();
    reg.apply(&start(StartSource::Startup, "U1", None), &ctx(100, 1_000))
        .unwrap();
    reg.apply(&moved(StartSource::Compact, "U2"), &ctx(100, 2_000))
        .unwrap();
    assert_eq!(only_slot(&reg).cwd, "/work");
    reg.apply(&moved(StartSource::Clear, "U3"), &ctx(100, 3_000))
        .unwrap();
    assert_eq!(only_slot(&reg).cwd, "/work");
    // A resume starts where it is run: that folder is the session's now.
    reg.apply(&moved(StartSource::Resume, "U3"), &ctx(200, 4_000))
        .unwrap();
    assert_eq!(only_slot(&reg).cwd, "/work/.claude/worktrees/agent-1");
}

#[test]
fn end_reason_matrix() {
    let cases = [
        ("prompt_input_exit", Status::Closed),
        ("logout", Status::Closed),
        ("other", Status::Interrupted),
        ("something_new", Status::Interrupted),
        ("clear", Status::Running),
    ];
    for (reason, want) in cases {
        let mut reg = Registry::open_in_memory().unwrap();
        reg.apply(&start(StartSource::Startup, "U1", None), &ctx(100, 1_000))
            .unwrap();
        reg.apply(&end("U1", reason), &ctx(100, 5_000)).unwrap();
        let s = only_slot(&reg);
        assert_eq!(s.status, want, "reason={reason}");
        if want == Status::Running {
            assert_eq!(s.end_reason, None, "reason={reason}");
            assert_eq!(s.ended_at_ms, None, "reason={reason}");
        } else {
            assert_eq!(s.end_reason.as_deref(), Some(reason), "reason={reason}");
            assert_eq!(s.ended_at_ms, Some(5_000), "reason={reason}");
        }
    }
}

#[test]
fn end_other_marks_interrupted() {
    let mut reg = Registry::open_in_memory().unwrap();
    reg.apply(&start(StartSource::Startup, "U1", None), &ctx(100, 1_000))
        .unwrap();
    reg.apply(&end("U1", "other"), &ctx(100, 2_000)).unwrap();
    assert_eq!(only_slot(&reg).status, Status::Interrupted);
}

#[test]
fn resume_reuses_slot() {
    let mut reg = Registry::open_in_memory().unwrap();
    reg.apply(
        &start(StartSource::Startup, "U1", Some("job-a")),
        &ctx(100, 1_000),
    )
    .unwrap();
    reg.apply(
        &start(StartSource::Clear, "U2", Some("job-a")),
        &ctx(100, 1_500),
    )
    .unwrap();
    reg.apply(&end("U2", "other"), &ctx(100, 2_000)).unwrap();
    // After a reboot: resumed with the latest id under a new pid (F9).
    reg.apply(
        &start(StartSource::Resume, "U2", Some("job-a")),
        &ctx(200, 9_000),
    )
    .unwrap();

    let s = only_slot(&reg);
    assert_eq!(s.status, Status::Running);
    assert_eq!(s.pid, Some(200));
    assert_eq!(s.session_id, "U2");
    assert_eq!(s.end_reason, None);
    assert_eq!(s.ended_at_ms, None);
    assert_eq!(s.last_active_at_ms, 9_000);
}

#[test]
fn resume_of_older_id_still_finds_slot() {
    let mut reg = Registry::open_in_memory().unwrap();
    reg.apply(&start(StartSource::Startup, "U1", None), &ctx(100, 1_000))
        .unwrap();
    reg.apply(&start(StartSource::Clear, "U2", None), &ctx(100, 1_500))
        .unwrap();
    reg.apply(&end("U2", "other"), &ctx(100, 2_000)).unwrap();
    reg.apply(&start(StartSource::Resume, "U1", None), &ctx(300, 3_000))
        .unwrap();
    let s = only_slot(&reg);
    assert_eq!(s.session_id, "U1");
    assert_eq!(s.status, Status::Running);
}

#[test]
fn prompt_updates_name_and_activity() {
    let mut reg = Registry::open_in_memory().unwrap();
    reg.apply(
        &start(StartSource::Startup, "U1", Some("job-a")),
        &ctx(100, 1_000),
    )
    .unwrap();
    // F2/F3: /rename fires nothing; the next prompt carries the new title.
    reg.apply(
        &Event::Prompt {
            session_id: "U1".into(),
            title: Some("job-b".into()),
            prompt: None,
        },
        &ctx(100, 4_000),
    )
    .unwrap();
    let s = only_slot(&reg);
    assert_eq!(s.name.as_deref(), Some("job-b"));
    assert_eq!(s.last_active_at_ms, 4_000);
}

#[test]
fn prompt_without_title_keeps_name() {
    let mut reg = Registry::open_in_memory().unwrap();
    reg.apply(
        &start(StartSource::Startup, "U1", Some("job-a")),
        &ctx(100, 1_000),
    )
    .unwrap();
    reg.apply(
        &Event::Prompt {
            session_id: "U1".into(),
            title: None,
            prompt: None,
        },
        &ctx(100, 4_000),
    )
    .unwrap();
    assert_eq!(only_slot(&reg).name.as_deref(), Some("job-a"));
}

#[test]
fn stop_updates_activity_only() {
    let mut reg = Registry::open_in_memory().unwrap();
    reg.apply(
        &start(StartSource::Startup, "U1", Some("job-a")),
        &ctx(100, 1_000),
    )
    .unwrap();
    reg.apply(
        &Event::Stop {
            session_id: "U1".into(),
        },
        &ctx(100, 7_000),
    )
    .unwrap();
    let s = only_slot(&reg);
    assert_eq!(s.last_active_at_ms, 7_000);
    assert_eq!(s.status, Status::Running);
    assert_eq!(s.name.as_deref(), Some("job-a"));
}

#[test]
fn end_for_unknown_session_is_ignored() {
    let mut reg = Registry::open_in_memory().unwrap();
    reg.apply(&end("nope", "other"), &ctx(100, 1_000)).unwrap();
    assert!(reg.slots().unwrap().is_empty());
}

#[test]
fn end_for_superseded_id_is_ignored() {
    let mut reg = Registry::open_in_memory().unwrap();
    reg.apply(&start(StartSource::Startup, "U1", None), &ctx(100, 1_000))
        .unwrap();
    reg.apply(&start(StartSource::Clear, "U2", None), &ctx(100, 1_500))
        .unwrap();
    // A late End for the pre-clear id must not close the live slot.
    reg.apply(&end("U1", "prompt_input_exit"), &ctx(100, 2_000))
        .unwrap();
    assert_eq!(only_slot(&reg).status, Status::Running);
}

#[test]
fn separate_processes_get_separate_slots() {
    let mut reg = Registry::open_in_memory().unwrap();
    reg.apply(&start(StartSource::Startup, "U1", None), &ctx(100, 1_000))
        .unwrap();
    reg.apply(&start(StartSource::Startup, "V1", None), &ctx(101, 1_000))
        .unwrap();
    assert_eq!(reg.slots().unwrap().len(), 2);
}

#[test]
fn effective_status_rules() {
    let mut reg = Registry::open_in_memory().unwrap();
    reg.apply(&start(StartSource::Startup, "U1", None), &ctx(100, 1_000))
        .unwrap();
    let s = only_slot(&reg);
    assert_eq!(s.effective_status_since(|_, _| true, None), Status::Running);
    assert_eq!(
        s.effective_status_since(|_, _| false, None),
        Status::Interrupted
    );

    let mut no_pid = s.clone();
    no_pid.pid = None;
    assert_eq!(
        no_pid.effective_status_since(|_, _| false, None),
        Status::Running
    );

    let mut closed = s;
    closed.status = Status::Closed;
    assert_eq!(
        closed.effective_status_since(|_, _| false, None),
        Status::Closed
    );
}

// ── Review round 1 (2026-10-15): cases found by the independent reviewer and probes F10–F13 ──

fn alive(_: u32, _: Option<&str>) -> bool {
    true
}

#[test]
fn in_session_resume_closes_the_session_left_behind() {
    // F11: `/resume <first>` inside the second session's process.
    let mut reg = Registry::open_in_memory().unwrap();
    reg.apply(
        &start(StartSource::Startup, "FIRST", Some("first")),
        &ctx(100, 1_000),
    )
    .unwrap();
    reg.apply(&end("FIRST", "prompt_input_exit"), &ctx(100, 2_000))
        .unwrap();
    reg.apply(
        &start(StartSource::Startup, "SECOND", Some("second")),
        &ctx(200, 3_000),
    )
    .unwrap();
    reg.apply(&end("SECOND", "resume"), &ctx(200, 4_000))
        .unwrap();
    reg.apply_with(
        &start(StartSource::Resume, "FIRST", Some("first")),
        &ctx(200, 4_001),
        &alive,
    )
    .unwrap();

    let slots = reg.slots().unwrap();
    let by_name = |n: &str| slots.iter().find(|s| s.name.as_deref() == Some(n)).unwrap();
    assert_eq!(by_name("second").status, Status::Closed);
    assert_eq!(by_name("first").status, Status::Running);
    assert_eq!(by_name("first").pid, Some(200));
}

#[test]
fn start_closes_other_running_slot_of_same_process() {
    // Defence in depth for F11 when the End(resume) was lost.
    let mut reg = Registry::open_in_memory().unwrap();
    reg.apply(
        &start(StartSource::Startup, "A", Some("a")),
        &ctx(100, 1_000),
    )
    .unwrap();
    reg.apply(
        &start(StartSource::Startup, "B", Some("b")),
        &ctx(200, 1_000),
    )
    .unwrap();
    reg.apply_with(
        &start(StartSource::Resume, "A", Some("a")),
        &ctx(200, 2_000),
        &alive,
    )
    .unwrap();
    let slots = reg.slots().unwrap();
    let b = slots
        .iter()
        .find(|s| s.name.as_deref() == Some("b"))
        .unwrap();
    assert_eq!(b.status, Status::Closed);
    assert_eq!(b.end_reason.as_deref(), Some("switched"));
}

#[test]
fn resume_of_id_owned_by_live_slot_creates_new_slot() {
    // Reviewer I3: another process resumes an id from a slot whose process is alive.
    let mut reg = Registry::open_in_memory().unwrap();
    reg.apply(
        &start(StartSource::Startup, "A", Some("x")),
        &ctx(100, 1_000),
    )
    .unwrap();
    reg.apply(&start(StartSource::Clear, "B", Some("x")), &ctx(100, 1_500))
        .unwrap();
    reg.apply_with(
        &start(StartSource::Resume, "A", Some("x")),
        &ctx(300, 2_000),
        &alive,
    )
    .unwrap();

    let slots = reg.slots().unwrap();
    assert_eq!(slots.len(), 2);
    let live = slots.iter().find(|s| s.pid == Some(100)).unwrap();
    assert_eq!(live.session_id, "B");
    assert_eq!(live.status, Status::Running);
    let fork = slots.iter().find(|s| s.pid == Some(300)).unwrap();
    assert_eq!(fork.session_id, "A");

    // The original process keeps receiving its own events.
    reg.apply(&end("B", "other"), &ctx(100, 3_000)).unwrap();
    let slots = reg.slots().unwrap();
    assert_eq!(
        slots.iter().find(|s| s.pid == Some(100)).unwrap().status,
        Status::Interrupted
    );
}

#[test]
fn clear_does_not_attach_to_dead_slot_with_reused_pid() {
    // Reviewer I2: pid 100 was reused after a crash; pid_start differs.
    let mut reg = Registry::open_in_memory().unwrap();
    reg.apply(
        &start(StartSource::Startup, "OLD", Some("old")),
        &ctx(100, 1_000),
    )
    .unwrap();
    let mut reused = ctx(100, 9_000);
    reused.pid_start = Some("another-process".into());
    reg.apply(&start(StartSource::Clear, "NEW", Some("new")), &reused)
        .unwrap();

    let slots = reg.slots().unwrap();
    assert_eq!(slots.len(), 2, "{slots:?}");
    let old = slots
        .iter()
        .find(|s| s.name.as_deref() == Some("old"))
        .unwrap();
    assert_eq!(old.session_id, "OLD");
}

#[test]
fn prompt_repairs_a_lost_resume() {
    // Reviewer I1: SessionStart(resume) was dropped; the next prompt comes from the new pid.
    let mut reg = Registry::open_in_memory().unwrap();
    reg.apply(
        &start(StartSource::Startup, "A", Some("a")),
        &ctx(100, 1_000),
    )
    .unwrap();
    reg.apply(&end("A", "other"), &ctx(100, 2_000)).unwrap();
    reg.apply(
        &Event::Prompt {
            session_id: "A".into(),
            title: None,
            prompt: None,
        },
        &ctx(400, 5_000),
    )
    .unwrap();
    let s = only_slot(&reg);
    assert_eq!(s.status, Status::Running);
    assert_eq!(s.pid, Some(400));
    assert_eq!(s.pid_start.as_deref(), Some("start-400"));
    assert_eq!(s.end_reason, None);
}

#[test]
fn missing_pid_does_not_erase_known_pid() {
    // Reviewer I4.
    let mut reg = Registry::open_in_memory().unwrap();
    reg.apply(&start(StartSource::Startup, "A", None), &ctx(100, 1_000))
        .unwrap();
    let mut no_pid = ctx(0, 2_000);
    no_pid.pid = None;
    no_pid.pid_start = None;
    reg.apply(&start(StartSource::Startup, "A", None), &no_pid)
        .unwrap();
    assert_eq!(only_slot(&reg).pid, Some(100));
}

#[test]
fn clear_without_pid_matches_by_tmux_pane() {
    // Reviewer I4: fall back to the pane when CLAUDE_PID is missing.
    let mut reg = Registry::open_in_memory().unwrap();
    let mut c = ctx(0, 1_000);
    c.pid = None;
    c.pid_start = None;
    reg.apply(&start(StartSource::Startup, "A", None), &c)
        .unwrap();
    reg.apply(&start(StartSource::Clear, "B", None), &c)
        .unwrap();
    let s = only_slot(&reg);
    assert_eq!(s.session_ids, vec!["A".to_string(), "B".to_string()]);
}

// ── Review round 2 (2026-10-15): regressions found while verifying round 1 ──

fn proc_ctx(pid: u32, pid_start: Option<&str>, now_ms: i64) -> Context {
    Context {
        pid: Some(pid),
        pid_start: pid_start.map(String::from),
        tmux: None,
        launch_args: None,
        provider: None,
        now_ms,
    }
}

#[test]
fn unknown_start_time_never_closes_another_slot() {
    // Reviewer R2: crashed slot A (pid 500); after reboot a new process reuses
    // pid 500 and its `ps` lookup timed out, so its start time is unknown.
    let mut reg = Registry::open_in_memory().unwrap();
    reg.apply(
        &start(StartSource::Startup, "A", None),
        &proc_ctx(500, Some("t0"), 1),
    )
    .unwrap();
    reg.apply(
        &start(StartSource::Startup, "B", None),
        &proc_ctx(500, None, 2),
    )
    .unwrap();
    let slots = reg.slots().unwrap();
    let a = slots.iter().find(|s| s.session_id == "A").unwrap();
    assert_ne!(a.status, Status::Closed, "crashed A was silently closed");
}

#[test]
fn two_live_processes_on_one_conversation_stay_separate() {
    // Reviewer R1: P runs A in slot X; Q resumes A and gets slot Y.
    let mut reg = Registry::open_in_memory().unwrap();
    let p = proc_ctx(100, Some("p"), 1);
    let q = proc_ctx(200, Some("q"), 2);
    reg.apply_with(&start(StartSource::Startup, "A", None), &p, &alive)
        .unwrap();
    reg.apply_with(&start(StartSource::Resume, "A", None), &q, &alive)
        .unwrap();
    // P keeps typing, then exits.
    let p3 = proc_ctx(100, Some("p"), 3);
    reg.apply_with(
        &Event::Prompt {
            session_id: "A".into(),
            title: None,
            prompt: None,
        },
        &p3,
        &alive,
    )
    .unwrap();
    let p4 = proc_ctx(100, Some("p"), 4);
    reg.apply_with(&end("A", "prompt_input_exit"), &p4, &alive)
        .unwrap();

    let slots = reg.slots().unwrap();
    let running: Vec<_> = slots
        .iter()
        .filter(|s| s.status == Status::Running)
        .map(|s| s.pid)
        .collect();
    assert_eq!(
        running,
        vec![Some(200)],
        "only Q should be running: {slots:?}"
    );
    let q_slot = slots.iter().find(|s| s.pid == Some(200)).unwrap();
    assert_eq!(q_slot.session_ids, vec!["A".to_string()]);
}

#[test]
fn same_process_does_not_revive_a_closed_slot() {
    // Reviewer M1: a stray event from the same process after it closed.
    let mut reg = Registry::open_in_memory().unwrap();
    let p = proc_ctx(100, Some("p"), 1);
    reg.apply(&start(StartSource::Startup, "A", None), &p)
        .unwrap();
    reg.apply(&end("A", "prompt_input_exit"), &proc_ctx(100, Some("p"), 2))
        .unwrap();
    reg.apply(
        &Event::Stop {
            session_id: "A".into(),
        },
        &proc_ctx(100, Some("p"), 3),
    )
    .unwrap();
    assert_eq!(only_slot(&reg).status, Status::Closed);
}

#[test]
fn unprovable_caller_does_not_steal_a_live_slot() {
    // P's `ps` lookup timed out, so its prompt cannot be matched to its own
    // slot and lands on Q's (most recently active). It must not take it over.
    let mut reg = Registry::open_in_memory().unwrap();
    reg.apply_with(
        &start(StartSource::Startup, "A", None),
        &proc_ctx(100, Some("p"), 1),
        &alive,
    )
    .unwrap();
    reg.apply_with(
        &start(StartSource::Resume, "A", None),
        &proc_ctx(200, Some("q"), 2),
        &alive,
    )
    .unwrap();
    reg.apply_with(
        &Event::Prompt {
            session_id: "A".into(),
            title: None,
            prompt: None,
        },
        &proc_ctx(100, None, 3),
        &alive,
    )
    .unwrap();
    let slots = reg.slots().unwrap();
    let mut pids: Vec<_> = slots.iter().map(|s| s.pid).collect();
    pids.sort();
    assert_eq!(pids, vec![Some(100), Some(200)], "{slots:?}");
}

// ── T1.4 review round 2: restore marks and process identity ──

fn restored_loc() -> TmuxLoc {
    TmuxLoc {
        socket: "/s".into(),
        session_id: Some("$0".into()),
        session_name: Some("x".into()),
        pane_id: "%0".into(),
    }
}

#[test]
fn restore_mark_does_not_let_a_later_process_steal_the_slot() {
    // Reviewer (b): the restored process's SessionStart was lost and the mark
    // stayed; hours later another process resumes the same conversation.
    let mut reg = Registry::open_in_memory().unwrap();
    reg.apply_with(
        &start(StartSource::Startup, "X", None),
        &proc_ctx(100, Some("s100"), 1_000),
        &alive,
    )
    .unwrap();
    let snap = reg.slots().unwrap().remove(0);
    assert!(reg.claim_restore(&snap, 10_000_000).unwrap());
    reg.set_restored_process(
        &snap.slot_id,
        200,
        Some("s200"),
        &restored_loc(),
        10_000_000,
    )
    .unwrap();
    reg.apply_with(
        &start(StartSource::Resume, "X", None),
        &proc_ctx(300, Some("s300"), 50_000_000),
        &alive,
    )
    .unwrap();
    let slots = reg.slots().unwrap();
    assert_eq!(
        slots.len(),
        2,
        "the later process gets its own slot: {slots:?}"
    );
    assert!(
        slots.iter().any(|s| s.pid == Some(200)),
        "restored process still tracked"
    );
}

#[test]
fn restore_mark_adopts_only_on_resume_start_within_window() {
    // A wrapper's child reports in right after the restore: it adopts the slot.
    let mut reg = Registry::open_in_memory().unwrap();
    reg.apply_with(
        &start(StartSource::Startup, "X", None),
        &proc_ctx(100, Some("s100"), 1_000),
        &alive,
    )
    .unwrap();
    let snap = reg.slots().unwrap().remove(0);
    assert!(reg.claim_restore(&snap, 10_000_000).unwrap());
    reg.set_restored_process(
        &snap.slot_id,
        200,
        Some("s200"),
        &restored_loc(),
        10_000_000,
    )
    .unwrap();
    // A stray prompt from another process does not take it over...
    reg.apply_with(
        &Event::Prompt {
            session_id: "X".into(),
            title: None,
            prompt: None,
        },
        &proc_ctx(400, Some("s400"), 10_000_500),
        &alive,
    )
    .unwrap();
    assert_eq!(only_slot(&reg).pid, Some(200));
    // ...but the resumed child's SessionStart does.
    reg.apply_with(
        &start(StartSource::Resume, "X", None),
        &proc_ctx(201, Some("s201"), 10_001_000),
        &alive,
    )
    .unwrap();
    let s = only_slot(&reg);
    assert_eq!(s.pid, Some(201));
    assert_eq!(s.restore_started_at_ms, None);
}

#[test]
fn claim_fails_if_a_hook_touched_the_slot_after_planning() {
    // Reviewer (c): the user resumed the conversation by hand while restore waited at [y/N].
    let mut reg = Registry::open_in_memory().unwrap();
    reg.apply(
        &start(StartSource::Startup, "X", None),
        &proc_ctx(100, Some("s100"), 1_000),
    )
    .unwrap();
    let snap = reg.slots().unwrap().remove(0);
    reg.apply(
        &start(StartSource::Resume, "X", None),
        &proc_ctx(300, Some("s300"), 6_000),
    )
    .unwrap();
    assert!(!reg.claim_restore(&snap, 70_000).unwrap());
}

#[test]
fn pid_recorded_before_boot_is_dead() {
    // Reviewer (a): start time unknown and the pid reused after a reboot.
    let mut reg = Registry::open_in_memory().unwrap();
    reg.apply(
        &start(StartSource::Startup, "X", None),
        &proc_ctx(512, None, 1_000),
    )
    .unwrap();
    reg.apply(&end("X", "other"), &proc_ctx(512, None, 2_000))
        .unwrap();
    let s = only_slot(&reg);
    // pid 512 now belongs to some daemon, but the machine booted at t=5_000.
    assert_eq!(
        s.effective_status_since(|_, _| true, Some(5_000)),
        Status::Interrupted
    );
    assert_eq!(
        s.effective_status_since(|_, _| true, Some(500)),
        Status::Running
    );
}

#[test]
fn a_process_with_a_known_start_is_judged_by_it_across_a_reboot() {
    // Adopted after a reboot: the transcript was last written before boot,
    // but the process (start time on record) runs now. The start time
    // already tells a reused pid from this one, so the boot time must not
    // call it dead (CI runners boot minutes before the tests run).
    let mut reg = Registry::open_in_memory().unwrap();
    reg.apply(
        &start(StartSource::Resume, "X", None),
        &proc_ctx(512, Some("s512"), 1_000),
    )
    .unwrap();
    let s = only_slot(&reg);
    assert_eq!(
        s.effective_status_since(|_, start| start == Some("s512"), Some(5_000)),
        Status::Running
    );
    // A different process under that pid is still told apart by its start.
    assert_eq!(
        s.effective_status_since(|_, _| false, Some(5_000)),
        Status::Interrupted
    );
}

#[test]
fn end_after_user_close_keeps_closed() {
    // T2.1: the picker kills a session (Ctrl-X) and closes its slot; claude
    // then gets SIGHUP and reports SessionEnd(other) a moment later.
    let mut reg = Registry::open_in_memory().unwrap();
    reg.apply(
        &start(StartSource::Startup, "A", Some("a")),
        &ctx(100, 1_000),
    )
    .unwrap();
    let id = only_slot(&reg).slot_id;
    reg.close_by_user(&id, 2_000).unwrap();
    reg.apply(&end("A", "other"), &ctx(100, 2_001)).unwrap();
    let s = only_slot(&reg);
    assert_eq!(s.status, Status::Closed);
    assert_eq!(s.end_reason.as_deref(), Some("closed-by-user"));
}

#[test]
fn prompt_and_stop_track_busy() {
    let mut reg = Registry::open_in_memory().unwrap();
    reg.apply(
        &start(StartSource::Startup, "A", Some("a")),
        &ctx(100, 1_000),
    )
    .unwrap();
    assert!(!only_slot(&reg).busy);
    let long = format!("  fix the {} bug\nsecond line ignored", "x".repeat(300));
    reg.apply(
        &Event::Prompt {
            session_id: "A".into(),
            title: None,
            prompt: Some(long),
        },
        &ctx(100, 2_000),
    )
    .unwrap();
    let s = only_slot(&reg);
    assert!(s.busy);
    let preview = s.last_prompt.unwrap();
    assert!(preview.starts_with("fix the xxx"), "{preview}");
    assert_eq!(preview.chars().count(), 200);
    reg.apply(
        &Event::Stop {
            session_id: "A".into(),
        },
        &ctx(100, 3_000),
    )
    .unwrap();
    assert!(!only_slot(&reg).busy);
    // A prompt without text keeps the previous preview.
    reg.apply(
        &Event::Prompt {
            session_id: "A".into(),
            title: None,
            prompt: None,
        },
        &ctx(100, 4_000),
    )
    .unwrap();
    assert!(only_slot(&reg).busy);
    assert!(only_slot(&reg).last_prompt.is_some());
    reg.apply(&end("A", "other"), &ctx(100, 5_000)).unwrap();
    assert!(!only_slot(&reg).busy);
}

#[test]
fn set_name_fills_a_missing_name() {
    let mut reg = Registry::open_in_memory().unwrap();
    reg.apply(&start(StartSource::Resume, "A", None), &ctx(100, 1_000))
        .unwrap();
    let id = only_slot(&reg).slot_id;
    reg.set_name(&id, "job-final").unwrap();
    assert_eq!(only_slot(&reg).name.as_deref(), Some("job-final"));
}

#[test]
fn backfill_picks_up_a_rename_made_after_an_earlier_look() {
    use std::io::Write;
    let mut scanned = std::collections::HashMap::new();
    let mut t = tempfile::NamedTempFile::new().unwrap();
    writeln!(t, r#"{{"type":"user","message":"hi"}}"#).unwrap();
    let mut reg = Registry::open_in_memory().unwrap();
    let event = Event::Start {
        source: StartSource::Resume,
        session_id: "A".into(),
        cwd: "/work".into(),
        title: None,
        transcript_path: Some(t.path().to_string_lossy().into_owned()),
    };
    reg.apply(&event, &ctx(100, 1_000)).unwrap();
    assert_eq!(reg.backfill_names(&mut scanned).unwrap().len(), 0);
    writeln!(t, r#"{{"type":"custom-title","customTitle":"job-late"}}"#).unwrap();
    assert_eq!(reg.backfill_names(&mut scanned).unwrap().len(), 1);
    assert_eq!(only_slot(&reg).name.as_deref(), Some("job-late"));
}

/// `/rename` fires no hook: a named session renamed while idle is picked up
/// from its transcript at the next look (the panel's rename form relies on it).
#[test]
fn backfill_follows_a_rename_of_a_named_session() {
    use std::io::Write;
    let mut scanned = std::collections::HashMap::new();
    let mut t = tempfile::NamedTempFile::new().unwrap();
    writeln!(t, r#"{{"type":"custom-title","customTitle":"webshop"}}"#).unwrap();
    let mut reg = Registry::open_in_memory().unwrap();
    let event = Event::Start {
        source: StartSource::Startup,
        session_id: "A".into(),
        cwd: "/work".into(),
        title: Some("webshop".into()),
        transcript_path: Some(t.path().to_string_lossy().into_owned()),
    };
    reg.apply(&event, &ctx(100, 1_000)).unwrap();
    assert!(
        reg.backfill_names(&mut scanned).unwrap().is_empty(),
        "same name: nothing to do"
    );
    writeln!(t, r#"{{"type":"custom-title","customTitle":"azure-tier"}}"#).unwrap();
    let renamed = reg.backfill_names(&mut scanned).unwrap();
    assert_eq!(renamed, vec![only_slot(&reg).slot_id.clone()]);
    assert_eq!(only_slot(&reg).name.as_deref(), Some("azure-tier"));
}

// ---- Event stream and attention (T2.1) ----

fn prompt(id: &str, title: Option<&str>) -> Event {
    Event::Prompt {
        session_id: id.into(),
        title: title.map(Into::into),
        prompt: Some("do the thing".into()),
    }
}

fn stop(id: &str) -> Event {
    Event::Stop {
        session_id: id.into(),
    }
}

fn attention(id: &str, reason: AttentionReason) -> Event {
    Event::Attention {
        session_id: id.into(),
        reason,
        message: Some("Claude needs your permission".into()),
    }
}

fn tool_done(id: &str) -> Event {
    Event::ToolDone {
        session_id: id.into(),
    }
}

/// `(kind, detail)` of every recorded event, in order.
fn events(reg: &Registry) -> Vec<(String, serde_json::Value)> {
    reg.events(Some(0), 10_000)
        .unwrap()
        .into_iter()
        .map(|e| (e.kind, e.detail))
        .collect()
}

fn kinds(reg: &Registry) -> Vec<String> {
    events(reg).into_iter().map(|(k, _)| k).collect()
}

#[test]
fn events_started_working_finished() {
    let mut reg = Registry::open_in_memory().unwrap();
    reg.apply(
        &start(StartSource::Startup, "U1", Some("job-a")),
        &ctx(100, 1_000),
    )
    .unwrap();
    reg.apply(&prompt("U1", Some("job-a")), &ctx(100, 2_000))
        .unwrap();
    // Still busy: a second prompt is not a second `working`.
    reg.apply(&prompt("U1", None), &ctx(100, 2_500)).unwrap();
    reg.apply(&stop("U1"), &ctx(100, 3_000)).unwrap();
    // Already idle: a second Stop is not a second `finished`.
    reg.apply(&stop("U1"), &ctx(100, 3_500)).unwrap();

    assert_eq!(kinds(&reg), ["started", "working", "finished"]);
    assert_eq!(events(&reg)[0].1, json!({ "source": "startup" }));
    assert_eq!(events(&reg)[1].1, json!({}), "no prompt text in events");
    let e = &reg.events(None, 500).unwrap()[0];
    assert_eq!(e.name.as_deref(), Some("job-a"));
    assert_eq!(e.at_ms, 1_000);
}

#[test]
fn events_started_on_resume_but_not_on_clear() {
    let mut reg = Registry::open_in_memory().unwrap();
    reg.apply(&start(StartSource::Startup, "U1", None), &ctx(100, 1_000))
        .unwrap();
    reg.apply(&end("U1", "clear"), &ctx(100, 1_500)).unwrap();
    reg.apply(&start(StartSource::Clear, "U2", None), &ctx(100, 1_501))
        .unwrap();
    reg.apply(&start(StartSource::Compact, "U3", None), &ctx(100, 1_600))
        .unwrap();
    reg.apply(&end("U3", "other"), &ctx(100, 2_000)).unwrap();
    reg.apply(&start(StartSource::Resume, "U3", None), &ctx(200, 3_000))
        .unwrap();
    assert_eq!(kinds(&reg), ["started", "interrupted", "started"]);
    assert_eq!(events(&reg)[2].1, json!({ "source": "resume" }));
}

#[test]
fn events_rename() {
    let mut reg = Registry::open_in_memory().unwrap();
    reg.apply(
        &start(StartSource::Startup, "U1", Some("job-a")),
        &ctx(100, 1_000),
    )
    .unwrap();
    reg.apply(&prompt("U1", Some("job-a")), &ctx(100, 2_000))
        .unwrap();
    reg.apply(&prompt("U1", Some("job-b")), &ctx(100, 3_000))
        .unwrap();
    let slot = only_slot(&reg);
    reg.set_name(&slot.slot_id, "job-c").unwrap();
    reg.set_name(&slot.slot_id, "job-c").unwrap();

    let renames: Vec<_> = events(&reg)
        .into_iter()
        .filter(|(k, _)| k == "renamed")
        .map(|(_, d)| d)
        .collect();
    assert_eq!(
        renames,
        [
            json!({ "from": "job-a", "to": "job-b" }),
            json!({ "from": "job-b", "to": "job-c" }),
        ]
    );
}

#[test]
fn events_end_closed_vs_interrupted() {
    for (reason, want) in [
        ("prompt_input_exit", Some("ended")),
        ("logout", Some("ended")),
        ("other", Some("interrupted")),
        ("clear", None),
    ] {
        let mut reg = Registry::open_in_memory().unwrap();
        reg.apply(&start(StartSource::Startup, "U1", None), &ctx(100, 1_000))
            .unwrap();
        reg.apply(&end("U1", reason), &ctx(100, 2_000)).unwrap();
        let got = events(&reg);
        match want {
            Some(kind) => {
                assert_eq!(got.len(), 2, "{reason}: {got:?}");
                assert_eq!(got[1], (kind.to_string(), json!({ "reason": reason })));
            }
            None => assert_eq!(got.len(), 1, "{reason}: {got:?}"),
        }
    }

    // Closed by the user, then the killed process reports SessionEnd(other):
    // one `closed`, no `interrupted`.
    let mut reg = Registry::open_in_memory().unwrap();
    reg.apply(&start(StartSource::Startup, "U1", None), &ctx(100, 1_000))
        .unwrap();
    let id = only_slot(&reg).slot_id;
    reg.close_by_user(&id, 1_500).unwrap();
    reg.apply(&end("U1", "other"), &ctx(100, 2_000)).unwrap();
    assert_eq!(kinds(&reg), ["started", "closed"]);
}

#[test]
fn events_interrupted_once_per_interruption() {
    let mut reg = Registry::open_in_memory().unwrap();
    reg.apply(&start(StartSource::Startup, "U1", None), &ctx(100, 1_000))
        .unwrap();
    reg.apply(&end("U1", "other"), &ctx(100, 2_000)).unwrap();
    let id = only_slot(&reg).slot_id;
    // Reconcile later sees the process gone too: already reported.
    assert!(!reg.record_lost(&id, 3_000).unwrap());
    reg.apply(&start(StartSource::Resume, "U1", None), &ctx(200, 4_000))
        .unwrap();
    // A second crash is a second interruption.
    assert!(reg.record_lost(&id, 5_000).unwrap());
    assert!(!reg.record_lost(&id, 6_000).unwrap());
    assert_eq!(
        kinds(&reg),
        ["started", "interrupted", "started", "interrupted"]
    );
}

#[test]
fn moss_reads_the_registry_but_never_writes_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("registry.db");
    {
        let mut reg = Registry::open(&path).unwrap();
        reg.apply(
            &start(StartSource::Startup, "U1", Some("api")),
            &ctx(100, 1_000),
        )
        .unwrap();
    }
    let ro = Registry::open_read_only(&path).unwrap();
    assert!(ro.read_only());
    assert_eq!(ro.slots().unwrap().len(), 1, "reads work");
    let id = ro.slots().unwrap()[0].slot_id.clone();
    assert!(ro.set_name(&id, "evil").is_err(), "writes do not");
    assert_eq!(
        Registry::open(&path).unwrap().slots().unwrap()[0]
            .name
            .as_deref(),
        Some("api")
    );
    // Who reads only: Moss's processes, except cc-moss's own hooks.
    assert!(moss_core::registry::opens_read_only(Some("moss"), false));
    assert!(!moss_core::registry::opens_read_only(Some("moss"), true));
    assert!(!moss_core::registry::opens_read_only(None, false));
}

#[test]
fn a_late_end_from_an_old_process_leaves_the_new_one_running() {
    let mut reg = Registry::open_in_memory().unwrap();
    reg.apply(
        &start(StartSource::Startup, "U1", Some("api")),
        &ctx(100, 1_000),
    )
    .unwrap();
    // Resumed elsewhere (adopt, restore): a new process runs the session.
    reg.apply(
        &start(StartSource::Resume, "U1", Some("api")),
        &ctx(200, 2_000),
    )
    .unwrap();
    // The old process's SessionEnd arrives late.
    reg.apply(&end("U1", "other"), &ctx(100, 3_000)).unwrap();
    let s = only_slot(&reg);
    assert_eq!(s.status, Status::Running, "{s:?}");
    assert_eq!(s.pid, Some(200));
    // Its own end still counts.
    reg.apply(&end("U1", "other"), &ctx(200, 4_000)).unwrap();
    assert_eq!(only_slot(&reg).status, Status::Interrupted);
}

#[test]
fn events_between_look_back_at_one_slot_and_moment() {
    let mut reg = Registry::open_in_memory().unwrap();
    reg.apply(&start(StartSource::Startup, "U1", None), &ctx(100, 1_000))
        .unwrap();
    reg.apply(
        &attention("U1", AttentionReason::Permission),
        &ctx(100, 5_000),
    )
    .unwrap();
    let id = only_slot(&reg).slot_id;
    let kinds = |from, to| -> Vec<String> {
        reg.events_between(&id, from, to)
            .unwrap()
            .into_iter()
            .map(|e| e.kind)
            .collect()
    };
    assert_eq!(kinds(4_000, 6_000), ["needs_you"]);
    assert_eq!(kinds(1_000, 6_000), ["started", "needs_you"]);
    assert!(kinds(6_000, 9_000).is_empty());
    assert!(reg.events_between("nobody", 0, 9_000).unwrap().is_empty());
}

#[test]
fn attention_set_by_permission_prompt() {
    let mut reg = Registry::open_in_memory().unwrap();
    reg.apply(&start(StartSource::Startup, "U1", None), &ctx(100, 1_000))
        .unwrap();
    reg.apply(&prompt("U1", None), &ctx(100, 2_000)).unwrap();
    let parsed = ClaudeAgent
        .parse_hook(
            HookKind::Notification,
            r#"{"session_id":"U1","hook_event_name":"Notification",
                "message":"Claude needs your permission","notification_type":"permission_prompt"}"#,
        )
        .unwrap()
        .expect("a permission prompt is acted on");
    reg.apply(&parsed, &ctx(100, 3_000)).unwrap();

    assert_eq!(only_slot(&reg).attention.as_deref(), Some("permission"));
    assert_eq!(
        events(&reg).last().unwrap(),
        &(
            "needs_you".to_string(),
            json!({ "reason": "permission", "message": "Claude needs your permission" })
        )
    );
}

#[test]
fn attention_reasons_from_notification_types() {
    for (kind, want) in [
        ("permission_prompt", "permission"),
        ("elicitation_dialog", "question"),
        ("elicitation_url_dialog", "question"),
        ("agent_needs_input", "input"),
    ] {
        let payload = json!({ "session_id": "U1", "notification_type": kind, "message": "m" });
        let event = ClaudeAgent
            .parse_hook(HookKind::Notification, &payload.to_string())
            .unwrap()
            .unwrap();
        let mut reg = Registry::open_in_memory().unwrap();
        reg.apply(&start(StartSource::Startup, "U1", None), &ctx(100, 1_000))
            .unwrap();
        reg.apply(&event, &ctx(100, 2_000)).unwrap();
        assert_eq!(only_slot(&reg).attention.as_deref(), Some(want), "{kind}");
    }
}

#[test]
fn attention_ignores_idle_prompt() {
    for kind in ["idle_prompt", "agent_completed"] {
        let payload = json!({ "session_id": "U1", "notification_type": kind, "message": "m" });
        let parsed = ClaudeAgent
            .parse_hook(HookKind::Notification, &payload.to_string())
            .unwrap();
        assert_eq!(parsed, None, "{kind}");
    }
    // A type nobody knows yet is not guessed at; the hook logs it.
    let payload = json!({ "session_id": "U1", "notification_type": "brand_new" });
    let err = ClaudeAgent
        .parse_hook(HookKind::Notification, &payload.to_string())
        .unwrap_err();
    assert!(err.to_string().contains("brand_new"), "{err}");
}

#[test]
fn post_tool_use_clears_attention() {
    let mut reg = Registry::open_in_memory().unwrap();
    reg.apply(&start(StartSource::Startup, "U1", None), &ctx(100, 1_000))
        .unwrap();
    reg.apply(
        &attention("U1", AttentionReason::Permission),
        &ctx(100, 2_000),
    )
    .unwrap();
    let before = kinds(&reg);
    let parsed = ClaudeAgent
        .parse_hook(
            HookKind::PostToolUse,
            r#"{"session_id":"U1","tool_name":"Bash","tool_input":{"command":"ls"}}"#,
        )
        .unwrap()
        .unwrap();
    assert_eq!(parsed, tool_done("U1"));
    reg.apply(&parsed, &ctx(100, 3_000)).unwrap();
    assert_eq!(only_slot(&reg).attention, None);
    assert_eq!(kinds(&reg), before, "clearing is not an event");
}

#[test]
fn attention_cleared_by_stop() {
    let mut reg = Registry::open_in_memory().unwrap();
    reg.apply(&start(StartSource::Startup, "U1", None), &ctx(100, 1_000))
        .unwrap();
    reg.apply(&prompt("U1", None), &ctx(100, 1_500)).unwrap();
    reg.apply(
        &attention("U1", AttentionReason::Question),
        &ctx(100, 2_000),
    )
    .unwrap();
    assert_eq!(only_slot(&reg).attention.as_deref(), Some("question"));
    // Denied: no tool ran, the turn just ended.
    reg.apply(&stop("U1"), &ctx(100, 3_000)).unwrap();
    assert_eq!(only_slot(&reg).attention, None);
}

#[test]
fn attention_cleared_by_prompt_end_and_start() {
    let cases: [(&str, Event); 3] = [
        ("prompt", prompt("U1", None)),
        ("end", end("U1", "prompt_input_exit")),
        ("start", start(StartSource::Resume, "U1", None)),
    ];
    for (what, event) in cases {
        let mut reg = Registry::open_in_memory().unwrap();
        reg.apply(&start(StartSource::Startup, "U1", None), &ctx(100, 1_000))
            .unwrap();
        reg.apply(&attention("U1", AttentionReason::Input), &ctx(100, 2_000))
            .unwrap();
        reg.apply(&event, &ctx(100, 3_000)).unwrap();
        assert_eq!(only_slot(&reg).attention, None, "{what}");
    }
}

#[test]
fn attention_for_unknown_session_is_ignored() {
    let mut reg = Registry::open_in_memory().unwrap();
    reg.apply(
        &attention("nobody", AttentionReason::Permission),
        &ctx(100, 1_000),
    )
    .unwrap();
    reg.apply(&tool_done("nobody"), &ctx(100, 1_000)).unwrap();
    assert!(reg.slots().unwrap().is_empty());
    assert!(kinds(&reg).is_empty());
}

#[test]
fn events_restore_is_not_also_started() {
    let mut reg = Registry::open_in_memory().unwrap();
    reg.apply(&start(StartSource::Startup, "U1", None), &ctx(100, 1_000))
        .unwrap();
    reg.apply(&end("U1", "other"), &ctx(100, 2_000)).unwrap();
    let id = only_slot(&reg).slot_id;
    // `cc-moss restore` claims the slot, launches it and records the process...
    reg.mark_restore_started(&id, 5_000).unwrap();
    let loc = ctx(200, 0).tmux.unwrap();
    reg.set_restored_process(&id, 200, Some("start-200"), &loc, 5_000)
        .unwrap();
    // ...then the resumed process reports in.
    reg.apply(&start(StartSource::Resume, "U1", None), &ctx(200, 6_000))
        .unwrap();
    assert_eq!(kinds(&reg), ["started", "interrupted", "restored"]);

    // A later resume by hand is a start of its own.
    reg.apply(&end("U1", "other"), &ctx(200, 7_000)).unwrap();
    reg.apply(&start(StartSource::Resume, "U1", None), &ctx(300, 8_000))
        .unwrap();
    assert_eq!(
        kinds(&reg),
        [
            "started",
            "interrupted",
            "restored",
            "interrupted",
            "started"
        ]
    );
}

#[test]
fn restart_terminal_failure_claim_release_is_identity_and_time_bound() {
    let mut reg = Registry::open_in_memory().unwrap();
    reg.apply_with(
        &start(StartSource::Startup, "terminal", None),
        &ctx(100, 1000),
        &alive,
    )
    .unwrap();
    let planned = reg.slots().unwrap().remove(0);
    assert!(reg.claim_restore(&planned, 2000).unwrap());
    reg.mark_restore_started(&planned.slot_id, 3000).unwrap();
    assert!(!reg.clear_restore_claim(&planned, 2000).unwrap());
    assert_eq!(reg.slots().unwrap()[0].restore_started_at_ms, Some(3000));
    let mut wrong_identity = planned.clone();
    wrong_identity.pid_start = Some("reused-pid".into());
    assert!(!reg.clear_restore_claim(&wrong_identity, 3000).unwrap());
    wrong_identity = planned.clone();
    wrong_identity.session_id = "different-session".into();
    assert!(!reg.clear_restore_claim(&wrong_identity, 3000).unwrap());
    assert!(reg.clear_restore_claim(&planned, 3000).unwrap());
    assert_eq!(reg.slots().unwrap()[0].restore_started_at_ms, None);
}

/// A SessionStart whose tmux lookup came back without the session (tmux
/// busy, a shim in the way) keeps what the registry knew about that pane:
/// the picker attaches by it. Another pane's empty answer is no evidence.
#[test]
fn a_failed_tmux_lookup_keeps_the_known_session_of_the_same_pane() {
    let mut reg = Registry::open_in_memory().unwrap();
    reg.apply(&start(StartSource::Startup, "U1", None), &ctx(100, 1_000))
        .unwrap();
    let blind = |pane: &str, at: i64| {
        let mut c = ctx(100, at);
        let loc = c.tmux.as_mut().unwrap();
        loc.session_id = None;
        loc.session_name = None;
        loc.pane_id = pane.into();
        c
    };
    reg.apply(&start(StartSource::Resume, "U1", None), &blind("%0", 2_000))
        .unwrap();
    let tmux = only_slot(&reg).tmux.unwrap();
    assert_eq!(tmux.session_id.as_deref(), Some("$1"));
    assert_eq!(tmux.session_name.as_deref(), Some("host_job-a"));
    // Another pane: what was known about the old one does not carry over.
    reg.apply(&start(StartSource::Resume, "U1", None), &blind("%5", 3_000))
        .unwrap();
    let tmux = only_slot(&reg).tmux.unwrap();
    assert_eq!(tmux.pane_id, "%5");
    assert_eq!(tmux.session_id, None);
    assert_eq!(tmux.session_name, None);
}

#[test]
fn mark_role_stopping_suppresses_interrupted_event_on_session_end() {
    let mut reg = Registry::open_in_memory().unwrap();
    let mut c = ctx(100, 1_000);
    c.tmux.as_mut().unwrap().socket = "/tmp/tmux-501/cc-moss-moss".into();
    reg.apply(&start(StartSource::Startup, "M1", None), &c)
        .unwrap();
    let slot_id = only_slot(&reg).slot_id;
    reg.set_role(&slot_id, moss_core::moss::ROLE).unwrap();
    assert_eq!(
        reg.mark_role_stopping(moss_core::moss::ROLE, "cc-moss-moss", 2_000)
            .unwrap(),
        1
    );
    // Intentional teardown kills tmux; SessionEnd(other) arrives right after.
    let mut end_ctx = ctx(100, 2_200);
    end_ctx.tmux.as_mut().unwrap().socket = "/tmp/tmux-501/cc-moss-moss".into();
    reg.apply(&end("M1", "other"), &end_ctx).unwrap();
    assert!(
        !kinds(&reg).iter().any(|k| k == "interrupted"),
        "intentional Moss stop must not emit an interrupted alert: {:?}",
        kinds(&reg)
    );
}
