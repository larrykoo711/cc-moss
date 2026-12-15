//! `cc-moss moss progress [--status "<text>"] [--say "<text>"]` — agent-authored
//! native Slack loading status updates and genuine mid-turn colleague updates.
//!
//! Security invariants:
//! - Refused inside read-only subtasks (`CC_MOSS_ROLE=moss-subtask`).
//! - Enforces the unforgeable Plane B channel worker ceiling (`cmd::brain::effective_ceiling`):
//!   a channel worker for `<cid>` may ONLY update its own `<worker_home>` and target `<cid>`.
//! - Redacts secrets (`sanitize_outbound` / `redact_text`), strips control characters, and
//!   enforces strict length limits (`MAX_CUSTOM_STATUS_CHARS` / `MAX_PROGRESS_SAY_CHARS`).

use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use moss_core::brain::CallerScope;
use moss_core::moss;
use moss_core::moss::inbox;
use moss_core::moss::progress::{
    self, AgentStatus, PlanTaskRecord, ProgressSay, TurnPlan, MAX_PLAN_TASKS,
    MAX_PROGRESS_SAY_CHARS, PROGRESS_SCHEMA,
};
use moss_core::slack::blockkit::PlanTaskStatus;
use moss_core::slack::{policy, routing};
use moss_core::slot::now_ms;
use serde_json::json;

/// Arguments for `cc-moss moss progress`.
pub struct ProgressArgs {
    pub status: Option<String>,
    pub say: Option<String>,
    pub plan: Option<String>,
    pub tasks: Vec<String>,
    pub channel: Option<String>,
    pub thread: Option<String>,
    pub json: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ProgressOutcome {
    status: Option<String>,
    said: bool,
    plan_tasks: usize,
    channel: Option<String>,
    thread: Option<String>,
}

/// Execute `cc-moss moss progress`.
pub fn run(args: ProgressArgs) -> Result<()> {
    let is_subtask = moss_core::moss::orchestrator::is_subtask_env();
    let (target_home, worker_cid) = resolve_progress_home()?;
    let json_mode = args.json;
    let outcome = run_in(args, is_subtask, &target_home, worker_cid.as_deref())?;

    if json_mode {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "schema": PROGRESS_SCHEMA,
                "ok": true,
                "status": outcome.status,
                "said": outcome.said,
                "plan_tasks": outcome.plan_tasks,
                "channel": outcome.channel,
                "thread": outcome.thread,
            }))?
        );
    } else if outcome.plan_tasks > 0 {
        println!("Updated live task plan ({} step(s)).", outcome.plan_tasks);
    } else if let Some(ref st) = outcome.status {
        println!("Updated loading status: {st}");
    } else {
        println!("Queued mid-turn update.");
    }
    Ok(())
}

fn sanitize_say_text(raw: &str) -> Option<String> {
    let safe = policy::sanitize_outbound(raw);
    let clean: String = safe
        .chars()
        .filter(|c| !c.is_control() || *c == '\n' || *c == '\t')
        .collect();
    let bounded: String = clean.trim().chars().take(MAX_PROGRESS_SAY_CHARS).collect();
    let trimmed = bounded.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

fn parse_task_spec(raw: &str) -> Result<PlanTaskRecord> {
    let trimmed = raw.trim();
    let mut parts = trimmed.splitn(3, ':');
    let id_raw = parts
        .next()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| anyhow::anyhow!("invalid --task `{raw}`: expected <id>:<status>:<title>"))?;
    let status_raw = parts
        .next()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| anyhow::anyhow!("invalid --task `{raw}`: expected <id>:<status>:<title>"))?;
    let title_raw = parts
        .next()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| anyhow::anyhow!("invalid --task `{raw}`: expected <id>:<status>:<title>"))?;

    let status = PlanTaskStatus::parse(status_raw).ok_or_else(|| {
        anyhow::anyhow!(
            "invalid task status `{status_raw}`: expected pending|in_progress|complete|error"
        )
    })?;
    let safe_id: String = id_raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(48)
        .collect();
    if safe_id.is_empty() {
        bail!("invalid task id `{id_raw}`: use ASCII letters, digits, '-' or '_'");
    }
    let clean_title: String = policy::sanitize_outbound(title_raw)
        .chars()
        .filter(|c| !c.is_control())
        .take(140)
        .collect();
    let clean_title = clean_title.trim().to_string();
    if clean_title.is_empty() {
        bail!("task title cannot be empty after sanitization");
    }
    Ok(PlanTaskRecord {
        task_id: safe_id,
        title: clean_title,
        status: status.as_slack_str().to_string(),
        details: None,
        output: None,
    })
}

fn run_in(
    args: ProgressArgs,
    is_subtask: bool,
    target_home: &Path,
    worker_cid: Option<&str>,
) -> Result<ProgressOutcome> {
    if is_subtask {
        bail!("read-only subtasks cannot publish Slack progress updates");
    }

    let status_clean = args
        .status
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .and_then(progress::sanitize_custom_status);

    let say_clean = args
        .say
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .and_then(sanitize_say_text);

    let plan_title_clean: Option<String> = args
        .plan
        .as_deref()
        .map(policy::sanitize_outbound)
        .map(|s| {
            s.chars()
                .filter(|c| !c.is_control())
                .take(140)
                .collect::<String>()
        })
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let mut parsed_tasks = Vec::with_capacity(args.tasks.len());
    for raw_task in &args.tasks {
        parsed_tasks.push(parse_task_spec(raw_task)?);
    }
    let has_plan_update = plan_title_clean.is_some() || !parsed_tasks.is_empty();

    if status_clean.is_none() && say_clean.is_none() && !has_plan_update {
        bail!("provide at least one of --status, --say, --plan, or --task");
    }

    let now = now_ms();
    let cur_progress = progress::read(target_home);
    let cur_agent_status = progress::read_agent_status(target_home);
    let raw_active_target = progress::read_active_target(target_home);
    let valid_active_target = validate_active_target(
        raw_active_target.as_ref(),
        cur_progress.as_ref(),
        cur_agent_status.as_ref(),
        now,
    );
    let active_msg_id = cur_progress
        .as_ref()
        .map(|p| p.active_msg_id.clone())
        .or_else(|| valid_active_target.map(|t| t.msg_id.clone()));

    if say_clean.is_none() && active_msg_id.is_none() {
        bail!("no active Slack turn found to update loading status");
    }

    let mut resolved_channel: Option<String> = None;
    let mut resolved_thread: Option<String> = None;

    if let Some(ref say_text) = say_clean {
        let ch = match args
            .channel
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(c) => c.to_string(),
            None => valid_active_target
                .map(|t| t.channel_id.clone())
                .ok_or_else(|| {
                    anyhow::anyhow!(
                        "no active Slack turn target found (or target is stale/mismatched); pass --channel <C...|D...> explicitly"
                    )
                })?,
        };
        routing::validate_channel_id(&ch)
            .map_err(|e| anyhow::anyhow!("invalid --channel `{ch}`: {e}"))?;
        if let Some(bound_cid) = worker_cid {
            if ch != bound_cid {
                bail!(
                    "channel worker for `{bound_cid}` cannot send progress to `{ch}` \
                     (cross-channel and Owner DM delivery are forbidden)"
                );
            }
        }
        let th = match args
            .thread
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(t) => {
                routing::validate_thread_ts(t)
                    .map_err(|e| anyhow::anyhow!("invalid --thread `{t}`: {e}"))?;
                t.to_string()
            }
            None => valid_active_target
                .filter(|t| t.channel_id == ch)
                .map(|t| t.thread_ts.clone())
                .unwrap_or_default(),
        };

        let item = ProgressSay {
            schema: PROGRESS_SCHEMA,
            id: inbox::new_id(now),
            channel_id: ch.clone(),
            thread_ts: th.clone(),
            text: say_text.clone(),
            created_at_ms: now,
            is_delegation: false,
            route_owner_dm: false,
        };
        progress::enqueue_progress_say(target_home, &item)
            .context("failed to enqueue mid-turn progress message")?;
        resolved_channel = Some(ch);
        resolved_thread = (!th.is_empty()).then_some(th);
    }

    // Persist agent-authored status and/or structured plan into sidecar files
    // (never racing daemon-owned `turn-progress.json`).
    let mut plan_task_count = 0usize;
    if let Some(msg_id) = active_msg_id {
        if has_plan_update {
            let prev_plan = progress::read_turn_plan(target_home).filter(|p| p.msg_id == msg_id);
            let mut tasks = prev_plan
                .as_ref()
                .map(|p| p.tasks.clone())
                .unwrap_or_default();
            for incoming in parsed_tasks {
                if let Some(existing) = tasks.iter_mut().find(|t| t.task_id == incoming.task_id) {
                    existing.title = incoming.title;
                    existing.status = incoming.status;
                } else if tasks.len() < MAX_PLAN_TASKS {
                    tasks.push(incoming);
                }
            }
            let title = plan_title_clean
                .or_else(|| prev_plan.map(|p| p.title))
                .unwrap_or_else(|| "执行进度".to_string());
            plan_task_count = tasks.len();
            let turn_plan = TurnPlan {
                schema: PROGRESS_SCHEMA,
                msg_id: msg_id.clone(),
                updated_at_ms: now,
                title,
                tasks,
            };
            progress::write_turn_plan(target_home, &turn_plan)
                .context("failed to persist live turn plan")?;
        }

        let prev = progress::read_agent_status(target_home).filter(|s| s.msg_id == msg_id);
        let agent_status = AgentStatus {
            schema: PROGRESS_SCHEMA,
            msg_id,
            updated_at_ms: now,
            custom_status: status_clean
                .clone()
                .or_else(|| prev.as_ref().and_then(|s| s.custom_status.clone())),
            agent_status_at_ms: if status_clean.is_some() || has_plan_update {
                Some(now)
            } else {
                prev.as_ref().and_then(|s| s.agent_status_at_ms)
            },
            agent_say_at_ms: if say_clean.is_some() {
                Some(now)
            } else {
                prev.as_ref().and_then(|s| s.agent_say_at_ms)
            },
        };
        progress::write_agent_status(target_home, &agent_status)
            .context("failed to persist agent progress status")?;
    }

    Ok(ProgressOutcome {
        status: status_clean,
        said: say_clean.is_some(),
        plan_tasks: plan_task_count,
        channel: resolved_channel,
        thread: resolved_thread,
    })
}

/// Maximum age (30 minutes) of `active-slack-target.json` before it is treated as stale
/// and refused for implicit `thread_ts` reuse.
const ACTIVE_TARGET_MAX_AGE_MS: i64 = 30 * 60 * 1000;

/// Validate `active-slack-target.json` against the currently executing turn
/// (`turn-progress.json` / `agent-status.json`) and freshness window so a stale or
/// mismatched `thread_ts` from a completed/timed-out turn can never bleed into a new turn.
fn validate_active_target<'a>(
    active_target: Option<&'a progress::ActiveSlackTarget>,
    cur_progress: Option<&progress::TurnProgress>,
    cur_agent_status: Option<&AgentStatus>,
    now_ms: i64,
) -> Option<&'a progress::ActiveSlackTarget> {
    let target = active_target?;
    if target.msg_id.trim().is_empty() || target.channel_id.trim().is_empty() {
        return None;
    }
    if target.updated_at_ms <= 0
        || now_ms.saturating_sub(target.updated_at_ms) > ACTIVE_TARGET_MAX_AGE_MS
    {
        return None;
    }
    if let Some(prog) = cur_progress {
        if target.msg_id != prog.active_msg_id {
            return None;
        }
    } else if let Some(agent_st) = cur_agent_status {
        if target.msg_id != agent_st.msg_id {
            return None;
        }
    }
    Some(target)
}

fn resolve_progress_home() -> Result<(PathBuf, Option<String>)> {
    let state = super::brain::effective_state_dir();
    let daemon_state = super::daemon::state();
    let cwd = std::env::current_dir().context("determine current working directory")?;
    let active_state = if super::brain::detect_worker_scope_from_cwd(&state, &cwd).is_none()
        && daemon_state != state
        && super::brain::detect_worker_scope_from_cwd(&daemon_state, &cwd).is_some()
    {
        daemon_state
    } else {
        state
    };

    let ceiling = super::brain::effective_ceiling()?;
    match ceiling {
        Some(CallerScope::Channel(worker_cid)) => {
            let worker_home = moss::home::worker_home_dir(&active_state, &worker_cid)?;
            Ok((worker_home, Some(worker_cid)))
        }
        Some(CallerScope::Shared) => {
            bail!(
                "shared worker context cannot publish Slack progress without a bound channel scope"
            );
        }
        None | Some(CallerScope::OwnerPrivate) => Ok((moss::home_dir(&active_state), None)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use moss_core::moss::progress::{ActiveSlackTarget, TurnPhase, TurnProgress};

    fn mk_args() -> ProgressArgs {
        ProgressArgs {
            status: None,
            say: None,
            plan: None,
            tasks: Vec::new(),
            channel: None,
            thread: None,
            json: false,
        }
    }

    #[test]
    fn refuses_subtasks_and_empty_invocations() {
        let dir = tempfile::tempdir().unwrap();
        let err = run_in(
            ProgressArgs {
                status: Some("working".into()),
                ..mk_args()
            },
            true,
            dir.path(),
            None,
        )
        .unwrap_err();
        assert!(err.to_string().contains("subtasks"));

        let err_empty = run_in(mk_args(), false, dir.path(), None).unwrap_err();
        assert!(err_empty.to_string().contains("--status"));

        // `--status` alone with NO active turn (`turn-progress.json` & `active-slack-target.json`
        // both missing) MUST fail instead of claiming silent success.
        let err_no_turn = run_in(
            ProgressArgs {
                status: Some("checking".into()),
                ..mk_args()
            },
            false,
            dir.path(),
            None,
        )
        .unwrap_err();
        assert!(err_no_turn.to_string().contains("no active Slack turn"));
    }

    #[test]
    fn plane_b_worker_blocks_cross_channel_and_owner_dm() {
        let dir = tempfile::tempdir().unwrap();
        let now = now_ms();
        progress::write_active_target(
            dir.path(),
            &ActiveSlackTarget {
                schema: PROGRESS_SCHEMA,
                msg_id: "m-b1".into(),
                channel_id: "C0123456789".into(),
                thread_ts: "1733000001.000100".into(),
                updated_at_ms: now,
            },
        )
        .unwrap();

        // Cross-channel rejected.
        let err_ch = run_in(
            ProgressArgs {
                say: Some("hello".into()),
                channel: Some("C0999999999".into()),
                ..mk_args()
            },
            false,
            dir.path(),
            Some("C0123456789"),
        )
        .unwrap_err();
        assert!(err_ch.to_string().contains("cross-channel"));

        // Owner DM rejected.
        let err_dm = run_in(
            ProgressArgs {
                say: Some("leak".into()),
                channel: Some("D0OWNERDM01".into()),
                ..mk_args()
            },
            false,
            dir.path(),
            Some("C0123456789"),
        )
        .unwrap_err();
        assert!(err_dm.to_string().contains("Owner DM"));

        // Same bound channel succeeds via auto-target.
        let out = run_in(
            ProgressArgs {
                say: Some("working on it".into()),
                ..mk_args()
            },
            false,
            dir.path(),
            Some("C0123456789"),
        )
        .unwrap();
        assert!(out.said);
        assert_eq!(out.channel.as_deref(), Some("C0123456789"));
        assert_eq!(out.thread.as_deref(), Some("1733000001.000100"));
        let says = progress::list_progress_says(dir.path());
        assert_eq!(says.len(), 1);
        assert!(!says[0].1.is_delegation);
    }

    #[test]
    fn auto_targets_strips_controls_redacts_truncates_and_preserves_agent_status() {
        let dir = tempfile::tempdir().unwrap();
        let now = now_ms();
        progress::write(
            dir.path(),
            &TurnProgress {
                schema: PROGRESS_SCHEMA,
                updated_at_ms: now,
                active_msg_id: "m-a1".into(),
                phase: TurnPhase::Tool,
                tool_name: Some("Bash".into()),
                dispatched_at_ms: now - 1_000,
                last_progress_at_ms: now,
                error_hint: None,
                custom_status: None,
                agent_progress_at_ms: None,
                agent_say_at_ms: None,
            },
        )
        .unwrap();
        progress::write_active_target(
            dir.path(),
            &ActiveSlackTarget {
                schema: PROGRESS_SCHEMA,
                msg_id: "m-a1".into(),
                channel_id: "D0OWNERDM01".into(),
                thread_ts: "1733000002.000100".into(),
                updated_at_ms: now,
            },
        )
        .unwrap();

        // 1. `--status` writes `agent-status.json` without setting `agent_say_at_ms`.
        let st_out = run_in(
            ProgressArgs {
                status: Some("核对服务日志\x07中…".into()),
                json: true,
                ..mk_args()
            },
            false,
            dir.path(),
            None,
        )
        .unwrap();
        assert_eq!(st_out.status.as_deref(), Some("核对服务日志 中…"));
        assert!(!st_out.said);
        let ast1 = progress::read_agent_status(dir.path()).unwrap();
        assert_eq!(ast1.msg_id, "m-a1");
        assert_eq!(ast1.custom_status.as_deref(), Some("核对服务日志 中…"));
        assert!(ast1.agent_status_at_ms.is_some());
        assert!(ast1.agent_say_at_ms.is_none());

        // 2. `--say` strips control chars (keeping \n and \t), redacts secrets, bounds length,
        //    sets `agent_say_at_ms`, and preserves previous `custom_status`.
        let oversized = format!(
            concat!("line1\x07\x1b[31m\n\txox", "b-1234567890-abcdef123456 {}"),
            "a".repeat(MAX_PROGRESS_SAY_CHARS + 200)
        );
        let say_out = run_in(
            ProgressArgs {
                say: Some(oversized),
                json: true,
                ..mk_args()
            },
            false,
            dir.path(),
            None,
        )
        .unwrap();
        assert!(say_out.said);
        assert_eq!(say_out.channel.as_deref(), Some("D0OWNERDM01"));
        assert_eq!(say_out.thread.as_deref(), Some("1733000002.000100"));

        let says = progress::list_progress_says(dir.path());
        assert_eq!(says.len(), 1);
        let text = &says[0].1.text;
        assert!(!text.contains('\x07'));
        assert!(!text.contains('\x1b'));
        assert!(text.contains('\n'));
        assert!(text.contains('\t'));
        assert!(!text.contains(concat!("xox", "b-1234567890")));
        assert!(text.contains("[REDACTED]"));
        assert!(text.chars().count() <= MAX_PROGRESS_SAY_CHARS);

        let ast2 = progress::read_agent_status(dir.path()).unwrap();
        assert_eq!(ast2.custom_status.as_deref(), Some("核对服务日志 中…"));
        assert!(ast2.agent_status_at_ms.is_some());
        assert!(ast2.agent_say_at_ms.is_some());
    }

    #[test]
    fn plan_and_task_upsert_sanitizes_and_merges() {
        let dir = tempfile::tempdir().unwrap();
        let now = now_ms();
        progress::write(
            dir.path(),
            &TurnProgress {
                schema: PROGRESS_SCHEMA,
                updated_at_ms: now,
                active_msg_id: "m-plan-1".into(),
                phase: TurnPhase::Tool,
                tool_name: Some("Bash".into()),
                dispatched_at_ms: now - 1_000,
                last_progress_at_ms: now,
                error_hint: None,
                custom_status: None,
                agent_progress_at_ms: None,
                agent_say_at_ms: None,
            },
        )
        .unwrap();

        let out1 = run_in(
            ProgressArgs {
                plan: Some("排查服务延迟".into()),
                tasks: vec![
                    "t1:in_progress:检查最近报错日志".into(),
                    "t2:pending:核对上游配置".into(),
                ],
                ..mk_args()
            },
            false,
            dir.path(),
            None,
        )
        .unwrap();
        assert_eq!(out1.plan_tasks, 2);

        // Update t1 to complete and add t3, redacting secrets in task title.
        let out2 = run_in(
            ProgressArgs {
                tasks: vec![
                    "t1:complete:日志检查完成".into(),
                    format!(
                        "t3:in_progress:验证 {} token",
                        concat!("xox", "b-1234567890-secret123")
                    ),
                ],
                ..mk_args()
            },
            false,
            dir.path(),
            None,
        )
        .unwrap();
        assert_eq!(out2.plan_tasks, 3);

        let plan = progress::read_turn_plan(dir.path()).unwrap();
        assert_eq!(plan.msg_id, "m-plan-1");
        assert_eq!(plan.title, "排查服务延迟");
        assert_eq!(plan.tasks.len(), 3);
        assert_eq!(plan.tasks[0].task_id, "t1");
        assert_eq!(plan.tasks[0].status, "complete");
        assert_eq!(plan.tasks[1].task_id, "t2");
        assert_eq!(plan.tasks[1].status, "pending");
        assert_eq!(plan.tasks[2].task_id, "t3");
        assert!(plan.tasks[2].title.contains("[REDACTED]"));
        assert!(!plan.tasks[2].title.contains(concat!("xox", "b-1234567890")));
    }

    #[test]
    fn stale_or_mismatched_active_target_never_bleeds_thread_ts() {
        let dir = tempfile::tempdir().unwrap();
        let now = now_ms();

        // 1. Mismatched msg_id between turn-progress.json ("m-new") and active-slack-target.json ("m-old"):
        //    omitting --channel fails, and passing explicit --channel MUST NOT reuse old thread_ts!
        progress::write(
            dir.path(),
            &TurnProgress {
                schema: PROGRESS_SCHEMA,
                updated_at_ms: now,
                active_msg_id: "m-new".into(),
                phase: TurnPhase::Tool,
                tool_name: Some("Bash".into()),
                dispatched_at_ms: now - 500,
                last_progress_at_ms: now,
                error_hint: None,
                custom_status: None,
                agent_progress_at_ms: None,
                agent_say_at_ms: None,
            },
        )
        .unwrap();
        progress::write_active_target(
            dir.path(),
            &ActiveSlackTarget {
                schema: PROGRESS_SCHEMA,
                msg_id: "m-old".into(),
                channel_id: "D0OWNERDM01".into(),
                thread_ts: "1733000001.000100".into(),
                updated_at_ms: now,
            },
        )
        .unwrap();

        assert!(run_in(
            ProgressArgs {
                say: Some("daily digest".into()),
                ..mk_args()
            },
            false,
            dir.path(),
            None,
        )
        .is_err());

        let explicit = run_in(
            ProgressArgs {
                say: Some("daily digest".into()),
                channel: Some("D0OWNERDM01".into()),
                ..mk_args()
            },
            false,
            dir.path(),
            None,
        )
        .unwrap();
        assert_eq!(explicit.channel.as_deref(), Some("D0OWNERDM01"));
        assert_eq!(
            explicit.thread, None,
            "mismatched active-slack-target must NEVER bleed stale thread_ts"
        );

        // 2. Expired active-slack-target (>30m old) without turn-progress.json MUST also be ignored.
        progress::clear(dir.path());
        progress::write_active_target(
            dir.path(),
            &ActiveSlackTarget {
                schema: PROGRESS_SCHEMA,
                msg_id: "m-stale".into(),
                channel_id: "D0OWNERDM01".into(),
                thread_ts: "1733000002.000200".into(),
                updated_at_ms: now - ACTIVE_TARGET_MAX_AGE_MS - 60_000,
            },
        )
        .unwrap();
        assert!(run_in(
            ProgressArgs {
                say: Some("new message".into()),
                ..mk_args()
            },
            false,
            dir.path(),
            None,
        )
        .is_err());
    }
}
