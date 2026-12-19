//! `cc-moss slack status|manifest|connect|disconnect|test|history|directory` CLI commands
//! and the daemon's background Slack Socket Mode bridge.

mod auth;
mod bridge;
mod commands;
mod history_cli;
mod inbound;
mod interactions;
mod notifications;
mod outbox;
mod replies;
mod state;
mod status_cli;

#[cfg(test)]
mod tests;

#[allow(unused_imports)]
use self::auth::*;
#[allow(unused_imports)]
use self::bridge::*;
#[allow(unused_imports)]
use self::commands::*;
#[allow(unused_imports)]
use self::history_cli::*;
#[allow(unused_imports)]
use self::inbound::*;
#[allow(unused_imports)]
use self::interactions::*;
#[allow(unused_imports)]
use self::notifications::*;
#[allow(unused_imports)]
use self::outbox::*;
#[allow(unused_imports)]
use self::replies::*;
#[allow(unused_imports)]
use self::state::*;
#[allow(unused_imports)]
use self::status_cli::*;

pub use self::bridge::SlackSupervisor;
#[allow(dead_code)]
pub type SlackBridgeSupervisor = SlackSupervisor;
pub(crate) use self::commands::{
    build_autonomous_skills_upgrade_prompt, build_runtime_upgrade_prompt,
    build_skills_upgrade_prompt,
};

use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::{Hash, Hasher};
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use anyhow::{bail, Context, Result};
use serde::Deserialize;
use serde_json::{json, Value};

use moss_core::ask::{self, AnswerError, Reason};
use moss_core::config::{
    is_valid_slack_channel_id, is_valid_slack_home_channel_id, is_valid_slack_user_id, Config,
    MossMode,
};
use moss_core::daemon::{self as core_daemon, Paths};
use moss_core::moss::act::{append_audit, audit_path};
use moss_core::moss::evolution::{
    self, EvolveDecision, EvolveProposal, EvolveStatus, EvolveTarget,
};
use moss_core::moss::{self, chat, inbox, progress};
use moss_core::proactive;
use moss_core::registry::Registry;
use moss_core::skills_user::{self, ProposalStatus};
use moss_core::slack::api::{
    AppendStreamRequest, AuthTestResponse, CanvasCreateResponse, CompleteUploadFile,
    CompleteUploadRequest, HttpSlackApi, PostMessageRequest, SlackApi, SlackApiError,
    StartStreamRequest, StopStreamRequest, SuggestedPrompt, UpdateMessageRequest, UploadComment,
};
use moss_core::slack::app_home::{
    self, HomeInteraction, HomeSessionRow, HomeTodoRow, OwnerHomeSnapshot, MAX_HOME_SESSIONS,
    MAX_HOME_TODOS,
};
use moss_core::slack::approval::{
    classify_reaction_intent, classify_text_approval_intent, scrub_internal_leaks_for_human,
    ApprovalIntent,
};
use moss_core::slack::blockkit::{
    self, CronInteraction, EvolveInteraction, PlanTask, PlanTaskStatus, ResolvedStatus,
    SlackAskAction, SlackFeedbackInteraction, SlackReplyButtonAction, SlackSkillAction,
    StepUpInteraction,
};
use moss_core::slack::burst::{self, BurstBuffer, BurstItem, BurstKey};
use moss_core::slack::canvas;
use moss_core::slack::context::{self, CachedUser, PromptContext, WorkspaceContextCache};
use moss_core::slack::delivery;
use moss_core::slack::files::{
    self, InboundSlackFile, OutboxDeliveryMode, OutboxItem, OutboxResult, OutboxStatus,
};
use moss_core::slack::format::{self, RenderedSlackMessage};
use moss_core::slack::keychain::{self, SecretError, SecretStore, SlackTokens};
use moss_core::slack::manifest;
use moss_core::slack::policy::{
    self, AuthDecision, ChannelKind, DenyReason, EventDedup, InboundMessage,
};
use moss_core::slack::response_sla::{
    self, ObservedTurnContext, PersistedPendingReply, SlaAction, SlaConfig, SlaLevel, SlaTracker,
};
use moss_core::slack::routing::{
    self, ActiveThreadTracker, ChatKey, ExecutionPlane, OutboundVerdict, PercentCommand,
    ThreadCommand, TurnOrigin,
};
use moss_core::slack::socket::{
    self, IdleAction, SessionExit, SocketEvent, SocketFrame, BACKOFF_MIN, WATCHDOG_TIMEOUT,
};
use moss_core::slack::step_up::{
    is_turn_tainted_for_plane, StepUpRequest, StepUpStatus, StepUpStore, OWNER_MAIN_PLANE,
};
use moss_core::slack::{
    self, is_valid_app_token, is_valid_bot_token, redact_text, SlackStatus, STATUS_SCHEMA,
};
use moss_core::slot::{now_ms, rfc3339, Status as SlotStatus};
use moss_core::store_dir;
use moss_core::todos::{TodoColumn, TodoStore};

/// Maximum stdin JSON payload accepted by `cc-moss slack connect --stdin-json`.
const MAX_CONNECT_STDIN_BYTES: usize = 64 * 1024;
const VERSION: &str = env!("CARGO_PKG_VERSION");
/// How often the Slack bridge refreshes its `asks/takers/slack.alive` heartbeat.
const TAKER_REFRESH_INTERVAL: Duration = Duration::from_secs(30);
/// How often the Slack bridge checks config when idle or disabled.
const CONFIG_RELOAD_INTERVAL: Duration = Duration::from_secs(2);
/// Default safety ceiling for waiting on a Moss reply before dropping pending state & indicators.
const DEFAULT_REPLY_TIMEOUT: Duration = Duration::from_secs(30 * 60);
/// Debug-only override for burst coalescing window in milliseconds (`0` = immediate flush).
const TEST_BURST_MS_ENV: &str = "CC_MOSS_SLACK_BURST_MS";
/// Debug-only override for pending-reply timeout in milliseconds (for timeout cleanup tests).
const TEST_REPLY_TIMEOUT_MS_ENV: &str = "CC_MOSS_SLACK_REPLY_TIMEOUT_MS";
/// Debug-only overrides for L1/L2/L3/stall SLA timers in milliseconds (for deterministic SLA tests).
const TEST_SLA_L1_MS_ENV: &str = "CC_MOSS_SLACK_SLA_L1_MS";
const TEST_SLA_L2_MS_ENV: &str = "CC_MOSS_SLACK_SLA_L2_MS";
const TEST_SLA_L2_BLOCKER_MS_ENV: &str = "CC_MOSS_SLACK_SLA_L2_BLOCKER_MS";
const TEST_SLA_L3_MS_ENV: &str = "CC_MOSS_SLACK_SLA_L3_MS";
const TEST_SLA_STALL_MS_ENV: &str = "CC_MOSS_SLACK_SLA_STALL_MS";
/// Debug-only cap on outbox HTTP 429 retry backoff in milliseconds (for fast rate-limit tests).
const TEST_OUTBOX_BACKOFF_CAP_MS_ENV: &str = "CC_MOSS_OUTBOX_BACKOFF_CAP_MS";
/// Cooldown between polite non-owner DM deflection replies per `(sender_id, channel_id)`.
const NON_OWNER_DM_COOLDOWN: Duration = Duration::from_secs(30 * 60);
/// Sliding window for detecting repeated non-owner DM bombing attempts per `sender_id`.
const NON_OWNER_DM_BOMB_WINDOW: Duration = Duration::from_secs(10 * 60);
/// Number of DM attempts within [`NON_OWNER_DM_BOMB_WINDOW`] that activates the 24h silent shield.
const NON_OWNER_DM_BOMB_THRESHOLD: usize = 3;
/// Sliding window for counting polite deflections sent to a single `sender_id`.
const NON_OWNER_DM_DAILY_WINDOW: Duration = Duration::from_secs(24 * 60 * 60);
/// Number of polite deflections within 24h that activates the 24h silent shield.
const NON_OWNER_DM_DAILY_DEFLECTION_THRESHOLD: usize = 2;
/// Duration of the silent shield once activated (zero replies, at most 1 Owner alert per 24h).
const NON_OWNER_DM_SHIELD_DURATION: Duration = Duration::from_secs(24 * 60 * 60);
/// Upper bound on tracked non-owner senders / pairs in memory.
const NON_OWNER_DM_MAX_TRACKED: usize = 1024;
/// Maximum number of in-flight 2-step outbox progress entries retained across 429 retries.
const MAX_OUTBOX_PARTIAL_PROGRESS: usize = 256;
/// Maximum number of recently delivered/dropped proactive notice IDs remembered in memory
/// so a failed disk `ack_notice` can never cause repeated Slack deliveries.
const MAX_ACKED_PROACTIVE_NOTICES: usize = 512;
/// Minimum prefix length required for `!approve <prefix>` / `!deny <prefix>` Step-Up matching.
const MIN_STEP_UP_PREFIX_LEN: usize = 8;

fn effective_burst_window() -> Duration {
    super::app::test_override(TEST_BURST_MS_ENV)
        .and_then(|p| p.to_str().and_then(|s| s.trim().parse::<u64>().ok()))
        .map(Duration::from_millis)
        .unwrap_or(burst::BURST_WINDOW)
}

fn effective_reply_timeout() -> Duration {
    super::app::test_override(TEST_REPLY_TIMEOUT_MS_ENV)
        .and_then(|p| p.to_str().and_then(|s| s.trim().parse::<u64>().ok()))
        .map(Duration::from_millis)
        .unwrap_or(DEFAULT_REPLY_TIMEOUT)
}

fn test_duration_ms(var: &str) -> Option<Duration> {
    super::app::test_override(var)
        .and_then(|p| p.to_str().and_then(|s| s.trim().parse::<u64>().ok()))
        .map(Duration::from_millis)
}

fn effective_sla_config() -> SlaConfig {
    let mut cfg = SlaConfig::with_hard_timeout(effective_reply_timeout());
    if let Some(d) = test_duration_ms(TEST_SLA_L1_MS_ENV) {
        cfg.l1_status_after = d;
    }
    if let Some(d) = test_duration_ms(TEST_SLA_L2_MS_ENV) {
        cfg.l2_checkin_after = d;
    }
    if let Some(d) = test_duration_ms(TEST_SLA_L2_BLOCKER_MS_ENV) {
        cfg.l2_blocker_after = d;
    }
    if let Some(d) = test_duration_ms(TEST_SLA_L3_MS_ENV) {
        cfg.l3_update_after = d;
        cfg.l3_repeat_every = d;
    }
    if let Some(d) = test_duration_ms(TEST_SLA_STALL_MS_ENV) {
        cfg.stall_warn_after = d / 2;
        cfg.stall_prompt_after = d;
    }
    cfg
}

fn outbox_retry_delay(retry_after_secs: u64) -> Duration {
    let delay = Duration::from_secs(retry_after_secs.max(1));
    if let Some(cap_ms) = super::app::test_override(TEST_OUTBOX_BACKOFF_CAP_MS_ENV)
        .and_then(|p| p.to_str().and_then(|s| s.trim().parse::<u64>().ok()))
    {
        delay.min(Duration::from_millis(cap_ms.max(1)))
    } else {
        delay
    }
}

fn rate_limit_retry_after(err: &SlackApiError) -> Option<u64> {
    match err {
        SlackApiError::RateLimited { retry_after_secs } => Some(*retry_after_secs),
        _ => None,
    }
}

pub struct HistoryArgs {
    pub channel: Option<String>,
    pub thread: Option<String>,
    pub since: Option<String>,
    pub before: Option<String>,
    pub limit: Option<usize>,
    pub query: Option<String>,
    pub json: bool,
}

pub enum Action {
    Status { json: bool },
    Manifest,
    Connect { stdin_json: bool },
    Disconnect,
    Test { json: bool },
    History(HistoryArgs),
    Directory { refresh: bool, json: bool },
}

/// Entry point for `cc-moss slack ...`.
pub fn run(action: Action) -> ExitCode {
    match action {
        Action::Status { json } => wrap(cmd_status(json)),
        Action::Manifest => wrap(cmd_manifest()),
        Action::Connect { stdin_json } => wrap(cmd_connect(stdin_json)),
        Action::Disconnect => wrap(cmd_disconnect()),
        Action::Test { json } => cmd_test(json),
        Action::History(args) => wrap(cmd_history(args)),
        Action::Directory { refresh, json } => wrap(cmd_directory(refresh, json)),
    }
}

fn wrap(res: Result<()>) -> ExitCode {
    match res {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("cc-moss: {}", redact_text(&format!("{e:#}")));
            ExitCode::FAILURE
        }
    }
}

fn effective_state_dir() -> PathBuf {
    if let Some(p) = std::env::var_os("CC_MOSS_STATE_DIR").filter(|v| !v.is_empty()) {
        return PathBuf::from(p);
    }
    super::daemon::state()
}

fn effective_config_path() -> PathBuf {
    if let Some(p) = std::env::var_os("CC_MOSS_CONFIG").filter(|v| !v.is_empty()) {
        return PathBuf::from(p);
    }
    super::daemon::pinned_config().unwrap_or_else(moss_core::config::config_path)
}

// ---------------------------------------------------------------- CLI commands

fn cmd_manifest() -> Result<()> {
    println!("{}", manifest::manifest_json());
    Ok(())
}

/// Apply `±20%` random jitter to a Socket Mode reconnect backoff delay to avoid
/// synchronized thundering-herd reconnect storms after transient outages.
fn jittered_backoff(base: Duration) -> Duration {
    use std::collections::hash_map::RandomState;
    use std::hash::BuildHasher;
    static JITTER_SEQ: AtomicU64 = AtomicU64::new(0);
    let base_ms = u64::try_from(base.as_millis()).unwrap_or(u64::MAX).max(200);
    let seq = JITTER_SEQ.fetch_add(1, Ordering::Relaxed);
    let entropy = RandomState::new().hash_one(seq);
    // Map uniform 64-bit entropy into `[80, 120]` percent (41 buckets).
    let pct = 80 + (entropy % 41);
    let jittered_ms = base_ms.saturating_mul(pct) / 100;
    Duration::from_millis(jittered_ms.max(200))
}

fn log_daemon(paths: &Paths, msg: &str) {
    let line = format!("{} slack: {}", rfc3339(now_ms()), redact_text(msg));
    let _ = core_daemon::append_log(&paths.log, &line);
}

fn sleep_interruptible(stop: &Arc<AtomicBool>, dur: Duration) {
    let deadline = Instant::now() + dur;
    while !stop.load(Ordering::Relaxed) && Instant::now() < deadline {
        let left = deadline.saturating_duration_since(Instant::now());
        std::thread::park_timeout(left.min(Duration::from_millis(250)));
    }
}

/// How often the live Socket Mode bridge refreshes `updated_at_ms` & `daemon_pid`
/// in `slack-status.json` so readers can distinguish a live bridge from a dead/stalled one.
const STATUS_HEARTBEAT_INTERVAL: Duration = Duration::from_secs(30);
/// How often the bridge prunes terminal/expired `step-up/*.json` records older than 24h.
const STEP_UP_PRUNE_INTERVAL: Duration = Duration::from_secs(3600);
