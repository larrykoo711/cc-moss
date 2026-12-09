//! Isolated end-to-end tests for T4.1 deterministic 0-Token patrol engine,
//! `HEARTBEAT.md` gating, isolated Cron (`--no-agent`, `[SILENT]`, 30m semantic
//! dedup, `home_channel_id` routing), directory-preserving 2h idle archival,
//! and `[slack]` config CLI validation.
//!
//! 100% isolated: temporary `HOME` / `CC_MOSS_STATE_DIR` / `CC_MOSS_CONFIG`.
//! Zero real Keychain, zero real Slack, zero live tmux.

mod common;

use std::path::PathBuf;
use std::process::Command;

use moss_core::event::{Context, EndReason, Event, StartSource};
use moss_core::moss::grants::{
    grant_file_path, GrantCapability, GrantDecision, GrantStore, DEFAULT_GRANT_TTL_SECS,
    NEEDS_GRANT_CODE,
};
use moss_core::proactive::{
    has_actionable_heartbeat, is_heartbeat_ok_or_silent, list_pending_notices,
    should_run_heartbeat, PatrolAction, PatrolConfig, PatrolEngine, ProactiveNoticeKind,
    QuietHours, SemanticDedupCache, SessionSnapshot, COMPLETION_DEBOUNCE_MS, IDLE_ARCHIVE_SECS,
    SEMANTIC_DEDUP_WINDOW_MS, STUCK_CHECK_INTERVAL_MS,
};
use moss_core::registry::Registry;
use moss_core::slack::keychain::FORBID_KEYCHAIN_ENV;
use moss_core::slot::now_ms;
use serde_json::Value;

const OWNER_ID: &str = "U0OWNER1234";
const HOME_CHANNEL_ID: &str = "C0OPS123456";
const QUIET_HOURS: &str = "23:00-08:00";
const DEFAULT_HEARTBEAT_TEMPLATE: &str = include_str!("../templates/moss/HEARTBEAT.md");

struct IsolatedEnv {
    dir: tempfile::TempDir,
}

impl IsolatedEnv {
    fn new(config_toml: &str) -> Self {
        let env = Self {
            dir: tempfile::tempdir().unwrap(),
        };
        std::fs::create_dir_all(env.home()).unwrap();
        std::fs::create_dir_all(env.state()).unwrap();
        std::fs::create_dir_all(env.config().parent().unwrap()).unwrap();
        std::fs::write(env.config(), config_toml).unwrap();
        env
    }

    fn home(&self) -> PathBuf {
        self.dir.path().join("home")
    }

    fn state(&self) -> PathBuf {
        self.dir.path().join("state")
    }

    fn config(&self) -> PathBuf {
        self.dir.path().join("config/cc-moss/config.toml")
    }

    fn cmd(&self) -> Command {
        let mut c = common::bin();
        c.env("HOME", self.home())
            .env("CC_MOSS_STATE_DIR", self.state())
            .env("CC_MOSS_CONFIG", self.config())
            .env(FORBID_KEYCHAIN_ENV, "1")
            .env_remove("CC_MOSS_ROLE")
            .env_remove("CC_MOSS_BRAIN_SCOPE")
            .env_remove("CC_MOSS_SUBTASK_MAX_STEPS")
            .env_remove("CC_MOSS_SUBTASK_PARENT_SCOPE");
        c
    }
}

#[test]
fn cron_silent_no_agent_and_semantic_dedup_end_to_end() {
    let env = IsolatedEnv::new(&format!(
        "[moss]\nenabled = false\nmode = \"steward\"\n\n\
         [slack]\nenabled = true\nowner_user_id = \"{OWNER_ID}\"\n\
         allow_dm = true\nhome_channel_id = \"{HOME_CHANNEL_ID}\"\n\
         quiet_hours = \"{QUIET_HOURS}\"\n"
    ));

    // 1. Owner CLI registers a `--no-agent` job that prints `[SILENT]`.
    let add_silent = env
        .cmd()
        .args([
            "moss",
            "cron",
            "add",
            "--name",
            "silent-check",
            "--schedule",
            "*/5 * * * *",
            "--json",
            "--no-agent",
            "/bin/echo",
            "[SILENT]",
        ])
        .output()
        .unwrap();
    assert!(
        add_silent.status.success(),
        "cron add silent job failed: {}",
        String::from_utf8_lossy(&add_silent.stderr)
    );
    let silent_json: Value = serde_json::from_slice(&add_silent.stdout).unwrap();
    let silent_id = silent_json["job"]["id"].as_str().unwrap().to_string();

    // Running the `[SILENT]` job MUST enqueue ZERO proactive notices.
    let run_silent = env
        .cmd()
        .args(["moss", "cron", "run", &silent_id, "--json"])
        .output()
        .unwrap();
    assert!(
        run_silent.status.success(),
        "cron run silent job failed: {}",
        String::from_utf8_lossy(&run_silent.stderr)
    );
    let run_silent_json: Value = serde_json::from_slice(&run_silent.stdout).unwrap();
    assert_eq!(run_silent_json["notices_enqueued"], 0);
    assert_eq!(run_silent_json["suppressed_silent"], 1);
    assert!(
        list_pending_notices(&env.state()).unwrap().is_empty(),
        "[SILENT] cron output must never enqueue a ProactiveNotice"
    );

    // 2. Owner CLI registers a `--no-agent` job printing a real quota alert.
    let add_alert = env
        .cmd()
        .args([
            "moss",
            "cron",
            "add",
            "--name",
            "quota-watch",
            "--schedule",
            "*/5 * * * *",
            "--json",
            "--no-agent",
            "/bin/echo",
            "API quota at 92% at 10:05",
        ])
        .output()
        .unwrap();
    assert!(
        add_alert.status.success(),
        "cron add alert job failed: {}",
        String::from_utf8_lossy(&add_alert.stderr)
    );
    let alert_json: Value = serde_json::from_slice(&add_alert.stdout).unwrap();
    let alert_id = alert_json["job"]["id"].as_str().unwrap().to_string();

    let run_alert = env
        .cmd()
        .args(["moss", "cron", "run", &alert_id, "--json"])
        .output()
        .unwrap();
    assert!(
        run_alert.status.success(),
        "cron run alert job failed: {}",
        String::from_utf8_lossy(&run_alert.stderr)
    );
    let run_alert_json: Value = serde_json::from_slice(&run_alert.stdout).unwrap();
    assert_eq!(run_alert_json["notices_enqueued"], 1);
    assert_eq!(run_alert_json["suppressed_silent"], 0);

    let pending = list_pending_notices(&env.state()).unwrap();
    assert_eq!(
        pending.len(),
        1,
        "expected exactly one queued notice from alert cron"
    );
    assert_eq!(pending[0].kind, ProactiveNoticeKind::Cron);
    assert_eq!(
        pending[0].target_channel.as_deref(),
        Some(HOME_CHANNEL_ID),
        "cron notice must default to configured slack.home_channel_id"
    );
    assert_eq!(pending[0].target_thread_ts, None);
    assert!(
        pending[0].body.contains("API quota at 92% at 10:05"),
        "unexpected notice body: {}",
        pending[0].body
    );

    // 2b. Owner CLI registers a `--prompt` Cron job; agents (`CC_MOSS_ROLE=moss` or cwd in Moss home)
    //     MUST be refused from running BOTH `--no-agent` AND `--prompt` jobs via `moss cron run`.
    let add_prompt = env
        .cmd()
        .args([
            "moss",
            "cron",
            "add",
            "--name",
            "daily-digest",
            "--schedule",
            "0 9 * * *",
            "--json",
            "--prompt",
            "Summarize overnight updates.",
        ])
        .output()
        .unwrap();
    assert!(
        add_prompt.status.success(),
        "cron add prompt job failed: {}",
        String::from_utf8_lossy(&add_prompt.stderr)
    );
    let prompt_json: Value = serde_json::from_slice(&add_prompt.stdout).unwrap();
    let prompt_id = prompt_json["job"]["id"].as_str().unwrap().to_string();

    for role in ["moss", "moss-worker", "moss-subtask"] {
        let denied_run = env
            .cmd()
            .env("CC_MOSS_ROLE", role)
            .args(["moss", "cron", "run", &prompt_id, "--json"])
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&denied_run.stderr);
        assert!(
            !denied_run.status.success(),
            "CC_MOSS_ROLE={role} must be refused from `moss cron run` even for --prompt jobs"
        );
        assert!(
            !stderr.contains("Usage:"),
            "refusal for `{role}` on cron run must come from role guard, not clap: {stderr}"
        );
    }

    // 3. SemanticDedupCache suppresses semantically identical alerts within 30 minutes
    //    while allowing distinct alerts or re-emission once 30 minutes have elapsed.
    let mut dedup = SemanticDedupCache::default();
    let t0: i64 = 1_760_000_000_000;
    assert!(
        dedup.check_and_record("cron:quota-watch", "API quota at 92% at 10:05", t0),
        "first alert must pass semantic dedup"
    );
    assert!(
        !dedup.check_and_record(
            "cron:quota-watch",
            "API quota at 93% at 10:15",
            t0 + 10 * 60_000,
        ),
        "semantically identical alert within 30 minutes must be suppressed"
    );
    assert!(
        dedup.check_and_record(
            "cron:quota-watch",
            "Database failover completed on primary cluster",
            t0 + 11 * 60_000,
        ),
        "distinct alert within 30 minutes must be allowed"
    );
    assert!(
        dedup.check_and_record(
            "cron:quota-watch",
            "API quota at 94% at 10:35",
            t0 + SEMANTIC_DEDUP_WINDOW_MS,
        ),
        "same alert after 30-minute window expires must be allowed again"
    );

    // 4. Non-Owner agent roles (`moss`, `moss-worker`, `moss-subtask`) MUST be refused
    //    from registering BOTH `--no-agent` AND `--prompt` Cron jobs.
    for role in ["moss", "moss-worker", "moss-subtask"] {
        for extra_args in [
            vec![
                "moss",
                "cron",
                "add",
                "--name",
                "untrusted-probe",
                "--schedule",
                "*/5 * * * *",
                "--no-agent",
                "/bin/echo",
                "nope",
            ],
            vec![
                "moss",
                "cron",
                "add",
                "--name",
                "untrusted-prompt",
                "--schedule",
                "*/5 * * * *",
                "--prompt",
                "attempt escalation",
            ],
        ] {
            let denied = env
                .cmd()
                .env("CC_MOSS_ROLE", role)
                .args(&extra_args)
                .output()
                .unwrap();
            let stderr = String::from_utf8_lossy(&denied.stderr);
            assert!(
                !denied.status.success(),
                "CC_MOSS_ROLE={role} must be refused for `{extra_args:?}`"
            );
            assert!(
                !stderr.contains("Usage:"),
                "refusal for role `{role}` must come from role guard, not clap usage: {stderr}"
            );
        }
    }

    // 4b. Unsetting `CC_MOSS_ROLE` while cwd is inside `<state>/moss` MUST STILL be refused
    //     for `moss cron add` (`--prompt` & `--no-agent`) and `moss grant list`.
    let moss_home = env.state().join("moss");
    std::fs::create_dir_all(&moss_home).unwrap();
    for args in [
        vec![
            "moss",
            "cron",
            "add",
            "--name",
            "cwd-bypass-prompt",
            "--schedule",
            "*/5 * * * *",
            "--prompt",
            "bypass",
        ],
        vec![
            "moss",
            "cron",
            "add",
            "--name",
            "cwd-bypass-cmd",
            "--schedule",
            "*/5 * * * *",
            "--no-agent",
            "/bin/echo",
            "bypass",
        ],
        vec!["moss", "grant", "list"],
        vec!["moss", "cron", "run", prompt_id.as_str()],
    ] {
        let denied = env
            .cmd()
            .current_dir(&moss_home)
            .args(&args)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&denied.stderr);
        assert!(
            !denied.status.success(),
            "cwd inside Moss home must refuse `{args:?}` even with CC_MOSS_ROLE unset"
        );
        assert!(
            !stderr.contains("Usage:"),
            "cwd refusal for `{args:?}` must come from guard, not clap: {stderr}"
        );
    }

    // 5. `cc-moss moss patrol status --json` succeeds for Owner and refuses `moss-worker`.
    let patrol_ok = env
        .cmd()
        .args(["moss", "patrol", "status", "--json"])
        .output()
        .unwrap();
    assert!(
        patrol_ok.status.success(),
        "Owner patrol status failed: {}",
        String::from_utf8_lossy(&patrol_ok.stderr)
    );
    let patrol_json: Value = serde_json::from_slice(&patrol_ok.stdout).unwrap();
    assert_eq!(patrol_json["home_channel_id"], HOME_CHANNEL_ID);
    assert_eq!(patrol_json["quiet_hours"], QUIET_HOURS);
    assert_eq!(patrol_json["pending_notices"], 1);
    assert_eq!(patrol_json["total_cron_jobs"], 3);
    assert_eq!(patrol_json["enabled_cron_jobs"], 3);

    let patrol_worker = env
        .cmd()
        .env("CC_MOSS_ROLE", "moss-worker")
        .args(["moss", "patrol", "status", "--json"])
        .output()
        .unwrap();
    let patrol_worker_err = String::from_utf8_lossy(&patrol_worker.stderr);
    assert!(
        !patrol_worker.status.success(),
        "CC_MOSS_ROLE=moss-worker must be refused from `moss patrol status`"
    );
    assert!(
        !patrol_worker_err.contains("Usage:"),
        "worker refusal must come from guard, not clap: {patrol_worker_err}"
    );
}

#[test]
fn idle_archive_never_deletes_working_directory() {
    let env = IsolatedEnv::new("[moss]\nenabled = false\n");

    // 1. Create a real working directory with sentinel files that MUST remain untouched.
    let work_dir = env.dir.path().join("project-workspace");
    let nested_dir = work_dir.join("src");
    std::fs::create_dir_all(&nested_dir).unwrap();
    let important_file = work_dir.join("important.txt");
    let important_body = "precious user work that archival must never delete\n";
    let nested_file = nested_dir.join("lib.rs");
    let nested_body = "pub fn keep_intact() -> bool { true }\n";
    std::fs::write(&important_file, important_body).unwrap();
    std::fs::write(&nested_file, nested_body).unwrap();

    // 2. Insert a non-Moss session into the isolated registry pointing to `work_dir`.
    let now = now_ms();
    let idle_since = now - (IDLE_ARCHIVE_SECS + 60) * 1_000;
    let db_path = env.state().join("registry.db");
    let mut reg = Registry::open(&db_path).unwrap();
    reg.apply(
        &Event::Start {
            source: StartSource::Startup,
            session_id: "sess-idle-preserve-01".into(),
            cwd: work_dir.to_string_lossy().into_owned(),
            title: Some("idle-workspace".into()),
            transcript_path: None,
        },
        &Context {
            pid: Some(common::dead_pid()),
            pid_start: None,
            tmux: None,
            launch_args: None,
            provider: None,
            now_ms: idle_since,
        },
    )
    .unwrap();
    reg.apply(
        &Event::End {
            session_id: "sess-idle-preserve-01".into(),
            reason: EndReason::Closed("prompt_input_exit".into()),
        },
        &Context {
            pid: None,
            pid_start: None,
            tmux: None,
            launch_args: None,
            provider: None,
            now_ms: idle_since + 1_000,
        },
    )
    .unwrap();
    let slot_id = reg
        .slots()
        .unwrap()
        .into_iter()
        .find(|s| s.session_id == "sess-idle-preserve-01")
        .expect("inserted idle session")
        .slot_id;
    drop(reg);

    // 3. Issue an ephemeral session grant for `slot_id`.
    let write_cap = GrantCapability::WritePath {
        path: work_dir.to_string_lossy().into_owned(),
    };
    GrantStore::grant_capability(
        &env.state(),
        &slot_id,
        write_cap.clone(),
        OWNER_ID,
        DEFAULT_GRANT_TTL_SECS,
        false,
        Some("temporary workspace write"),
        now,
    )
    .unwrap();
    let grant_path = grant_file_path(&env.state(), &slot_id).unwrap();
    assert!(
        grant_path.exists(),
        "grant file must exist before idle archive"
    );

    // 4. Verify PatrolEngine emits `ArchiveIdle` only once >= 2h idle threshold is reached
    //    AND ONLY for closed sessions (`archivable_closed: true`, `running: false`).
    let mut engine = PatrolEngine::new(PatrolConfig::default());
    let snap = SessionSnapshot {
        slot_id: slot_id.clone(),
        name: "idle-workspace".into(),
        cwd: work_dir.to_string_lossy().into_owned(),
        running: false,
        in_turn: false,
        has_open_ask: false,
        has_active_subagent: false,
        transcript_bytes: 0,
        last_activity_ms: idle_since,
        pane_tail_redacted: None,
        pane_captured_at_ms: None,
        archivable_closed: true,
        recent_turn_finished_at_ms: None,
    };
    let mut non_closed = snap.clone();
    non_closed.archivable_closed = false;
    assert!(
        engine
            .evaluate(
                idle_since + IDLE_ARCHIVE_SECS * 1_000,
                std::slice::from_ref(&non_closed),
                &[],
            )
            .is_empty(),
        "interrupted/non-closed session must never emit ArchiveIdle"
    );
    let too_early = engine.evaluate(
        idle_since + (IDLE_ARCHIVE_SECS - 1) * 1_000,
        std::slice::from_ref(&snap),
        &[],
    );
    assert!(
        too_early.is_empty(),
        "must not emit ArchiveIdle before 2h threshold: {too_early:?}"
    );

    let at_threshold = engine.evaluate(
        idle_since + IDLE_ARCHIVE_SECS * 1_000,
        std::slice::from_ref(&snap),
        &[],
    );
    assert!(
        at_threshold.iter().any(|a| matches!(
            a,
            PatrolAction::ArchiveIdle { slot_id: id, .. } if id == &slot_id
        )),
        "expected ArchiveIdle at 2h threshold, got: {at_threshold:?}"
    );

    // 5. Execute offline archival via `cc-moss archive <slot_id> --json`.
    let archive_out = env
        .cmd()
        .args(["archive", &slot_id, "--json"])
        .output()
        .unwrap();
    assert!(
        archive_out.status.success(),
        "cc-moss archive failed: {}",
        String::from_utf8_lossy(&archive_out.stderr)
    );
    let archive_json: Value = serde_json::from_slice(&archive_out.stdout).unwrap();
    assert_eq!(archive_json["results"][0]["result"], "archived");

    // (a) Registry marks the session archived.
    let reg_after = Registry::open_read_only(&db_path).unwrap();
    let archived_slot = reg_after
        .slots()
        .unwrap()
        .into_iter()
        .find(|s| s.slot_id == slot_id)
        .expect("archived slot still in registry");
    assert!(
        archived_slot.is_archived(),
        "slot must be marked archived in registry"
    );

    // (b) Ephemeral `grants/<slot_id>.json` is completely destroyed on disk.
    assert!(
        !grant_path.exists(),
        "ephemeral grant file must be destroyed on archive"
    );
    assert_eq!(
        GrantStore::check_or_consume(&env.state(), &slot_id, &write_cap, now).unwrap(),
        GrantDecision::NeedsGrant {
            slot_id: slot_id.clone(),
            capability: write_cap,
            code: NEEDS_GRANT_CODE,
        }
    );

    // (c) Working directory and sentinel files remain 100% intact and unmodified on disk.
    assert!(work_dir.is_dir(), "working directory must never be deleted");
    assert_eq!(
        std::fs::read_to_string(&important_file).unwrap(),
        important_body,
        "important.txt must remain intact and unmodified"
    );
    assert_eq!(
        std::fs::read_to_string(&nested_file).unwrap(),
        nested_body,
        "nested files inside working directory must remain intact"
    );
}

#[test]
fn heartbeat_empty_quiet_hours_and_subagent_false_idle() {
    // 1. Default bundled HEARTBEAT.md template has ZERO actionable items (0 LLM invocations).
    assert!(
        !has_actionable_heartbeat(DEFAULT_HEARTBEAT_TEMPLATE),
        "default comment-only HEARTBEAT.md template must skip with 0 LLM calls"
    );
    assert!(!should_run_heartbeat(
        DEFAULT_HEARTBEAT_TEMPLATE,
        None,
        10,
        0
    ));

    // 2. Actionable HEARTBEAT.md skips inside overnight quiet_hours and fires outside.
    let actionable_md = "# Heartbeat\n- Check for stalled sessions or failed builds\n";
    assert!(has_actionable_heartbeat(actionable_md));
    let qh = QuietHours::parse(QUIET_HOURS).unwrap();
    for (hour, min) in [(23, 0), (23, 30), (0, 0), (7, 59)] {
        assert!(
            !should_run_heartbeat(actionable_md, Some(&qh), hour, min),
            "expected heartbeat skipped during quiet hours at {hour:02}:{min:02}"
        );
    }
    for (hour, min) in [(8, 0), (14, 30), (22, 59)] {
        assert!(
            should_run_heartbeat(actionable_md, Some(&qh), hour, min),
            "expected heartbeat allowed outside quiet hours at {hour:02}:{min:02}"
        );
    }

    // Silence sentinels are muted cleanly; real messages are NOT muted.
    for sentinel in [
        "HEARTBEAT_OK",
        "  `HEARTBEAT_OK`. ",
        "[SILENT]",
        "[[silent]]",
        "NO_REPLY",
        "   ",
    ] {
        assert!(
            is_heartbeat_ok_or_silent(sentinel),
            "expected silence sentinel `{sentinel}` to be muted"
        );
    }
    assert!(!is_heartbeat_ok_or_silent(
        "Build pipeline failed on staging"
    ));

    // 3. 5s completion push filters transient subagent false-idle and resets on transcript growth.
    let mut engine = PatrolEngine::new(PatrolConfig::default());
    let t0: i64 = 1_760_000_000_000;
    let base_snap = |in_turn: bool, subagent: bool, bytes: u64, pane: &str, cap_ms: Option<i64>| {
        SessionSnapshot {
            slot_id: "slot-subagent-1".into(),
            name: "refactor".into(),
            cwd: "/work/demo".into(),
            running: true,
            in_turn,
            has_open_ask: false,
            has_active_subagent: subagent,
            transcript_bytes: bytes,
            last_activity_ms: t0,
            pane_tail_redacted: Some(pane.into()),
            pane_captured_at_ms: cap_ms,
            archivable_closed: false,
            recent_turn_finished_at_ms: None,
        }
    };

    assert!(engine
        .evaluate(
            t0,
            &[base_snap(true, false, 1000, "working...", Some(t0))],
            &[]
        )
        .is_empty());

    // Parent pauses briefly while waiting on an active subagent -> MUST NOT emit completion.
    assert!(engine
        .evaluate(
            t0 + 1_000,
            &[base_snap(false, true, 1000, "waiting on subagent", None)],
            &[]
        )
        .is_empty());
    assert!(engine
        .evaluate(
            t0 + 10_000,
            &[base_snap(false, true, 1000, "waiting on subagent", None)],
            &[]
        )
        .is_empty());

    // Subagent finishes; candidate timer starts at t0 + 11_000.
    assert!(engine
        .evaluate(
            t0 + 11_000,
            &[base_snap(false, false, 1000, "idle", None)],
            &[]
        )
        .is_empty());

    // Transcript bytes advance mid-debounce -> timer MUST reset to t0 + 14_000.
    assert!(engine
        .evaluate(
            t0 + 14_000,
            &[base_snap(false, false, 1250, "idle", None)],
            &[]
        )
        .is_empty());
    assert!(engine
        .evaluate(
            t0 + 14_000 + COMPLETION_DEBOUNCE_MS - 1,
            &[base_snap(false, false, 1250, "idle", None)],
            &[],
        )
        .is_empty());

    // Full 5s of stable idle with unchanged transcript bytes -> emits SessionCompleted!
    let completed = engine.evaluate(
        t0 + 14_000 + COMPLETION_DEBOUNCE_MS,
        &[base_snap(false, false, 1250, "idle", None)],
        &[],
    );
    assert!(
        completed.iter().any(|a| matches!(
            a,
            PatrolAction::SessionCompleted { slot_id, .. } if slot_id == "slot-subagent-1"
        )),
        "expected SessionCompleted after 5s stable idle, got: {completed:?}"
    );

    // 4. Two-round SHA-256 stuck check: requires 2 consecutive identical fresh samples 5m apart.
    let mut stuck_engine = PatrolEngine::new(PatrolConfig::default());
    let s1 = t0 + 100_000;
    // Round 1 baseline: never alerts on the first static sample.
    assert!(stuck_engine
        .evaluate(
            s1,
            &[base_snap(true, false, 2000, "compiling core...", Some(s1))],
            &[]
        )
        .is_empty());
    // Before 5m: no alert.
    assert!(stuck_engine
        .evaluate(
            s1 + STUCK_CHECK_INTERVAL_MS - 1_000,
            &[base_snap(true, false, 2000, "compiling core...", Some(s1))],
            &[],
        )
        .is_empty());
    // At 5m, pane output changed -> resets Round 1, no false positive.
    let s2 = s1 + STUCK_CHECK_INTERVAL_MS;
    assert!(stuck_engine
        .evaluate(
            s2,
            &[base_snap(true, false, 2000, "linking binary...", Some(s2))],
            &[],
        )
        .is_empty());
    // Second full 5m interval with byte-identical fresh pane output & unchanged transcript -> SessionStuck!
    let s3 = s1 + 2 * STUCK_CHECK_INTERVAL_MS;
    let stuck_actions = stuck_engine.evaluate(
        s3,
        &[base_snap(true, false, 2000, "linking binary...", Some(s3))],
        &[],
    );
    assert!(
        stuck_actions.iter().any(|a| matches!(
            a,
            PatrolAction::SessionStuck { slot_id, .. } if slot_id == "slot-subagent-1"
        )),
        "expected SessionStuck after two consecutive identical 5m samples, got: {stuck_actions:?}"
    );
}

#[test]
fn slack_config_home_channel_and_quiet_hours_cli_roundtrip() {
    let env = IsolatedEnv::new("[moss]\nenabled = false\n");

    // Set & get `slack.home_channel_id`.
    let set_home = env
        .cmd()
        .args([
            "config",
            "set",
            "slack.home_channel_id",
            HOME_CHANNEL_ID,
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        set_home.status.success(),
        "config set slack.home_channel_id failed: {}",
        String::from_utf8_lossy(&set_home.stderr)
    );
    let set_home_json: Value = serde_json::from_slice(&set_home.stdout).unwrap();
    assert_eq!(set_home_json["ok"], true);
    assert_eq!(set_home_json["value"], HOME_CHANNEL_ID);

    let get_home = env
        .cmd()
        .args(["config", "get", "slack.home_channel_id", "--json"])
        .output()
        .unwrap();
    assert!(get_home.status.success());
    let get_home_json: Value = serde_json::from_slice(&get_home.stdout).unwrap();
    assert_eq!(get_home_json["ok"], true);
    assert_eq!(get_home_json["value"], HOME_CHANNEL_ID);

    // Set & get `slack.quiet_hours`.
    let set_qh = env
        .cmd()
        .args(["config", "set", "slack.quiet_hours", QUIET_HOURS, "--json"])
        .output()
        .unwrap();
    assert!(
        set_qh.status.success(),
        "config set slack.quiet_hours failed: {}",
        String::from_utf8_lossy(&set_qh.stderr)
    );
    let set_qh_json: Value = serde_json::from_slice(&set_qh.stdout).unwrap();
    assert_eq!(set_qh_json["ok"], true);
    assert_eq!(set_qh_json["value"], QUIET_HOURS);

    let get_qh = env
        .cmd()
        .args(["config", "get", "slack.quiet_hours", "--json"])
        .output()
        .unwrap();
    assert!(get_qh.status.success());
    let get_qh_json: Value = serde_json::from_slice(&get_qh.stdout).unwrap();
    assert_eq!(get_qh_json["ok"], true);
    assert_eq!(get_qh_json["value"], QUIET_HOURS);

    // Invalid values MUST fail with `bad_value`.
    for (key, bad_val) in [
        ("slack.home_channel_id", "D0123456789"),
        ("slack.home_channel_id", "not-a-channel"),
        ("slack.quiet_hours", "25:00-08:00"),
        ("slack.quiet_hours", "09:00-09:00"),
        ("slack.quiet_hours", "9:00-18:00"),
    ] {
        let out = env
            .cmd()
            .args(["config", "set", key, bad_val, "--json"])
            .output()
            .unwrap();
        assert!(
            !out.status.success(),
            "expected config set {key}={bad_val} to be rejected"
        );
        let parsed: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(parsed["ok"], false);
        assert_eq!(parsed["code"], "bad_value");
    }

    // Clearing both keys via empty string succeeds and round-trips to `""`.
    for key in ["slack.home_channel_id", "slack.quiet_hours"] {
        let clear = env
            .cmd()
            .args(["config", "set", key, "", "--json"])
            .output()
            .unwrap();
        assert!(clear.status.success(), "clearing {key} must succeed");
        let get_after = env
            .cmd()
            .args(["config", "get", key, "--json"])
            .output()
            .unwrap();
        assert!(get_after.status.success());
        let val: Value = serde_json::from_slice(&get_after.stdout).unwrap();
        assert_eq!(val["value"], "");
    }
}
