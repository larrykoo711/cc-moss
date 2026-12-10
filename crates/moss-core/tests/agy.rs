//! Unit & integration tests for `AgentKind`, `HookKind`, `AgyAgent`, AGY disk
//! helpers, headless argv detection, and multi-agent `Registry` transitions.

use std::fs::File;
use std::os::unix::io::AsRawFd;

use moss_core::agent::agy::{
    is_headless_argv, is_headless_cmdline, is_presence_locked, presence_lock_path,
    read_conversation_summaries, transcript_path_in, AgyAgent, AgyConversationSummary, ASK_TOOL,
};
use moss_core::agent::claude::ClaudeAgent;
use moss_core::agent::{Agent, AgentKind, HookKind};
use moss_core::event::{AttentionReason, Context, Event, StartSource, TmuxLoc};
use moss_core::registry::Registry;
use moss_core::slot::Status;
use rusqlite::Connection;
use serde_json::json;

fn s(items: &[&str]) -> Vec<String> {
    items.iter().map(|v| (*v).to_string()).collect()
}

fn proc_ctx(pid: u32, start: &str, tmux: Option<TmuxLoc>, now_ms: i64) -> Context {
    Context {
        pid: Some(pid),
        pid_start: Some(start.to_string()),
        tmux,
        launch_args: None,
        provider: None,
        now_ms,
    }
}

fn tmux_loc(pane: &str, name: &str) -> TmuxLoc {
    TmuxLoc {
        socket: "/tmp/tmux-test/default".into(),
        session_id: Some("$1".into()),
        session_name: Some(name.into()),
        pane_id: pane.into(),
    }
}

#[test]
fn agy_agent_kind_basics_and_serde() {
    assert_eq!(AgentKind::default(), AgentKind::Claude);
    assert_eq!(AgentKind::ALL, [AgentKind::Claude, AgentKind::Agy]);

    assert_eq!(AgentKind::Claude.as_str(), "claude");
    assert_eq!(AgentKind::Agy.as_str(), "agy");
    assert_eq!(AgentKind::Claude.display_name(), "Claude Code");
    assert_eq!(AgentKind::Agy.display_name(), "Antigravity");
    assert_eq!(AgentKind::Claude.short_name(), "Claude");
    assert_eq!(AgentKind::Agy.short_name(), "AGY");

    assert_eq!(AgentKind::parse("claude"), Some(AgentKind::Claude));
    assert_eq!(AgentKind::parse(" AGY "), Some(AgentKind::Agy));
    assert_eq!(AgentKind::parse("unknown"), None);

    let encoded = serde_json::to_string(&AgentKind::Agy).unwrap();
    assert_eq!(encoded, "\"agy\"");
    let decoded: AgentKind = serde_json::from_str(&encoded).unwrap();
    assert_eq!(decoded, AgentKind::Agy);
}

#[test]
fn agy_hook_kind_sets_and_cli_names() {
    assert_eq!(HookKind::CLAUDE.len(), 8);
    assert_eq!(HookKind::AGY.len(), 6);
    assert_eq!(HookKind::ALL.len(), 10);

    assert_eq!(HookKind::PreInvocation.cli_name(), "pre-invocation");
    assert_eq!(HookKind::PostInvocation.cli_name(), "post-invocation");
    assert_eq!(
        HookKind::from_cli_name("pre-invocation"),
        Some(HookKind::PreInvocation)
    );
    assert_eq!(
        HookKind::from_cli_name("post-invocation"),
        Some(HookKind::PostInvocation)
    );
    for kind in HookKind::ALL {
        assert_eq!(HookKind::from_cli_name(kind.cli_name()), Some(kind));
    }
    assert_eq!(HookKind::from_cli_name("not-a-hook"), None);
}

#[test]
fn agy_parses_session_start_stop_and_tool_events() {
    assert_eq!(AgyAgent.name(), "agy");

    let start_payload = json!({
        "conversationId": "conv-1",
        "cwd": "/work/app",
        "hookEventName": "SessionStart",
        "lastUserInput": "build it",
        "transcriptPath": "/tmp/brain/conv-1/.system_generated/logs/transcript_full.jsonl",
        "workspacePaths": ["/work/app"]
    })
    .to_string();
    assert_eq!(
        AgyAgent
            .parse_hook(HookKind::SessionStart, &start_payload)
            .unwrap(),
        Some(Event::Start {
            source: StartSource::Startup,
            session_id: "conv-1".into(),
            cwd: "/work/app".into(),
            title: None,
            transcript_path: Some(
                "/tmp/brain/conv-1/.system_generated/logs/transcript_full.jsonl".into()
            ),
        })
    );

    let ask_payload = json!({
        "conversationId": "conv-1",
        "hookEventName": "PreToolUse",
        "stepIdx": 2,
        "toolCall": {
            "id": "call_1",
            "name": ASK_TOOL,
            "args": {
                "questions": [
                    {"question": "Which color do you prefer?", "options": ["Red", "Blue"]}
                ]
            }
        }
    })
    .to_string();
    assert_eq!(
        AgyAgent
            .parse_hook(HookKind::PreToolUse, &ask_payload)
            .unwrap(),
        Some(Event::Attention {
            session_id: "conv-1".into(),
            reason: AttentionReason::Question,
            message: Some("Which color do you prefer?".into()),
        })
    );

    let run_cmd_payload = json!({
        "conversationId": "conv-1",
        "hookEventName": "PreToolUse",
        "toolCall": {
            "id": "call_2",
            "name": "run_command",
            "args": { "CommandLine": "echo hi" }
        }
    })
    .to_string();
    assert_eq!(
        AgyAgent
            .parse_hook(HookKind::PreToolUse, &run_cmd_payload)
            .unwrap(),
        None
    );

    let post_tool = json!({
        "conversationId": "conv-1",
        "hookEventName": "PostToolUse",
        "error": "",
        "toolCall": { "name": ASK_TOOL }
    })
    .to_string();
    assert_eq!(
        AgyAgent
            .parse_hook(HookKind::PostToolUse, &post_tool)
            .unwrap(),
        Some(Event::ToolDone {
            session_id: "conv-1".into()
        })
    );

    let stop_payload = json!({
        "conversationId": "conv-1",
        "hookEventName": "Stop",
        "terminationReason": "NO_TOOL_CALL",
        "fullyIdle": true
    })
    .to_string();
    assert_eq!(
        AgyAgent.parse_hook(HookKind::Stop, &stop_payload).unwrap(),
        Some(Event::Stop {
            session_id: "conv-1".into()
        })
    );

    // PostInvocation is ignored.
    let post_inv = json!({
        "conversationId": "conv-1",
        "invocationNum": 0
    })
    .to_string();
    assert_eq!(
        AgyAgent
            .parse_hook(HookKind::PostInvocation, &post_inv)
            .unwrap(),
        None
    );

    // ClaudeAgent ignores AGY-only hooks without erroring.
    let claude_payload = json!({"session_id": "s1"}).to_string();
    assert_eq!(
        ClaudeAgent
            .parse_hook(HookKind::PreInvocation, &claude_payload)
            .unwrap(),
        None
    );
    assert_eq!(
        ClaudeAgent
            .parse_hook(HookKind::PostInvocation, &claude_payload)
            .unwrap(),
        None
    );

    // Invalid payloads fail fast.
    assert!(AgyAgent.parse_hook(HookKind::Stop, "not json").is_err());
    assert!(AgyAgent
        .parse_hook(HookKind::Stop, r#"{"conversationId":""}"#)
        .is_err());
}

#[test]
fn agy_pre_invocation_skips_nonzero_steps() {
    let step0 = json!({
        "conversationId": "conv-loop",
        "cwd": "/work/proj",
        "hookEventName": "PreInvocation",
        "invocationNum": 0,
        "lastUserInput": "fix the bug"
    })
    .to_string();
    assert_eq!(
        AgyAgent
            .parse_hook(HookKind::PreInvocation, &step0)
            .unwrap(),
        Some(Event::Prompt {
            session_id: "conv-loop".into(),
            title: None,
            prompt: Some("fix the bug".into()),
        })
    );

    for n in [1u64, 2, 7] {
        let step_n = json!({
            "conversationId": "conv-loop",
            "hookEventName": "PreInvocation",
            "invocationNum": n,
            "lastUserInput": "fix the bug"
        })
        .to_string();
        assert_eq!(
            AgyAgent
                .parse_hook(HookKind::PreInvocation, &step_n)
                .unwrap(),
            None,
            "invocationNum={n} must not emit duplicate Event::Prompt"
        );
    }

    let missing_num = json!({
        "conversationId": "conv-loop",
        "lastUserInput": "fix the bug"
    })
    .to_string();
    assert_eq!(
        AgyAgent
            .parse_hook(HookKind::PreInvocation, &missing_num)
            .unwrap(),
        None
    );
}

#[test]
fn agy_pre_tool_use_stdout_is_empty_not_allow_or_empty_json() {
    let pre_tool = AgyAgent::hook_stdout(HookKind::PreToolUse);
    assert!(
        pre_tool.is_empty(),
        "PreToolUse passthrough stdout must be 0 bytes, got {pre_tool:?}"
    );
    assert!(!pre_tool.contains("{}"));
    assert!(!pre_tool.contains("allow"));

    for kind in HookKind::AGY {
        if kind == HookKind::PreToolUse {
            continue;
        }
        let out = AgyAgent::hook_stdout(kind);
        assert_eq!(out, "{}\n", "{kind:?}");
        let parsed: serde_json::Value = serde_json::from_str(out).unwrap();
        assert!(parsed.is_object());
    }
}

#[test]
fn agy_extract_resume_meta_reads_cwd_and_fallback() {
    let payload = json!({
        "conversationId": "conv-r",
        "cwd": "/work/repo",
        "transcriptPath": "/tmp/t.jsonl"
    })
    .to_string();
    assert_eq!(
        AgyAgent::extract_resume_meta(&payload),
        Some((
            "conv-r".into(),
            "/work/repo".into(),
            Some("/tmp/t.jsonl".into())
        ))
    );

    let ws_fallback = json!({
        "conversationId": "conv-ws",
        "workspacePaths": ["/work/from-ws"]
    })
    .to_string();
    assert_eq!(
        AgyAgent::extract_resume_meta(&ws_fallback),
        Some(("conv-ws".into(), "/work/from-ws".into(), None))
    );

    assert_eq!(
        AgyAgent::extract_resume_meta(r#"{"conversationId":"conv-nocwd"}"#),
        None
    );
    assert_eq!(AgyAgent::extract_resume_meta("invalid"), None);
}

#[test]
fn agy_presence_flock_detects_held_and_released_lock() {
    let dir = tempfile::tempdir().unwrap();
    let lock = presence_lock_path(dir.path(), "conv-live");
    assert_eq!(is_presence_locked(&lock), None, "missing lock file");

    std::fs::create_dir_all(lock.parent().unwrap()).unwrap();
    std::fs::write(&lock, b"").unwrap();
    assert_eq!(is_presence_locked(&lock), Some(false), "unlocked");
    // Second call confirms the probe released its lock immediately.
    assert_eq!(
        is_presence_locked(&lock),
        Some(false),
        "probe must not retain lock"
    );

    let holder = File::open(&lock).unwrap();
    // SAFETY: `holder` owns a valid fd for the duration of this scope.
    assert_eq!(
        unsafe { libc::flock(holder.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) },
        0
    );
    assert_eq!(
        is_presence_locked(&lock),
        Some(true),
        "must detect held flock"
    );

    drop(holder);
    assert_eq!(
        is_presence_locked(&lock),
        Some(false),
        "must detect released flock"
    );
}

#[test]
fn agy_read_conversation_summaries_read_only_and_graceful() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("conversation_summaries.db");
    assert_eq!(read_conversation_summaries(&missing).unwrap(), Vec::new());

    // DB without the table returns empty rather than erroring.
    let empty_db = dir.path().join("empty.db");
    Connection::open(&empty_db).unwrap();
    assert_eq!(read_conversation_summaries(&empty_db).unwrap(), Vec::new());

    // Populated DB with both integer and RFC3339 timestamps.
    let db = dir.path().join("summaries.db");
    let conn = Connection::open(&db).unwrap();
    conn.execute_batch(
        "CREATE TABLE conversation_summaries (
            conversation_id TEXT PRIMARY KEY,
            title TEXT,
            status TEXT,
            not_fully_idle INTEGER,
            killed INTEGER,
            last_modified_time
        );
        INSERT INTO conversation_summaries VALUES
            ('c1', 'Fix login', 'CASCADE_RUN_STATUS_IDLE', 0, 0, 1796100000000),
            ('c2', NULL, 'CASCADE_RUN_STATUS_RUNNING', 1, 0, '2026-12-01T00:00:00Z'),
            ('c3', '', 'CASCADE_RUN_STATUS_IDLE', NULL, 1, NULL);",
    )
    .unwrap();
    drop(conn);

    let rows = read_conversation_summaries(&db).unwrap();
    assert_eq!(
        rows,
        vec![
            AgyConversationSummary {
                conversation_id: "c1".into(),
                title: Some("Fix login".into()),
                explicit_rename: None,
                status: Some("CASCADE_RUN_STATUS_IDLE".into()),
                not_fully_idle: false,
                killed: false,
                last_modified_time: Some(1_796_100_000_000),
                workspace: None,
                preview: None,
                parent_id: None,
                is_subagent: false,
            },
            AgyConversationSummary {
                conversation_id: "c2".into(),
                title: None,
                explicit_rename: None,
                status: Some("CASCADE_RUN_STATUS_RUNNING".into()),
                not_fully_idle: true,
                killed: false,
                last_modified_time: Some(1_796_083_200_000),
                workspace: None,
                preview: None,
                parent_id: None,
                is_subagent: false,
            },
            AgyConversationSummary {
                conversation_id: "c3".into(),
                title: None,
                explicit_rename: None,
                status: Some("CASCADE_RUN_STATUS_IDLE".into()),
                not_fully_idle: false,
                killed: true,
                last_modified_time: None,
                workspace: None,
                preview: None,
                parent_id: None,
                is_subagent: false,
            },
        ]
    );
}

#[test]
fn agy_summary_parses_workspace_preview_subagent_and_lsof_holders() {
    use moss_core::agent::agy::{
        first_workspace_path, parse_lsof_presence_output, read_summary_by_id,
    };

    assert_eq!(
        first_workspace_path(r#"["file:///Users/me/my%20project"]"#).as_deref(),
        Some("/Users/me/my project")
    );
    assert_eq!(first_workspace_path(""), None);

    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("conversation_summaries.db");
    let conn = Connection::open(&db).unwrap();
    conn.execute_batch(
        "CREATE TABLE conversation_summaries (
            conversation_id TEXT PRIMARY KEY,
            title TEXT,
            preview TEXT,
            status TEXT,
            not_fully_idle INTEGER,
            killed INTEGER,
            last_modified_time,
            workspace_uris TEXT,
            parent_conversation_id TEXT,
            nesting_depth INTEGER
        );
        INSERT INTO conversation_summaries VALUES
            ('top-1', 'demo-app', 'hello world', 'CASCADE_RUN_STATUS_RUNNING', 1, 0, '2026-12-01T16:00:00Z', '[\"file:///Users/me/demo-workspace\"]', '', 0),
            ('sub-1', 'child', 'subtask', 'CASCADE_RUN_STATUS_IDLE', 0, 0, '2026-12-01T16:00:01Z', '[\"file:///Users/me/demo-workspace\"]', 'top-1', 1);",
    )
    .unwrap();
    drop(conn);

    let top = read_summary_by_id(&db, "top-1").unwrap();
    assert_eq!(top.title.as_deref(), Some("demo-app"));
    assert_eq!(top.workspace.as_deref(), Some("/Users/me/demo-workspace"));
    assert_eq!(top.preview.as_deref(), Some("hello world"));
    assert!(top.is_running());
    assert_eq!(top.parent_id, None);
    assert!(!top.is_subagent);

    let sub = read_summary_by_id(&db, "sub-1").unwrap();
    assert_eq!(sub.parent_id.as_deref(), Some("top-1"));
    assert!(sub.is_subagent);
    assert!(!sub.is_running());

    let all = read_conversation_summaries(&db).unwrap();
    let top_row = all.iter().find(|s| s.conversation_id == "top-1").unwrap();
    let sub_row = all.iter().find(|s| s.conversation_id == "sub-1").unwrap();
    assert_eq!(top_row.parent_id, None);
    assert_eq!(sub_row.parent_id.as_deref(), Some("top-1"));

    let modern_snap = moss_core::agent::agy::read_conversation_summaries_snapshot(&db).unwrap();
    assert!(modern_snap.has_parent_column);
    assert_eq!(modern_snap.summaries.len(), 2);

    // Legacy DB lacking `parent_conversation_id` reports `has_parent_column == false`.
    let legacy_db = dir.path().join("legacy_summaries.db");
    let legacy_conn = Connection::open(&legacy_db).unwrap();
    legacy_conn
        .execute_batch(
            "CREATE TABLE conversation_summaries (
                conversation_id TEXT PRIMARY KEY,
                title TEXT,
                status TEXT,
                not_fully_idle INTEGER,
                killed INTEGER,
                last_modified_time
            );
            INSERT INTO conversation_summaries VALUES
                ('legacy-1', 'Old Session', 'CASCADE_RUN_STATUS_IDLE', 1, 0, 1796100000000);",
        )
        .unwrap();
    drop(legacy_conn);
    let legacy_snap =
        moss_core::agent::agy::read_conversation_summaries_snapshot(&legacy_db).unwrap();
    assert!(!legacy_snap.has_parent_column);
    assert_eq!(legacy_snap.summaries.len(), 1);
    assert_eq!(legacy_snap.summaries[0].parent_id, None);

    let lsof = "p90050\nf120\nn/Users/me/.gemini/antigravity-cli/presence/2cc3ee4f-8232-4ffb-b158-63f63e27fe85.lock\np90015\nf75\nn/Users/me/.gemini/antigravity-cli/presence/4fcce15b-a96d-42d8-8ed5-a6f1d70ec1c1.lock\n";
    let holders = parse_lsof_presence_output(lsof);
    assert_eq!(
        holders,
        vec![
            (90050, "2cc3ee4f-8232-4ffb-b158-63f63e27fe85".to_string()),
            (90015, "4fcce15b-a96d-42d8-8ed5-a6f1d70ec1c1".to_string()),
        ]
    );
}

#[test]
fn agy_transcript_path_prefers_full_and_guards_traversal() {
    let dir = tempfile::tempdir().unwrap();
    let logs = dir.path().join("brain/conv-1/.system_generated/logs");
    std::fs::create_dir_all(&logs).unwrap();

    assert_eq!(transcript_path_in(dir.path(), "conv-1"), None);

    let compact = logs.join("transcript.jsonl");
    std::fs::write(&compact, "").unwrap();
    assert_eq!(
        transcript_path_in(dir.path(), "conv-1"),
        Some(compact.clone())
    );

    let full = logs.join("transcript_full.jsonl");
    std::fs::write(&full, "").unwrap();
    assert_eq!(transcript_path_in(dir.path(), "conv-1"), Some(full));

    for bad in ["", ".", "..", "../escape", "a/b", "a\\b", "id\0bad"] {
        assert_eq!(transcript_path_in(dir.path(), bad), None, "{bad:?}");
    }
}

#[test]
fn agy_headless_argv_and_cmdline_filter_all_non_interactive_forms() {
    for headless in [
        s(&["/opt/homebrew/bin/antigravity", "-p", "reply OK"]),
        s(&["agy", "--print", "summarize"]),
        s(&["agy", "--prompt", "hi"]),
        s(&["agy", "--print=inline"]),
        s(&["agy", "--prompt=inline"]),
        s(&["agy", "--settings", "/tmp/s.json", "-p", "hi"]),
        s(&["agy", "acp"]),
        s(&["agy", "remote-control", "start"]),
        s(&["agy", "conversations", "list"]),
        s(&["agy", "models"]),
        s(&["agy", "agent", "list"]),
        s(&["agy", "agents", "list"]),
        s(&["agy", "mcp", "list"]),
        s(&["agy", "plugin", "list"]),
        s(&["agy", "plugins", "list"]),
        s(&["agy", "auth", "status"]),
        s(&["agy", "help"]),
        s(&["agy", "version"]),
        s(&["agy", "update"]),
        s(&["agy", "install"]),
        s(&["agy", "changelog"]),
        s(&["agy", "mic-serve"]),
        s(&["agy", "--settings", "/tmp/s.json", "acp"]),
    ] {
        assert!(
            is_headless_argv(&headless),
            "expected headless: {headless:?}"
        );
    }

    for interactive in [
        s(&["agy"]),
        s(&["/opt/homebrew/Caskroom/antigravity-cli/1.5.20/antigravity"]),
        s(&["agy", "--sandbox", "--dangerously-skip-permissions"]),
        s(&["agy", "--model", "acp"]),
        s(&["agy", "--conversation", "conv-1"]),
        s(&["agy", "-r", "conv-1", "--mode", "auto"]),
        s(&["agy", "--", "-p", "not-a-flag"]),
    ] {
        assert!(
            !is_headless_argv(&interactive),
            "expected interactive: {interactive:?}"
        );
    }

    assert!(is_headless_cmdline(
        "/opt/homebrew/Caskroom/antigravity-cli/1.5.20/antigravity -p reply with just OK --print-timeout 60s"
    ));
    assert!(!is_headless_cmdline(
        "/opt/homebrew/Caskroom/antigravity-cli/1.5.20/antigravity --sandbox --settings /tmp/moss.json"
    ));
}

#[test]
fn registry_persists_agy_agent_and_resumes_without_session_start() {
    let mut reg = Registry::open_in_memory().unwrap();
    let dead = |_: u32, _: Option<&str>| false;

    // 1. Standard apply defaults to 'claude', apply_for(Agy) persists 'agy'.
    reg.apply(
        &Event::Start {
            source: StartSource::Startup,
            session_id: "claude-1".into(),
            cwd: "/work/c".into(),
            title: None,
            transcript_path: None,
        },
        &proc_ctx(10, "t10", Some(tmux_loc("%0", "c")), 1_000),
    )
    .unwrap();

    reg.apply_for(
        AgentKind::Agy,
        &Event::Start {
            source: StartSource::Startup,
            session_id: "agy-1".into(),
            cwd: "/work/a".into(),
            title: None,
            transcript_path: Some("/tmp/agy-1.jsonl".into()),
        },
        &proc_ctx(20, "t20", Some(tmux_loc("%1", "a")), 2_000),
    )
    .unwrap();

    let slots = reg.slots().unwrap();
    assert_eq!(slots.len(), 2);
    assert_eq!(slots[0].agent, "claude");
    assert_eq!(slots[1].agent, "agy");

    // 2. Simulate restore claim + agy --conversation resume WITHOUT SessionStart:
    //    PreInvocation(0) rebinds PID, tmux pane, and clears restore_started_at.
    let agy_slot_id = slots[1].slot_id.clone();
    reg.mark_restore_started(&agy_slot_id, 3_000).unwrap();
    let new_tmux = tmux_loc("%9", "a-restored");
    reg.apply_agy_prompt_or_resume(
        "agy-1",
        Some("/work/a"),
        Some("/tmp/agy-1.jsonl"),
        Some("continue work"),
        &proc_ctx(21, "t21", Some(new_tmux.clone()), 4_000),
        &dead,
    )
    .unwrap();

    let after = reg
        .slots()
        .unwrap()
        .into_iter()
        .find(|s| s.slot_id == agy_slot_id)
        .unwrap();
    assert_eq!(after.agent, "agy");
    assert_eq!(after.status, Status::Running);
    assert_eq!(after.pid, Some(21));
    assert_eq!(after.pid_start.as_deref(), Some("t21"));
    assert_eq!(after.tmux, Some(new_tmux));
    assert_eq!(after.restore_started_at_ms, None);
    assert!(after.busy);
    assert_eq!(after.last_prompt.as_deref(), Some("continue work"));

    // 3. Unregistered historical `agy --conversation agy-hist` emits PreInvocation(0)
    //    without any prior SessionStart -> registered with agent = 'agy'.
    let hist_tmux = tmux_loc("%12", "hist");
    reg.apply_agy_prompt_or_resume(
        "agy-hist",
        Some("/work/hist"),
        Some("/tmp/hist.jsonl"),
        Some("pick up where I left off"),
        &proc_ctx(30, "t30", Some(hist_tmux.clone()), 5_000),
        &dead,
    )
    .unwrap();

    let hist = reg
        .slots()
        .unwrap()
        .into_iter()
        .find(|s| s.session_id == "agy-hist")
        .expect("unregistered agy resume must be registered");
    assert_eq!(hist.agent, "agy");
    assert_eq!(hist.cwd, "/work/hist");
    assert_eq!(hist.transcript_path.as_deref(), Some("/tmp/hist.jsonl"));
    assert_eq!(hist.pid, Some(30));
    assert_eq!(hist.tmux, Some(hist_tmux));
    assert!(hist.busy);
    assert_eq!(
        hist.last_prompt.as_deref(),
        Some("pick up where I left off")
    );

    // 4. Unregistered agy resume without cwd does NOT create an empty-cwd slot.
    let count_before = reg.slots().unwrap().len();
    reg.apply_agy_prompt_or_resume(
        "agy-no-cwd",
        None,
        None,
        Some("ignored"),
        &proc_ctx(31, "t31", None, 6_000),
        &dead,
    )
    .unwrap();
    assert_eq!(reg.slots().unwrap().len(), count_before);

    // 5. ask_question sets attention='question' and PostToolUse clears it.
    reg.apply_for(
        AgentKind::Agy,
        &Event::Attention {
            session_id: "agy-hist".into(),
            reason: AttentionReason::Question,
            message: Some("Pick one".into()),
        },
        &proc_ctx(30, "t30", None, 7_000),
    )
    .unwrap();
    let waiting = reg
        .slots()
        .unwrap()
        .into_iter()
        .find(|s| s.session_id == "agy-hist")
        .unwrap();
    assert_eq!(waiting.attention.as_deref(), Some("question"));

    reg.apply_for(
        AgentKind::Agy,
        &Event::ToolDone {
            session_id: "agy-hist".into(),
        },
        &proc_ctx(30, "t30", None, 8_000),
    )
    .unwrap();
    let cleared = reg
        .slots()
        .unwrap()
        .into_iter()
        .find(|s| s.session_id == "agy-hist")
        .unwrap();
    assert_eq!(cleared.attention, None);
}

#[test]
fn agy_annotation_and_explicit_rename_prevent_stale_title_clobber() {
    use moss_core::agent::agy::{
        read_annotation_title, read_conversation_summaries, read_explicit_rename_for,
        read_summary_by_id,
    };

    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("conversation_summaries.db");
    let conn = rusqlite::Connection::open(&db).unwrap();
    conn.execute_batch(
        "CREATE TABLE conversation_summaries (
            conversation_id TEXT PRIMARY KEY,
            title TEXT,
            status TEXT,
            not_fully_idle INTEGER,
            killed INTEGER,
            last_modified_time INTEGER
        );
        INSERT INTO conversation_summaries VALUES
            ('conv-renamed', 'Stale Auto Title', 'CASCADE_RUN_STATUS_IDLE', 0, 0, 1796100000),
            ('conv-auto', 'Auto Generated Summary', 'CASCADE_RUN_STATUS_IDLE', 0, 0, 1796100000);",
    )
    .unwrap();
    drop(conn);

    // AGY writes `/rename` to annotations/<id>.pbtxt + history.jsonl while
    // conversation_summaries.db keeps the stale auto title.
    let ann_dir = tmp.path().join("annotations");
    std::fs::create_dir_all(&ann_dir).unwrap();
    std::fs::write(
        ann_dir.join("conv-renamed.pbtxt"),
        "title:\"my-project-v2\"\n",
    )
    .unwrap();
    std::fs::write(
        ann_dir.join("conv-auto.pbtxt"),
        "title:\"Auto Generated Summary\"\n",
    )
    .unwrap();
    std::fs::write(
        tmp.path().join("history.jsonl"),
        concat!(
            "{\"display\":\"/rename old-name\",\"timestamp\":1,\"conversationId\":\"conv-renamed\",\"type\":\"slash_command\"}\n",
            "{\"display\":\"/rename my-project-v2\",\"timestamp\":2,\"conversationId\":\"conv-renamed\",\"type\":\"slash_command\"}\n",
            "{\"display\":\"hello\",\"timestamp\":3,\"conversationId\":\"conv-auto\",\"type\":\"user\"}\n",
        ),
    )
    .unwrap();

    assert_eq!(
        read_annotation_title(tmp.path(), "conv-renamed").as_deref(),
        Some("my-project-v2")
    );
    assert_eq!(
        read_explicit_rename_for(tmp.path(), "conv-renamed").as_deref(),
        Some("my-project-v2")
    );
    assert_eq!(read_explicit_rename_for(tmp.path(), "conv-auto"), None);

    let renamed = read_summary_by_id(&db, "conv-renamed").unwrap();
    assert_eq!(renamed.title.as_deref(), Some("my-project-v2"));
    assert_eq!(renamed.explicit_rename.as_deref(), Some("my-project-v2"));
    // Explicit `/rename` updates even an already-named slot.
    assert_eq!(renamed.effective_title(true), Some("my-project-v2"));
    assert_eq!(renamed.effective_title(false), Some("my-project-v2"));

    let all = read_conversation_summaries(&db).unwrap();
    let auto = all
        .iter()
        .find(|s| s.conversation_id == "conv-auto")
        .unwrap();
    assert_eq!(auto.title.as_deref(), Some("Auto Generated Summary"));
    assert_eq!(auto.explicit_rename, None);
    // Auto-generated title fills in unnamed slots only; never clobbers a user-named slot.
    assert_eq!(auto.effective_title(false), Some("Auto Generated Summary"));
    assert_eq!(auto.effective_title(true), None);
}

#[test]
fn agy_ended_with_explicit_exit_tracks_latest_command_per_conversation() {
    use moss_core::agent::agy::ended_with_explicit_exit;

    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(
        tmp.path().join("history.jsonl"),
        concat!(
            "{\"display\":\"hello\",\"timestamp\":1,\"conversationId\":\"conv-exit\",\"type\":\"user\"}\n",
            "{\"display\":\"/exit\",\"timestamp\":2,\"conversationId\":\"conv-exit\",\"type\":\"slash_command\"}\n",
            "{\"display\":\"/exit\",\"timestamp\":3,\"conversationId\":\"conv-resumed\",\"type\":\"slash_command\"}\n",
            "{\"display\":\"back again\",\"timestamp\":4,\"conversationId\":\"conv-resumed\",\"type\":\"user\"}\n",
            "{\"display\":\"/quit\",\"timestamp\":5,\"conversationId\":\"conv-quit\",\"type\":\"slash_command\"}\n",
        ),
    )
    .unwrap();

    assert!(ended_with_explicit_exit(tmp.path(), "conv-exit"));
    assert!(ended_with_explicit_exit(tmp.path(), "conv-quit"));
    assert!(!ended_with_explicit_exit(tmp.path(), "conv-resumed"));
    assert!(!ended_with_explicit_exit(tmp.path(), "conv-unknown"));

    // An older `/exit` recorded before the current resumed run started must not
    // classify a later crash/reboot of the resumed session as a clean exit.
    use moss_core::agent::agy::ended_with_explicit_exit_since;
    assert!(ended_with_explicit_exit_since(
        tmp.path(),
        "conv-exit",
        Some(2)
    ));
    assert!(!ended_with_explicit_exit_since(
        tmp.path(),
        "conv-exit",
        Some(10)
    ));
}

#[test]
fn agy_read_last_conversation_model_tracks_latest_model_and_normalizes() {
    use moss_core::agent::agy::{normalize_agy_model_slug, read_last_conversation_model_in};

    let tmp = tempfile::tempdir().unwrap();
    let logs = tmp
        .path()
        .join("brain")
        .join("conv-effort-1")
        .join(".system_generated")
        .join("logs");
    std::fs::create_dir_all(&logs).unwrap();
    // Simulate a session that started on xhigh and later switched down to high.
    std::fs::write(
        logs.join("transcript.jsonl"),
        concat!(
            "{\"step_index\":1,\"source\":\"USER\",\"type\":\"USER_INPUT\",\"content\":\"hi\"}\n",
            "{\"step_index\":2,\"source\":\"MODEL\",\"type\":\"PLANNER_RESPONSE\",\"model\":\"gemini-4-neon-xhigh\"}\n",
            "{\"step_index\":3,\"source\":\"MODEL\",\"type\":\"GENERIC\",\"content\":\"tool output\"}\n",
            "{\"step_index\":4,\"source\":\"MODEL\",\"type\":\"PLANNER_RESPONSE\",\"model\":\"gemini-4-neon-high\"}\n",
            "{\"step_index\":5,\"source\":\"MODEL\",\"type\":\"GENERIC\",\"content\":\"done\"}\n",
        ),
    )
    .unwrap();
    assert_eq!(
        read_last_conversation_model_in(Some(tmp.path()), "conv-effort-1", None).as_deref(),
        Some("gemini-4-neon-high")
    );

    // Internal `-tiered-` routing suffix normalizes to the CLI slug (`agy models`).
    let tiered_logs = tmp
        .path()
        .join("brain")
        .join("conv-tiered")
        .join(".system_generated")
        .join("logs");
    std::fs::create_dir_all(&tiered_logs).unwrap();
    std::fs::write(
        tiered_logs.join("transcript.jsonl"),
        "{\"type\":\"PLANNER_RESPONSE\",\"model\":\"gemini-4-hydrogen-tiered-high\"}\n",
    )
    .unwrap();
    assert_eq!(
        read_last_conversation_model_in(Some(tmp.path()), "conv-tiered", None).as_deref(),
        Some("gemini-4-hydrogen-high")
    );

    // Fallback to explicit `transcript_hint` when not under `data_dir`.
    let hint = tmp.path().join("custom-transcript.jsonl");
    std::fs::write(
        &hint,
        "{\"type\":\"PLANNER_RESPONSE\",\"model\":\"claude-opus-5-5-medium\"}\n",
    )
    .unwrap();
    assert_eq!(
        read_last_conversation_model_in(None, "conv-hint", hint.to_str()).as_deref(),
        Some("claude-opus-5-5-medium")
    );

    // Flag-like or unsafe model strings are rejected.
    assert_eq!(normalize_agy_model_slug("--evil"), None);
    assert_eq!(normalize_agy_model_slug("bad model; rm -rf"), None);
    assert_eq!(normalize_agy_model_slug(""), None);
    assert_eq!(
        normalize_agy_model_slug("gemini-4-neon-xhigh").as_deref(),
        Some("gemini-4-neon-xhigh")
    );
}
