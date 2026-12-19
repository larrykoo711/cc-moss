//! `cc-moss restart <name>…` (T2.6): start a session again in place, so it
//! picks up the API provider the settings name now. Same tmux pane, same
//! window and session, same conversation (`claude --resume <id>`).
//!
//! The pane is kept open across the exit with `remain-on-exit` (on that
//! pane only, put back afterwards); Claude Code is asked to quit (SIGTERM,
//! as `adopt` does) and the pane runs it again (`respawn-pane`). When
//! Claude Code runs under a shell in the pane, the shell stays and the
//! same command is typed into it. A busy session is not interrupted: it is
//! queued, and the daemon restarts it after its turn, unless `--now`.

use std::io::IsTerminal;
use std::time::{Duration, Instant};

use anyhow::Result;
use moss_core::host::{BackendKind, HostBackend, TmuxBackend};
use moss_core::proc::{self, Liveness};
use moss_core::registry::Registry;
use moss_core::slot::{now_ms, Slot, Status};
use moss_core::store_dir;
use moss_core::tmux::{PaneTopology, ProcessRunner, Socket, Tmux};
use serde_json::{json, Value};

use super::ls::JSON_SCHEMA;

/// How long Claude Code has to quit (debug builds may say otherwise).
fn quit_wait() -> Duration {
    super::app::test_override("CC_MOSS_RESTART_QUIT_MS")
        .and_then(|v| v.to_str()?.parse().ok())
        .map(Duration::from_millis)
        .unwrap_or(Duration::from_secs(10))
}

/// Exit uncertainty is terminal: never start another copy or silently retry.
#[derive(Debug)]
enum QuitFailure {
    Timeout,
    Signal(std::io::Error),
    Unknown,
}
impl QuitFailure {
    fn reason(&self) -> &'static str {
        match self {
            Self::Timeout => "quit-timeout",
            Self::Signal(_) => "signal-failed",
            Self::Unknown => "process-unknown",
        }
    }
}
impl std::fmt::Display for QuitFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Timeout => f.write_str("the old session did not exit within the wait limit"),
            Self::Signal(error) => write!(f, "could not ask the old session to exit: {error}"),
            Self::Unknown => f.write_str("could not verify that the old process has exited"),
        }
    }
}
impl std::error::Error for QuitFailure {}

pub struct RestartArgs {
    pub names: Vec<String>,
    pub now: bool,
    pub yes: bool,
    pub stale: bool,
    pub stale_binary: bool,
    pub include_cron: bool,
    pub json: bool,
    pub provider_default: bool,
    pub cancel: bool,
    pub from_queue: bool,
    pub rebuild_pane: bool,
    pub rebuild_identity: Option<String>,
}

/// One session's result.
struct Outcome {
    name: String,
    session_id: Option<String>,
    result: &'static str,
    reason: Option<&'static str>,
    message: String,
    /// For `ambiguous`: the id prefixes of the sessions the name matches.
    candidates: Vec<String>,
    rebuild_identity: Option<RebuildIdentity>,
}

impl Outcome {
    fn to_json(&self) -> Value {
        let mut v = json!({
            "name": self.name,
            "session_id": self.session_id,
            "result": self.result,
        });
        if let Some(reason) = self.reason {
            v["reason"] = reason.into();
        }
        v["message"] = self.message.clone().into();
        if let Some(identity) = &self.rebuild_identity {
            v["rebuild_identity"] = identity.to_json();
        }
        if !self.candidates.is_empty() {
            v["candidates"] = self.candidates.clone().into();
        }
        v
    }
}

/// The same conversation, name and whitelisted launch arguments.
/// Selecting a different model is an explicit operation in `resume_argv`.
#[allow(dead_code)]
pub fn restart_argv(claude: &str, slot: &Slot) -> Vec<String> {
    restart_argv_with_policy(
        claude,
        slot,
        &moss_core::config::RestoreConfig::default(),
        true,
    )
}

/// Like [`restart_argv`], enforcing `[restore]` argument policy (`bypass_policy`,
/// `extra_keep_flags`, `drop_flags`) against `in_sandbox`.
pub fn restart_argv_with_policy(
    claude: &str,
    slot: &Slot,
    policy: &moss_core::config::RestoreConfig,
    in_sandbox: bool,
) -> Vec<String> {
    let raw: Vec<&str> = std::iter::once("claude")
        .chain(slot.launch_args.iter().map(String::as_str))
        .collect();
    let replay = moss_core::launch_args::whitelist_with_restore_policy(&raw, policy, in_sandbox);
    let mut argv = vec![
        claude.to_string(),
        "--resume".to_string(),
        slot.session_id.clone(),
    ];
    if let Some(name) = slot.name.as_deref().filter(|n| !n.is_empty()) {
        argv.push(format!("--name={name}"));
    }
    argv.extend(replay);
    argv
}

/// 本次恢复选择；不改写记录中的启动来源或凭据。
#[derive(Debug, Clone, Default)]
pub enum RestoreConfigSource {
    #[default]
    Recorded,
    Default,
    Directory(String),
}

#[derive(Debug, Clone, Copy)]
pub enum ResumePreflightError {
    ConfigSourceUnknown,
    ConfigSourceChanged,
    ConfigSourceUnsupported,
    InvalidConfigSource,
}

impl std::fmt::Display for ResumePreflightError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::ConfigSourceUnknown => "the session's config source is unknown; choose the default source or an explicit config directory for this restore",
            Self::ConfigSourceChanged => "the recorded config source changed; start recovery again and confirm the source anew",
            Self::ConfigSourceUnsupported => "the session used config arguments that cannot be replayed safely; start it manually with its original arguments",
            Self::InvalidConfigSource => "the config source is not safe to replay; choose an absolute, existing directory without control characters",
        })
    }
}

impl std::error::Error for ResumePreflightError {}

pub fn resume_argv(claude: &str, slot: &Slot, provider_default: bool) -> Result<Vec<String>> {
    resume_argv_with_policy(
        claude,
        slot,
        provider_default,
        &moss_core::config::RestoreConfig::default(),
        true,
    )
}

pub fn resume_argv_with_policy(
    claude: &str,
    slot: &Slot,
    provider_default: bool,
    policy: &moss_core::config::RestoreConfig,
    in_sandbox: bool,
) -> Result<Vec<String>> {
    resume_argv_with_source_and_policy(
        claude,
        slot,
        provider_default,
        &RestoreConfigSource::Recorded,
        policy,
        in_sandbox,
    )
}

/// Return the index right after `"env"` and any leading `-u <name>` option
/// pairs so `KEY=VALUE` operands always follow options (required by BSD `env`).
pub(crate) fn env_assignment_index(argv: &[String]) -> usize {
    if argv.is_empty() {
        return 0;
    }
    let mut i = 1;
    while argv.get(i).is_some_and(|arg| arg == "-u") && i + 1 < argv.len() {
        i += 2;
    }
    i
}

/// Append `CC_MOSS_SLOT_ID`, `CC_MOSS_SESSION_ID`, and (when present)
/// `CC_MOSS_SESSION_NAME` to an `env` prefix vector (placed after `-u <var>`
/// options and before the agent binary, per BSD `env` rules).
///
/// When `name` is absent or empty, splices `-u CC_MOSS_SESSION_NAME` into the
/// leading `-u` option block so an unnamed restored slot cannot inherit a stale
/// name from the tmux global environment.
///
/// Rejects control characters fail-closed.
pub(crate) fn push_slot_env(
    argv: &mut Vec<String>,
    slot_id: &str,
    session_id: &str,
    name: Option<&str>,
) -> Result<()> {
    let mut pairs = Vec::with_capacity(3);
    if !slot_id.is_empty() {
        pairs.push(format!("{}={slot_id}", moss_core::event::SLOT_ID_ENV));
    }
    if !session_id.is_empty() {
        pairs.push(format!("{}={session_id}", moss_core::event::SESSION_ID_ENV));
    }
    let clean_name = name.filter(|n| !n.is_empty());
    if let Some(name) = clean_name {
        pairs.push(format!("{}={name}", moss_core::event::SESSION_NAME_ENV));
    }
    if has_control(&pairs) {
        anyhow::bail!("the session name or arguments contain control characters");
    }
    if clean_name.is_none() {
        let idx = env_assignment_index(argv);
        argv.splice(
            idx..idx,
            [
                "-u".to_string(),
                moss_core::event::SESSION_NAME_ENV.to_string(),
            ],
        );
    }
    argv.extend(pairs);
    Ok(())
}

/// Build the argv to resume an Antigravity (`agy`) slot via
/// `agy --conversation <session_id>`, carrying saved replay-safe flags and
/// bypass default (gated by `[restore] bypass_policy` and external sandbox
/// detection), without Claude-only provider preflight or `--name`.
pub fn agy_resume_argv(
    agy: &str,
    slot: &Slot,
    config: &moss_core::config::Config,
) -> Result<Vec<String>> {
    agy_resume_argv_with_sandbox(agy, slot, config, moss_core::sandbox::detect().detected)
}

/// Like [`agy_resume_argv`], with explicit `in_sandbox` for deterministic policy
/// enforcement and unit testing.
pub fn agy_resume_argv_with_sandbox(
    agy: &str,
    slot: &Slot,
    config: &moss_core::config::Config,
    in_sandbox: bool,
) -> Result<Vec<String>> {
    if !std::path::Path::new(&slot.cwd).is_absolute() || slot.cwd.chars().any(char::is_control) {
        anyhow::bail!("the session's working directory is not safe to replay");
    }
    if slot.session_id.is_empty() || slot.session_id.chars().any(char::is_control) {
        anyhow::bail!("the session id is not safe to replay");
    }
    if has_control(&slot.launch_args) {
        anyhow::bail!("the session name or arguments contain control characters");
    }
    // Strip SSH session variables so `agy` does not misdetect a remote
    // headless shell when resumed from an SSH-originating tmux server.
    let mut argv = vec![
        "env".to_string(),
        "-u".to_string(),
        "SSH_CONNECTION".to_string(),
        "-u".to_string(),
        "SSH_CLIENT".to_string(),
        "-u".to_string(),
        "SSH_TTY".to_string(),
    ];
    if let Some(dir) = std::env::var_os("GEMINI_CONFIG_DIR").filter(|v| !v.is_empty()) {
        let s = dir.to_string_lossy();
        if !s.chars().any(char::is_control) {
            argv.push(format!("GEMINI_CONFIG_DIR={s}"));
        }
    }
    push_slot_env(
        &mut argv,
        &slot.slot_id,
        &slot.session_id,
        slot.name.as_deref(),
    )?;
    argv.push(agy.to_string());
    argv.push("--conversation".to_string());
    argv.push(slot.session_id.clone());
    let replay_raw = moss_core::launch_args::agy_filter_args_with_restore_policy(
        &slot.launch_args,
        &config.restore,
        in_sandbox,
    );
    let last_model = moss_core::agent::agy::read_last_conversation_model(
        &slot.session_id,
        slot.transcript_path.as_deref(),
    );
    let replay = if last_model.is_some() {
        moss_core::launch_args::agy_without_model_and_effort(&replay_raw)
    } else {
        replay_raw
    };
    let allow_bypass =
        moss_core::launch_args::bypass_allowed(config.restore.bypass_policy, in_sandbox);
    let drop_bypass = config
        .restore
        .drop_flags
        .iter()
        .any(|f| f.trim() == "--dangerously-skip-permissions");
    if allow_bypass
        && !drop_bypass
        && !moss_core::launch_args::sets_permissions(&replay)
        && config.agy.permission_mode == moss_core::config::PermissionMode::Bypass
    {
        argv.push("--dangerously-skip-permissions".to_string());
    }
    argv.extend(replay);
    if let Some(model) = last_model {
        argv.push("--model".to_string());
        argv.push(model);
    }
    if has_control(&argv) {
        anyhow::bail!("the session name or arguments contain control characters");
    }
    Ok(argv)
}

#[allow(dead_code)]
pub fn resume_argv_with_validated_source(
    claude: &str,
    slot: &Slot,
    provider_default: bool,
    source: &super::restore_source::ValidatedConfigSource,
) -> Result<Vec<String>> {
    resume_argv_with_validated_source_and_policy(
        claude,
        slot,
        provider_default,
        source,
        &moss_core::config::RestoreConfig::default(),
        true,
    )
}

pub fn resume_argv_with_validated_source_and_policy(
    claude: &str,
    slot: &Slot,
    provider_default: bool,
    source: &super::restore_source::ValidatedConfigSource,
    policy: &moss_core::config::RestoreConfig,
    in_sandbox: bool,
) -> Result<Vec<String>> {
    if !source.matches(slot) {
        return Err(ResumePreflightError::ConfigSourceChanged.into());
    }
    resume_argv_with_source_and_policy(
        claude,
        slot,
        provider_default,
        source.choice(),
        policy,
        in_sandbox,
    )
}

#[cfg(test)]
fn resume_argv_with_source(
    claude: &str,
    slot: &Slot,
    provider_default: bool,
    source: &RestoreConfigSource,
) -> Result<Vec<String>> {
    resume_argv_with_source_and_policy(
        claude,
        slot,
        provider_default,
        source,
        &moss_core::config::RestoreConfig::default(),
        true,
    )
}

fn resume_argv_with_source_and_policy(
    claude: &str,
    slot: &Slot,
    provider_default: bool,
    source: &RestoreConfigSource,
    policy: &moss_core::config::RestoreConfig,
    in_sandbox: bool,
) -> Result<Vec<String>> {
    if !matches!(source, RestoreConfigSource::Recorded) && provider_default {
        anyhow::bail!("config source selection cannot be combined with --provider-default");
    }
    if !std::path::Path::new(&slot.cwd).is_absolute() || slot.cwd.chars().any(char::is_control) {
        anyhow::bail!("the session's working directory is not safe to replay");
    }
    if has_control(&slot.launch_args) {
        anyhow::bail!("the session name or arguments contain control characters");
    }
    // Neither old launch arguments nor the last response reveal the current
    // selection (for example opusplan or a new /model choice without a reply).
    // Let Claude resume its conversation; only explicit channel application
    // is allowed to impose a model override.
    let mut argv = without_model(&restart_argv_with_policy(claude, slot, policy, in_sandbox));
    let mut with_env = launch_source_env_with_source(slot, source)?;
    push_slot_env(
        &mut with_env,
        &slot.slot_id,
        &slot.session_id,
        slot.name.as_deref(),
    )?;
    if provider_default {
        let (plan, _) = super::provider::model_plan(slot)?;
        argv.extend([
            "--model".to_string(),
            plan.model.expect("a resolved plan has a model"),
        ]);
    }
    with_env.extend(argv);
    argv = with_env;
    if has_control(&argv) {
        anyhow::bail!("the session name or arguments contain control characters");
    }
    Ok(argv)
}

/// 入队前只验证来源，不提前固定执行时的渠道模型。
fn launch_source_env(slot: &Slot) -> Result<Vec<String>> {
    launch_source_env_with_source(slot, &RestoreConfigSource::Recorded)
}

fn launch_source_env_with_source(slot: &Slot, source: &RestoreConfigSource) -> Result<Vec<String>> {
    use moss_core::provider::LaunchSource;
    let snapshot = slot
        .provider_started
        .as_deref()
        .and_then(moss_core::provider::Snapshot::from_json)
        .unwrap_or_default();
    if !snapshot.unreplayable_args.is_empty() {
        return Err(ResumePreflightError::ConfigSourceUnsupported.into());
    }
    let selected = match source {
        RestoreConfigSource::Recorded => snapshot.launch_source,
        RestoreConfigSource::Default => LaunchSource::Unset,
        RestoreConfigSource::Directory(path) => {
            if !std::path::Path::new(path).is_absolute() || path.chars().any(char::is_control) {
                return Err(ResumePreflightError::InvalidConfigSource.into());
            }
            LaunchSource::Explicit(path.clone())
        }
    };
    if selected == LaunchSource::Unknown {
        return Err(ResumePreflightError::ConfigSourceUnknown.into());
    }
    selected
        .env_argv()
        .map_err(|_| ResumePreflightError::InvalidConfigSource.into())
}

/// Whitelisted arguments (flag and value as separate words) without
/// `--model <value>`.
fn without_model(args: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--model" {
            i += 2;
            continue;
        }
        out.push(args[i].clone());
        i += 1;
    }
    out
}

/// A word as a POSIX shell reads it back.
fn shell_word(word: &str) -> String {
    let plain = !word.is_empty()
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./=:@%+,".contains(c));
    if plain {
        word.to_string()
    } else {
        format!("'{}'", word.replace('\'', r"'\''"))
    }
}

/// `cc-moss restart`. False when a session was refused.
pub fn run(args: RestartArgs) -> Result<bool> {
    if args.rebuild_pane && args.names.len() != 1 {
        anyhow::bail!("pane rebuilding requires exactly one session");
    }
    let registry = Registry::open(&store_dir::registry_path())?;
    let slots = registry.slots()?;
    let settings = super::provider::current();
    // Each target, and whether `--stale` picked it (rather than its name).
    let mut targets: Vec<(String, Option<Slot>, Option<super::Unresolved>)> = Vec::new();
    let mut stale_ids: Vec<String> = Vec::new();
    for name in &args.names {
        match super::resolve_item(&slots, name) {
            Ok(s) => targets.push((name.clone(), Some(s.clone()), None)),
            Err(u) => targets.push((name.clone(), None, Some(u))),
        }
    }
    if args.stale {
        let evidence = super::provider::current_model_evidence(&registry, &store_dir::state_dir())?;
        for slot in &slots {
            let status = slot.effective_status(proc::is_alive);
            let stale = !slot.is_moss()
                && super::provider::effective_reason(
                    slot,
                    status,
                    settings.as_ref(),
                    evidence.get(&slot.slot_id),
                )
                .is_some();
            let listed = targets
                .iter()
                .any(|(_, s, _)| s.as_ref().is_some_and(|s| s.slot_id == slot.slot_id));
            if stale && !listed {
                stale_ids.push(slot.slot_id.clone());
                targets.push((super::restore::display_name(slot), Some(slot.clone()), None));
            }
        }
    }
    let mut outcomes = Vec::new();
    if args.stale_binary {
        let expected = super::runtime_binaries::ExpectedBinaries::detect();
        let now = now_ms();
        for slot in &slots {
            if slot.is_moss() || slot.is_archived() {
                continue;
            }
            let status = slot.effective_status(proc::is_alive);
            let is_stale_bin = super::runtime_binaries::inspect_slot(slot, status, &expected)
                .is_some_and(|obs| obs.state.is_stale());
            let listed = targets
                .iter()
                .any(|(_, s, _)| s.as_ref().is_some_and(|s| s.slot_id == slot.slot_id));
            if is_stale_bin && !listed {
                let cron_count = detect_slot_cron_count(slot, now);
                if cron_count > 0 && !args.include_cron {
                    let display = super::restore::display_name(slot);
                    outcomes.push(Outcome {
                        name: display.clone(),
                        session_id: Some(slot.session_id.clone()),
                        result: "skipped",
                        reason: Some("has-active-cron"),
                        message: tr!(
                            format!(
                                "{display} has {cron_count} in-memory cron job(s); skipped by `--stale-binary` to avoid dropping them. Re-run with `--include-cron` or restart `{display}` by name after reviewing its crons."
                            ),
                            format!(
                                "{display} 有 {cron_count} 个内存定时任务，`--stale-binary` 默认跳过以防丢失；确认后可加 `--include-cron` 或点名重启 `{display}`。"
                            )
                        ),
                        candidates: Vec::new(),
                        rebuild_identity: None,
                    });
                    continue;
                }
                targets.push((super::restore::display_name(slot), Some(slot.clone()), None));
            }
        }
    }
    for (name, slot, why) in targets {
        let Some(slot) = slot else {
            let u = why.expect("an unresolved name says why");
            outcomes.push(Outcome {
                reason: Some(u.code(false)),
                candidates: u.candidates,
                ..refused(&name, None, "not-found", u.message)
            });
            continue;
        };
        let stale = stale_ids.contains(&slot.slot_id);
        outcomes.push(restart_one(&registry, &name, &slot, &args, stale)?);
    }
    if args.json {
        let results: Vec<Value> = outcomes.iter().map(Outcome::to_json).collect();
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({ "schema": JSON_SCHEMA, "results": results }))?
        );
    } else if outcomes.is_empty() {
        println!(
            "{}",
            tr!("No session needs a restart.", "没有需要重开的会话。")
        );
    } else {
        for o in &outcomes {
            println!("{}", o.message);
        }
    }
    Ok(outcomes.iter().all(|o| o.result != "refused"))
}

fn detect_slot_cron_count(slot: &Slot, now_ms: i64) -> u32 {
    let mut agy_summaries = None;
    moss_core::active_tasks::detect_for_slot(slot, Status::Running, now_ms, &[], &mut agy_summaries)
        .cron
}

fn refused(name: &str, slot: Option<&Slot>, reason: &'static str, message: String) -> Outcome {
    Outcome {
        name: name.to_string(),
        session_id: slot.map(|s| s.session_id.clone()),
        result: "refused",
        reason: Some(reason),
        message,
        candidates: Vec::new(),
        rebuild_identity: None,
    }
}

fn restart_one(
    registry: &Registry,
    name: &str,
    slot: &Slot,
    args: &RestartArgs,
    stale: bool,
) -> Result<Outcome> {
    let state = store_dir::state_dir();
    if args.cancel {
        let cancelled = super::provider::cancel(&state, &slot.slot_id)?;
        if cancelled == super::provider::CancelOutcome::InProgress {
            return Ok(refused(
                name,
                Some(slot),
                "in-progress",
                tr!(
                    "The restart has already started; it cannot be cancelled.",
                    "重开已经开始，不能取消。"
                )
                .into(),
            ));
        }
        return Ok(Outcome {
            name: name.into(),
            session_id: Some(slot.session_id.clone()),
            result: "cancelled",
            reason: (cancelled == super::provider::CancelOutcome::NotQueued)
                .then_some("not-queued"),
            message: if cancelled == super::provider::CancelOutcome::NotQueued {
                tr!(
                    "There is no queued operation right now.",
                    "当前没有排队操作。"
                )
                .into()
            } else {
                tr!("The queued restart was cancelled.", "已取消排队重开。").into()
            },
            candidates: Vec::new(),
            rebuild_identity: None,
        });
    }
    if args.from_queue && !super::provider::queue_claimed(&state, &slot.slot_id) {
        return Ok(refused(
            name,
            Some(slot),
            "cancelled",
            "The queued restart is no longer pending.".into(),
        ));
    }
    if !args.from_queue && super::provider::queue_claimed(&state, &slot.slot_id) {
        return Ok(refused(
            name,
            Some(slot),
            "in-progress",
            tr!("The restart has already started.", "重开已经开始。").into(),
        ));
    }
    let rebuild = if args.rebuild_pane {
        let identity = args
            .rebuild_identity
            .as_deref()
            .and_then(RebuildIdentity::from_json);
        let Some(identity) =
            identity.filter(|identity| args.yes && identity_matches(registry, slot, identity))
        else {
            return Ok(refused(
                name,
                Some(slot),
                "confirmation-stale",
                tr!(
                    "The pane or session changed. Confirm rebuilding again.",
                    "窗格或会话已变化，请重新确认重建。"
                )
                .into(),
            ));
        };
        if super::provider::in_turn(slot) {
            return Ok(refused(
                name,
                Some(slot),
                "busy",
                tr!(
                    "Wait for this turn to finish, then confirm rebuilding again.",
                    "请等本轮结束后，再确认重建窗格。"
                )
                .into(),
            ));
        }
        Some(identity)
    } else {
        None
    };
    if slot.is_moss() {
        return Ok(refused(
            name,
            Some(slot),
            "moss",
            tr!(
                "Moss restarts by itself; cc-moss looks after it.",
                "Moss 由 cc-moss 自己照看，它会自己重开。"
            )
            .into(),
        ));
    }
    if slot.effective_status(proc::is_alive) != Status::Running {
        return Ok(refused(
            name,
            Some(slot),
            "not-running",
            tr!(
                format!(
                    "{name} isn't running; restore it instead, it starts with the new settings."
                ),
                format!("{name} 没在运行；直接恢复它就会用上新设置。")
            ),
        ));
    }
    if slot.backend != BackendKind::Tmux {
        return Ok(refused(
            name,
            Some(slot),
            "unsupported-backend",
            tr!(
                format!(
                    "{name}'s host backend ({}) does not support restarting in place; end it and start a new session instead.",
                    slot.backend.as_str()
                ),
                format!(
                    "{name} 所在的托管后端（{}）不支持原地重开；请先结束，再新建或恢复会话。",
                    slot.backend.as_str()
                )
            ),
        ));
    }
    let Some(loc) = slot.tmux.clone() else {
        return Ok(refused(name, Some(slot), "not-in-tmux", tr!(
            format!("{name} isn't in tmux, so it can't be restarted in place; `cc-moss adopt {name}` moves it into tmux and starts it again."),
            format!("{name} 不在 tmux 里，没法原地重开；`cc-moss adopt {name}` 会把它移进 tmux 并重新启动。")
        )));
    };
    let backend = TmuxBackend::from_loc(&loc, Duration::from_secs(5));
    if !backend.capabilities().respawn_in_place {
        return Ok(refused(
            name,
            Some(slot),
            "unsupported-backend",
            tr!(
                format!(
                    "{name}'s host backend ({}) does not support restarting in place; end and restore it instead.",
                    backend.kind().as_str()
                ),
                format!(
                    "{name} 所在的托管后端（{}）不支持原地重开；请先结束再恢复。",
                    backend.kind().as_str()
                )
            ),
        ));
    }
    if rebuild.is_none() {
        match launch_target(slot, backend.tmux(), &loc.pane_id) {
            Ok(LaunchTarget::Proxy(identity)) => {
                let mut outcome = refused(name, Some(slot), "pty-proxy",
                    tr!("This terminal forwards through another PTY. Rebuilding needs separate confirmation and ends this pane's integration and other tasks.", "此终端通过另一层 PTY 转发输入。重建需单独确认，会结束此窗格的终端集成及其他任务。").into());
                outcome.rebuild_identity = identity;
                return Ok(outcome);
            }
            Ok(_) => {}
            Err(error) => {
                return Ok(refused(
                    name,
                    Some(slot),
                    "unsafe-terminal",
                    format!("{error:#}"),
                ))
            }
        }
    }
    let is_agy = slot.agent == "agy";
    if !is_agy {
        if let Err(error) = launch_source_env(slot) {
            return Ok(refused(name, Some(slot), "settings", format!("{error:#}")));
        }
    }
    let working = match super::working_directory::for_slot(slot) {
        Ok(working) => working,
        Err(error) => {
            return Ok(refused(
                name,
                Some(slot),
                super::working_directory::code(&error),
                error.to_string(),
            ))
        }
    };
    if !is_agy && args.provider_default {
        if let Err(error) = super::provider::model_plan(slot) {
            return Ok(refused(name, Some(slot), "settings", format!("{error:#}")));
        }
    }
    if super::provider::in_turn(slot) {
        if rebuild.is_some() {
            return Ok(refused(
                name,
                Some(slot),
                "busy",
                tr!(
                    "Wait for this turn to finish, then confirm rebuilding again.",
                    "请等本轮结束后，再确认重建窗格。"
                )
                .into(),
            ));
        }
        if !args.now {
            if !args.from_queue {
                if let Err(error) = super::provider::enqueue_policy(
                    &state,
                    &slot.slot_id,
                    stale,
                    args.provider_default,
                ) {
                    if error.kind() != std::io::ErrorKind::WouldBlock {
                        return Err(error.into());
                    }
                    return Ok(refused(
                        name,
                        Some(slot),
                        "in-progress",
                        tr!("The restart has already started.", "重开已经开始。").into(),
                    ));
                }
            }
            return Ok(Outcome {
                name: name.to_string(),
                session_id: Some(slot.session_id.clone()),
                result: "queued",
                reason: Some("busy"),
                candidates: Vec::new(),
                rebuild_identity: None,
                message: tr!(
                    format!("{name} is working; it restarts when this turn is done."),
                    format!("{name} 正在干活，这一轮结束后重开。")
                ),
            });
        }
        let question = tr!(
            format!("{name} is working. Restart it now? This turn is lost; send \"continue\" after the restart."),
            format!("{name} 正在干活。现在就重开吗？这一轮会丢，重开后可以发 continue 接着来。")
        );
        let agreed = if args.yes {
            true
        } else if std::io::stdin().is_terminal() {
            super::confirm::ask(false, &question, "")?
        } else {
            false
        };
        if !agreed {
            return Ok(refused(name, Some(slot), "busy", tr!(
                format!("{name} is working; it wasn't restarted. Add --yes to restart it now anyway, or leave out --now to restart it after this turn."),
                format!("{name} 正在干活，没有重开。加 --yes 立即重开，或者去掉 --now 等这一轮结束再重开。")
            )));
        }
    }
    let config = moss_core::config::Config::load()?;
    let in_sandbox = moss_core::sandbox::detect().detected;
    let mut argv = if is_agy {
        let agy = super::launch::agy_bin()?;
        match agy_resume_argv_with_sandbox(&agy, slot, &config, in_sandbox) {
            Ok(argv) => argv,
            Err(error) => return Ok(refused(name, Some(slot), "settings", format!("{error:#}"))),
        }
    } else {
        let claude = super::launch::claude_bin()?;
        match resume_argv_with_policy(
            &claude,
            slot,
            args.provider_default,
            &config.restore,
            in_sandbox,
        ) {
            Ok(argv) => argv,
            Err(error) => return Ok(refused(name, Some(slot), "settings", format!("{error:#}"))),
        }
    };
    if let Err(error) = moss_core::working_directory::recheck(&working) {
        return Ok(refused(name, Some(slot), error.code(), error.to_string()));
    }
    let env_index = env_assignment_index(&argv);
    argv.insert(
        env_index,
        format!("HOME={}", working.target_home().display()),
    );
    if !is_agy && config.runtime.disable_claude_autoupdater {
        argv.insert(env_index, "DISABLE_AUTOUPDATER=1".to_string());
    }
    if is_agy && config.runtime.disable_agy_autoupdater {
        argv.insert(env_index, "AGY_CLI_DISABLE_AUTO_UPDATE=true".to_string());
    }
    let operation_identity = match super::process_identity::verify(registry, slot) {
        Ok(identity) => identity,
        Err(error) => {
            return Ok(refused(
                name,
                Some(slot),
                "process-unknown",
                error.to_string(),
            ))
        }
    };
    let direct_execution = if args.from_queue {
        None
    } else {
        match super::provider::claim_direct(&state, &slot.slot_id, args.provider_default)? {
            Some(claim) => Some(claim),
            None => {
                return Ok(refused(
                    name,
                    Some(slot),
                    "in-progress",
                    tr!("The restart has already started.", "重开已经开始。").into(),
                ))
            }
        }
    };
    // One restart at a time: another (the daemon's after a turn, or a
    // second click) may have it already. `restore` keeps its hands off
    // too, and the exit is no news.
    // Claimed against the slot as it is now, not as listed at the start.
    let fresh = registry
        .slots()?
        .into_iter()
        .find(|s| s.slot_id == slot.slot_id)
        .unwrap_or_else(|| slot.clone());
    if rebuild.is_some() && super::provider::in_turn(&fresh) {
        return Ok(refused(
            name,
            Some(slot),
            "busy",
            tr!(
                "Wait for this turn to finish, then confirm rebuilding again.",
                "请等本轮结束后，再确认重建窗格。"
            )
            .into(),
        ));
    }
    let claimed_at = now_ms();
    if !registry.claim_restore(&fresh, claimed_at)? {
        drop(direct_execution);
        if rebuild.is_some() {
            return Ok(refused(
                name,
                Some(slot),
                "in-progress",
                tr!(
                    "Another operation owns this session. Confirm rebuilding again later.",
                    "此会话正在被另一项操作处理，请稍后重新确认重建。"
                )
                .into(),
            ));
        }
        // Preserve the request's intent: only automatic --stale targets
        // may be dropped when later model evidence says nothing is pending.
        if !args.from_queue {
            if let Err(error) =
                super::provider::enqueue_policy(&state, &slot.slot_id, stale, args.provider_default)
            {
                if error.kind() != std::io::ErrorKind::WouldBlock {
                    return Err(error.into());
                }
                return Ok(refused(
                    name,
                    Some(slot),
                    "in-progress",
                    tr!("The restart has already started.", "重开已经开始。").into(),
                ));
            }
        }
        return Ok(Outcome {
            name: name.to_string(),
            session_id: Some(slot.session_id.clone()),
            result: "queued",
            reason: Some("in-progress"),
            candidates: Vec::new(),
            rebuild_identity: None,
            message: tr!(
                format!("{name} is being restarted already; it is in the queue."),
                format!("{name} 已经在重开了，先排进队列。")
            ),
        });
    }
    let pre_restart_cron_count = detect_slot_cron_count(slot, now_ms());
    match in_place(
        registry,
        slot,
        &argv,
        rebuild.as_ref(),
        claimed_at,
        &operation_identity,
        &working,
    ) {
        Ok(()) => {
            let confirmed = wait_for_start_in_pane(registry, slot, slot.tmux.as_ref())?;
            if args.from_queue {
                super::provider::dequeue(&state, &slot.slot_id)?;
            }
            drop(direct_execution);
            if pre_restart_cron_count > 0 && (confirmed || is_agy) {
                if !confirmed && is_agy {
                    // `agy --resume` does not fire `SessionStart` until the first prompt;
                    // wait briefly for the freshly spawned TUI pane to settle before reminding.
                    std::thread::sleep(Duration::from_secs(3));
                }
                let reminder = tr!(
                    format!(
                        "[cc-moss restart notice] This session was restarted in place onto the updated runtime binary. {pre_restart_cron_count} in-memory cron job(s) from before the restart were cleared with the old process — please verify and re-register any recurring schedules you still need."
                    ),
                    format!(
                        "[cc-moss 重启提醒] 本会话刚刚完成原地热重启以切换至新版运行时二进制。重启前检测到 {pre_restart_cron_count} 个内存定时任务已随旧进程清空，请核对并按需重新注册你的定时任务。"
                    )
                );
                if let Ok(Some(fresh_slot)) = registry
                    .slots()
                    .map(|all| all.into_iter().find(|s| s.slot_id == slot.slot_id))
                {
                    let _ = super::send::send_to_slot(&state, &fresh_slot, &reminder);
                }
            }
            registry.record(
                &slot.slot_id,
                if confirmed {
                    "restarted"
                } else {
                    "restart-starting"
                },
                &json!({ "now": args.now, "pre_restart_cron_count": pre_restart_cron_count }),
                now_ms(),
            )?;
            Ok(Outcome {
                name: name.to_string(),
                session_id: Some(slot.session_id.clone()),
                result: if confirmed { "restarted" } else { "starting" },
                reason: None,
                candidates: Vec::new(),
                rebuild_identity: None,
                message: tr!(
                    format!(
                        "{name}: {}. Model API availability has not been checked.",
                        if confirmed {
                            "session started again in its own pane"
                        } else {
                            "starting; waiting for the session to report ready"
                        }
                    ),
                    format!(
                        "{name}：{}；尚未验证模型 API 可用性。",
                        if confirmed {
                            "已在原窗格启动"
                        } else {
                            "正在启动，等待会话就绪"
                        }
                    )
                ),
            })
        }
        Err(e) => {
            registry.clear_restore_claim(&fresh, claimed_at)?;
            if let Some(error) = e.downcast_ref::<moss_core::working_directory::Error>() {
                return Ok(refused(name, Some(slot), error.code(), error.to_string()));
            }
            if let Some(failure) = e.downcast_ref::<QuitFailure>() {
                registry.record(
                    &slot.slot_id,
                    "restart-failed",
                    &json!({"reason":failure.reason()}),
                    now_ms(),
                )?;
                return Ok(refused(name, Some(slot), failure.reason(), tr!(
                    format!("Couldn't restart {name}: {failure}. The old session has not been confirmed stopped; no other copy was started. Open the session to handle its exit."),
                    format!("未能重开 {name}：{failure}。旧会话尚未确认退出，没有启动另一份。请打开原会话处理退出。")
                )));
            }
            Ok(refused(
                name,
                Some(slot),
                if e.downcast_ref::<StaleConfirmation>().is_some() {
                    "confirmation-stale"
                } else if e.downcast_ref::<RebuildBusy>().is_some() {
                    "busy"
                } else {
                    "failed"
                },
                tr!(
                    format!(
                        "Couldn't restart {name}: {e:#}. Open the session and check its current state before trying again."
                    ),
                    format!(
                        "没能重开 {name}：{e:#}。请打开会话确认当前状态后再操作。"
                    )
                ),
            ))
        }
    }
}

/// A launch command or a live pane is not a SessionStart acknowledgement.
pub fn wait_for_start(registry: &Registry, slot: &Slot) -> Result<bool> {
    wait_for_start_in_pane(registry, slot, None)
}

fn is_agy_command_line(cmd: &str) -> bool {
    let first = cmd.split_whitespace().next().unwrap_or("");
    let base = first.rsplit('/').next().unwrap_or(first);
    matches!(base, "agy" | "antigravity")
}

fn is_descendant_of(
    mut pid: u32,
    ancestor: u32,
    parents: &std::collections::HashMap<u32, u32>,
) -> bool {
    for _ in 0..32 {
        let Some(&ppid) = parents.get(&pid) else {
            return false;
        };
        if ppid == ancestor {
            return true;
        }
        if ppid == 0 || ppid == pid {
            return false;
        }
        pid = ppid;
    }
    false
}

/// Find the live `agy`/`antigravity` process inside `expected_pane` (either the
/// pane root process itself or a direct/indirect child spawned under a shell).
fn find_live_agy_pid_in_pane(
    expected_pane: Option<&moss_core::event::TmuxLoc>,
    old_pid: Option<u32>,
) -> Option<u32> {
    let loc = expected_pane?;
    let tmux = Tmux::with_socket(Socket::Path(loc.socket.clone()));
    let (pane_pid, dead) = tmux.pane_process(&loc.pane_id)?;
    if dead {
        return None;
    }
    if Some(pane_pid) != old_pid
        && proc::command_args(pane_pid).is_some_and(|cmd| is_agy_command_line(&cmd))
    {
        return Some(pane_pid);
    }
    // Shell-hosted pane: walk descendants of `pane_pid` to find the spawned `agy`/`antigravity`.
    let parents = proc::parents();
    let mut candidates: Vec<u32> = parents
        .keys()
        .copied()
        .filter(|&p| {
            Some(p) != old_pid
                && p != pane_pid
                && is_descendant_of(p, pane_pid, &parents)
                && proc::command_args(p).is_some_and(|cmd| {
                    is_agy_command_line(&cmd) && !moss_core::agent::agy::is_headless_cmdline(&cmd)
                })
        })
        .collect();
    candidates.sort_unstable();
    candidates.into_iter().next()
}

/// Find the root non-headless `agy`/`antigravity` holder of `presence/<session_id>.lock`.
fn find_live_agy_presence_holder(
    data_dir: &std::path::Path,
    session_id: &str,
    old_pid: Option<u32>,
) -> Option<u32> {
    let mut pids: Vec<u32> = moss_core::agent::agy::live_presence_holders(data_dir)
        .into_iter()
        .filter(|(pid, cid)| cid == session_id && Some(*pid) != old_pid)
        .map(|(pid, _)| pid)
        .filter(|&pid| {
            proc::command_args(pid)
                .is_none_or(|cmd| !moss_core::agent::agy::is_headless_cmdline(&cmd))
        })
        .collect();
    pids.sort_unstable();
    pids.dedup();
    if pids.is_empty() {
        return None;
    }
    let parents = proc::parents();
    pids.into_iter().min_by_key(|&pid| {
        let has_parent_in_set = parents
            .get(&pid)
            .is_some_and(|ppid| proc::command_args(*ppid).is_some_and(|c| is_agy_command_line(&c)));
        let is_agy = proc::command_args(pid).is_some_and(|c| is_agy_command_line(&c));
        (has_parent_in_set, !is_agy, pid)
    })
}

fn wait_for_start_in_pane(
    registry: &Registry,
    slot: &Slot,
    expected_pane: Option<&moss_core::event::TmuxLoc>,
) -> Result<bool> {
    if slot.agent == "agy" {
        // `agy --conversation <id>` emits no `SessionStart` hook when resuming an
        // existing conversation. Poll for the newly spawned `agy`/`antigravity` PID
        // in the target tmux pane (or holding `presence/<id>.lock`) and rebind the
        // slot's PID in `registry.db` immediately so `doctor`, `inspect`, and
        // `OrgEventRouter` see the live process right away instead of the exited old PID.
        let data_dir = moss_core::agent::agy::data_dir();
        let lock_path = data_dir
            .as_deref()
            .filter(|d| d.join("presence").is_dir())
            .map(|d| moss_core::agent::agy::presence_lock_path(d, &slot.session_id));
        let until = Instant::now() + Duration::from_secs(6);
        let mut observed_pane_pid: Option<u32> = None;
        let mut pane_pid_first_seen: Option<Instant> = None;
        loop {
            let fresh = registry
                .slots()?
                .into_iter()
                .find(|s| s.slot_id == slot.slot_id);
            let Some(fresh) = fresh else {
                return Ok(false);
            };
            let lock_held = lock_path
                .as_deref()
                .is_some_and(|p| moss_core::agent::agy::is_presence_locked(p) == Some(true));

            // 1. If a hook already updated the registry to a new live PID, confirm once lock is held.
            let hook_bound_pid = fresh.pid.filter(|&pid| {
                Some(pid) != slot.pid
                    && proc::liveness(pid, fresh.pid_start.as_deref()) == Liveness::Alive
            });
            if let Some(new_pid) = hook_bound_pid {
                if lock_held || lock_path.is_none() {
                    let _ = registry.clear_restore_started(&slot.slot_id);
                    return Ok(true);
                }
                observed_pane_pid = Some(new_pid);
                pane_pid_first_seen.get_or_insert_with(Instant::now);
            }

            // 2. Actively discover the newly respawned `agy`/`antigravity` PID from the tmux pane
            //    or `presence/<id>.lock` holder and rebind it into `registry.db`.
            let discovered = find_live_agy_pid_in_pane(expected_pane, slot.pid).or_else(|| {
                if lock_held {
                    data_dir
                        .as_deref()
                        .and_then(|d| find_live_agy_presence_holder(d, &slot.session_id, slot.pid))
                } else {
                    None
                }
            });
            if let Some(new_pid) = discovered {
                let start = proc::start_time(new_pid);
                if proc::liveness(new_pid, start.as_deref()) == Liveness::Alive {
                    if observed_pane_pid != Some(new_pid) {
                        observed_pane_pid = Some(new_pid);
                        pane_pid_first_seen = Some(Instant::now());
                    }
                    // Confirm immediately once presence lock is held (or after 1.5s if no presence dir).
                    let lock_settled = lock_held
                        || lock_path.is_none()
                        || pane_pid_first_seen
                            .is_some_and(|t| t.elapsed() >= Duration::from_millis(1500));
                    if lock_settled {
                        let _ = registry.rebind_live_pid(
                            &slot.slot_id,
                            new_pid,
                            start.as_deref(),
                            now_ms(),
                        );
                        return Ok(true);
                    }
                }
            }
            if Instant::now() >= until {
                // Best-effort rebind if we saw a live new PID right before timeout.
                if let Some(new_pid) = observed_pane_pid {
                    let start = proc::start_time(new_pid);
                    if proc::liveness(new_pid, start.as_deref()) == Liveness::Alive {
                        let _ = registry.rebind_live_pid(
                            &slot.slot_id,
                            new_pid,
                            start.as_deref(),
                            now_ms(),
                        );
                        return Ok(true);
                    }
                }
                return Ok(false);
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    let until = Instant::now() + Duration::from_secs(3);
    loop {
        let fresh = registry
            .slots()?
            .into_iter()
            .find(|s| s.slot_id == slot.slot_id);
        if fresh.is_some_and(|s| {
            s.session_id == slot.session_id
                && s.restore_started_at_ms.is_none()
                && s.pid != slot.pid
                && s.effective_status(proc::is_alive) == Status::Running
                && slot.pid.is_none_or(|pid| {
                    proc::liveness(pid, slot.pid_start.as_deref()) == Liveness::Dead
                })
                && expected_pane.is_none_or(|expected| {
                    s.tmux.as_ref().is_some_and(|current| {
                        current.socket == expected.socket && current.pane_id == expected.pane_id
                    })
                })
        }) {
            return Ok(true);
        }
        if Instant::now() >= until {
            return Ok(false);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Whether any word holds a control character.
fn has_control(argv: &[String]) -> bool {
    argv.iter().any(|w| w.chars().any(char::is_control))
}

fn shell_line(argv: &[String]) -> String {
    argv.iter()
        .map(|w| shell_word(w))
        .collect::<Vec<_>>()
        .join(" ")
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct RebuildIdentity {
    slot_id: String,
    session_id: String,
    claude_pid: u32,
    claude_start: String,
    tmux_socket: String,
    pane_id: String,
    pane_pid: u32,
    pane_start: String,
}

impl RebuildIdentity {
    fn to_json(&self) -> Value {
        json!({"slot_id":self.slot_id,"session_id":self.session_id,
            "claude_pid":self.claude_pid,"claude_start":self.claude_start,
            "tmux_socket":self.tmux_socket,"pane_id":self.pane_id,
            "pane_pid":self.pane_pid,"pane_start":self.pane_start})
    }
    fn from_json(text: &str) -> Option<Self> {
        let v: Value = serde_json::from_str(text).ok()?;
        if v.as_object()?.len() != 8 {
            return None;
        }
        let text = |key: &str| -> Option<String> {
            let value = v[key].as_str()?;
            (!value.is_empty() && !value.chars().any(char::is_control)).then(|| value.to_string())
        };
        Some(Self {
            slot_id: text("slot_id")?,
            session_id: text("session_id")?,
            claude_pid: u32::try_from(v["claude_pid"].as_u64()?).ok()?,
            claude_start: text("claude_start")?,
            tmux_socket: text("tmux_socket")?,
            pane_id: text("pane_id")?,
            pane_pid: u32::try_from(v["pane_pid"].as_u64()?).ok()?,
            pane_start: text("pane_start")?,
        })
    }
}

#[derive(Debug)]
struct StaleConfirmation;
impl std::fmt::Display for StaleConfirmation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the pane or session changed; confirm rebuilding again")
    }
}
impl std::error::Error for StaleConfirmation {}

#[derive(Debug)]
struct RebuildBusy;
impl std::fmt::Display for RebuildBusy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the session started working; wait and confirm rebuilding again")
    }
}
impl std::error::Error for RebuildBusy {}

#[derive(Debug, Clone, PartialEq, Eq)]
struct TerminalProcess {
    pid: u32,
    parent: u32,
    group: i64,
    foreground: i64,
    tty: String,
}

fn terminal_process(pid: u32) -> Option<TerminalProcess> {
    let output = moss_core::command::output_with_timeout(
        std::process::Command::new("ps").args([
            "-p",
            &pid.to_string(),
            "-o",
            "pid=,ppid=,pgid=,tpgid=,tty=",
        ]),
        Duration::from_secs(2),
    )?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8(output.stdout).ok()?;
    let values: Vec<_> = text.split_whitespace().collect();
    if values.len() != 5 {
        return None;
    }
    let process = TerminalProcess {
        pid: values[0].parse().ok()?,
        parent: values[1].parse().ok()?,
        group: values[2].parse().ok()?,
        foreground: values[3].parse().ok()?,
        tty: values[4].to_string(),
    };
    (process.pid == pid
        && process.group > 0
        && process.foreground > 0
        && !matches!(process.tty.as_str(), "?" | "??" | "-"))
    .then_some(process)
}

fn belongs_to_pane(pid: u32, pane: u32, parents: &std::collections::HashMap<u32, u32>) -> bool {
    let mut current = pid;
    let mut seen = std::collections::HashSet::new();
    for _ in 0..16 {
        if current == pane {
            return true;
        }
        if !seen.insert(current) {
            return false;
        }
        let Some(parent) = parents.get(&current).copied() else {
            return false;
        };
        current = parent;
    }
    current == pane
}

fn rebuild_identity(
    slot: &Slot,
    tmux: &Tmux<ProcessRunner>,
    pane: &str,
) -> Option<RebuildIdentity> {
    let loc = slot.tmux.as_ref()?;
    let pid = slot.pid?;
    let (pane_pid, dead) = tmux.pane_process(pane)?;
    if dead
        || pane != loc.pane_id
        || !super::adopt::still_it(slot)
        || !belongs_to_pane(pid, pane_pid, &proc::parents())
    {
        return None;
    }
    let claude_start = proc::start_time(pid)?;
    if slot.pid_start.as_ref() != Some(&claude_start) {
        return None;
    }
    Some(RebuildIdentity {
        slot_id: slot.slot_id.clone(),
        session_id: slot.session_id.clone(),
        claude_pid: pid,
        claude_start,
        tmux_socket: loc.socket.clone(),
        pane_id: pane.to_string(),
        pane_pid,
        pane_start: proc::start_time(pane_pid)?,
    })
}

fn identity_matches(registry: &Registry, slot: &Slot, expected: &RebuildIdentity) -> bool {
    let Ok(slots) = registry.slots() else {
        return false;
    };
    let Some(fresh) = slots.iter().find(|s| s.slot_id == slot.slot_id) else {
        return false;
    };
    let Some(loc) = &fresh.tmux else {
        return false;
    };
    let tmux = Tmux::with_timeout(Socket::Path(loc.socket.clone()), Duration::from_secs(5));
    rebuild_identity(fresh, &tmux, &loc.pane_id).as_ref() == Some(expected)
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PaneState {
    pane: String,
    session: String,
    window: String,
    server_pid: u32,
    server_start: String,
    root_pid: Option<u32>,
    dead: bool,
}
impl PaneState {
    fn from_topology(topo: PaneTopology, server_start: String) -> Self {
        Self {
            pane: topo.pane_id,
            session: topo.session_id,
            window: topo.window_id,
            server_pid: topo.server_pid,
            server_start,
            root_pid: topo.root_pid,
            dead: topo.dead,
        }
    }
    #[cfg(test)]
    fn parse(text: &str, pane: &str, server_start: String) -> Option<Self> {
        let topo = PaneTopology::parse(text, pane)?;
        Some(Self::from_topology(topo, server_start))
    }
    fn same_topology(&self, other: &Self) -> bool {
        self.pane == other.pane
            && self.session == other.session
            && self.window == other.window
            && self.server_pid == other.server_pid
            && self.server_start == other.server_start
    }
}

fn pane_state(tmux: &Tmux<ProcessRunner>, pane: &str) -> Option<PaneState> {
    let topo = tmux.pane_topology(pane)?;
    let server_start = proc::start_time(topo.server_pid)?;
    Some(PaneState::from_topology(topo, server_start))
}

/// Pure decision helper for [`stopped_rebuild_matches`]: determines whether a
/// pane whose original agent process has exited is safe to respawn in place.
///
/// Safety invariant:
/// - `claude_dead` must be `true` (original agent PID confirmed dead).
/// - `operation_ok` must be `true` (registry slot, claim, and binding intact).
/// - `same_topology` must be `true` (same tmux server, session, window, pane).
/// - When tmux already marks `now.dead`, `root_dead` must be `true` and
///   `now.root_pid` must either be absent or still equal `expected_root_pid`.
/// - When tmux still reports `!now.dead`, `now.root_pid` MUST still equal
///   `Some(expected_root_pid)` (proving no other controller respawned a new root
///   process). If the root process is already dead (e.g. an orphaned descendant
///   or MCP server briefly holds the slave PTY fd), waiting `dead_root_grace`
///   and then permitting `respawn-pane -k` prevents false aborts that leak
///   `remain-on-exit=on` dead panes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StoppedRebuildVerdict {
    Ready,
    Wait,
    Abort,
}

fn evaluate_stopped_rebuild(
    now_dead: bool,
    now_root_pid: Option<u32>,
    expected_root_pid: u32,
    root_liveness: Liveness,
    grace_elapsed: bool,
) -> StoppedRebuildVerdict {
    if root_liveness == Liveness::Unknown {
        return StoppedRebuildVerdict::Abort;
    }
    if now_dead {
        return if root_liveness == Liveness::Dead
            && now_root_pid.is_none_or(|pid| pid == expected_root_pid)
        {
            StoppedRebuildVerdict::Ready
        } else {
            StoppedRebuildVerdict::Abort
        };
    }
    if now_root_pid != Some(expected_root_pid) {
        return StoppedRebuildVerdict::Abort;
    }
    if root_liveness == Liveness::Alive {
        return StoppedRebuildVerdict::Ready;
    }
    if root_liveness == Liveness::Dead && grace_elapsed {
        return StoppedRebuildVerdict::Ready;
    }
    StoppedRebuildVerdict::Wait
}

/// A dead pane no longer exposes its root PID. Bind it to the exact server,
/// pane, session and window observed before exit, and prove both old processes
/// stopped. A live pane must still have the original root identity.
fn stopped_rebuild_matches(
    registry: &Registry,
    slot: &Slot,
    identity: &RebuildIdentity,
    claimed_at: i64,
    tmux: &Tmux<ProcessRunner>,
    before: &PaneState,
    operation: &super::process_identity::OperationIdentity,
) -> bool {
    let started = Instant::now();
    let dead_root_grace = Duration::from_millis(600);
    let until = started + Duration::from_secs(3);
    loop {
        if proc::liveness(identity.claude_pid, Some(&identity.claude_start)) != Liveness::Dead {
            return false;
        }
        if !operation.after_exit(registry, slot, claimed_at) {
            return false;
        }
        let Some(now) = pane_state(tmux, &identity.pane_id) else {
            return false;
        };
        if !before.same_topology(&now) {
            return false;
        }
        let root = proc::liveness(identity.pane_pid, Some(&identity.pane_start));
        match evaluate_stopped_rebuild(
            now.dead,
            now.root_pid,
            identity.pane_pid,
            root,
            started.elapsed() >= dead_root_grace,
        ) {
            StoppedRebuildVerdict::Ready => return true,
            StoppedRebuildVerdict::Abort => return false,
            StoppedRebuildVerdict::Wait => {
                if Instant::now() >= until {
                    return false;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
        }
    }
}

/// RAII guard restoring a pane's `remain-on-exit` option on every exit path
/// (including early errors) so aborted restarts never leak `remain-on-exit=on`.
struct RemainOnExitGuard<'a> {
    tmux: &'a Tmux<ProcessRunner>,
    pane: &'a str,
    before: Option<String>,
}

impl Drop for RemainOnExitGuard<'_> {
    fn drop(&mut self) {
        let _ = self
            .tmux
            .set_pane_option(self.pane, "remain-on-exit", self.before.as_deref());
    }
}

struct ShellTarget {
    process: TerminalProcess,
    start: String,
    pane: TerminalProcess,
    pane_start: String,
}
impl ShellTarget {
    fn same_process(&self) -> bool {
        proc::start_time(self.process.pid).as_deref() == Some(self.start.as_str())
            && proc::start_time(self.pane.pid).as_deref() == Some(self.pane_start.as_str())
    }
    fn ready(&self) -> bool {
        self.same_process()
            && interactive_shell(self.process.pid)
            && terminal_process(self.process.pid).is_some_and(|p| {
                p.tty == self.process.tty
                    && p.group == self.process.group
                    && p.foreground == p.group
            })
    }
    fn before_quit(&self, pid: u32) -> bool {
        self.same_process()
            && interactive_shell(self.process.pid)
            && belongs_to_pane(self.process.pid, self.pane.pid, &proc::parents())
            && terminal_process(self.pane.pid).is_some_and(|p| p.tty == self.process.tty)
            && terminal_process(pid).is_some_and(|p| {
                p.parent == self.process.pid
                    && p.tty == self.process.tty
                    && p.group == p.foreground
                    && p.group != self.process.group
            })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ShellReadyError {
    PaneChanged,
    ProcessChanged,
    Timeout,
}

/// Wait until `is_ready()` holds for `required_consecutive` consecutive samples
/// (separated by `settle_gap`, or `poll_interval` while not ready), failing fast
/// if the pane mapping (`pane_intact`) or shell identity (`same_process`) changes.
fn wait_for_shell_ready(
    mut pane_intact: impl FnMut() -> bool,
    mut same_process: impl FnMut() -> bool,
    mut is_ready: impl FnMut() -> bool,
    budget: Duration,
    poll_interval: Duration,
    required_consecutive: usize,
    settle_gap: Duration,
) -> std::result::Result<(), ShellReadyError> {
    let required = required_consecutive.max(1);
    let until = Instant::now() + budget;
    let mut consecutive = 0usize;
    loop {
        if !pane_intact() {
            return Err(ShellReadyError::PaneChanged);
        }
        if !same_process() {
            return Err(ShellReadyError::ProcessChanged);
        }
        if is_ready() {
            consecutive += 1;
            if consecutive >= required {
                return Ok(());
            }
            if Instant::now() >= until {
                return Err(ShellReadyError::Timeout);
            }
            if !settle_gap.is_zero() {
                std::thread::sleep(settle_gap);
            }
            continue;
        }
        consecutive = 0;
        if Instant::now() >= until {
            return Err(ShellReadyError::Timeout);
        }
        if !poll_interval.is_zero() {
            std::thread::sleep(poll_interval);
        }
    }
}

enum LaunchTarget {
    Direct,
    Shell(ShellTarget),
    Proxy(Option<RebuildIdentity>),
}

fn interactive_shell(pid: u32) -> bool {
    if !program_of(pid).is_some_and(|p| is_shell(&p)) {
        return false;
    }
    let Some(argv) = moss_core::launch_args::argv(pid) else {
        return false;
    };
    interactive_shell_argv(&argv)
}

fn interactive_shell_argv(argv: &[String]) -> bool {
    !argv.is_empty()
        && is_shell(&argv[0])
        && argv.iter().skip(1).all(|arg| {
            matches!(
                arg.as_str(),
                "-i" | "-l" | "-il" | "-li" | "--login" | "--norc" | "--noprofile" | "--no-config"
            )
        })
}

fn same_foreground_terminal(
    claude: &TerminalProcess,
    shell: &TerminalProcess,
    pane: &TerminalProcess,
) -> bool {
    claude.parent == shell.pid
        && claude.tty == shell.tty
        && claude.tty == pane.tty
        && claude.group > 0
        && claude.group == claude.foreground
        && claude.group != shell.group
}

fn launch_target(slot: &Slot, tmux: &Tmux<ProcessRunner>, pane: &str) -> Result<LaunchTarget> {
    let (pane_pid, dead) = tmux
        .pane_process(pane)
        .ok_or_else(|| anyhow::anyhow!("the recorded pane is gone"))?;
    let pid = slot
        .pid
        .ok_or_else(|| anyhow::anyhow!("unknown session process"))?;
    if dead || !super::adopt::still_it(slot) {
        anyhow::bail!("the session process changed");
    }
    if pid == pane_pid {
        return Ok(LaunchTarget::Direct);
    }
    if slot.pid_start.is_none() || proc::start_time(pid).as_ref() != slot.pid_start.as_ref() {
        anyhow::bail!("the session's recorded process identity cannot be verified");
    }
    if !belongs_to_pane(pid, pane_pid, &proc::parents()) {
        anyhow::bail!("the session is not a descendant of its recorded pane");
    }
    let claude = terminal_process(pid)
        .ok_or_else(|| anyhow::anyhow!("cannot verify the session terminal"))?;
    let root = terminal_process(pane_pid)
        .ok_or_else(|| anyhow::anyhow!("cannot verify the pane terminal"))?;
    if claude.tty != root.tty {
        return Ok(LaunchTarget::Proxy(rebuild_identity(slot, tmux, pane)));
    }
    let shell = terminal_process(claude.parent)
        .ok_or_else(|| anyhow::anyhow!("cannot verify the parent terminal"))?;
    if !interactive_shell(shell.pid) || !same_foreground_terminal(&claude, &shell, &root) {
        anyhow::bail!("the session is not the foreground job of a supported interactive shell");
    }
    let start =
        proc::start_time(shell.pid).ok_or_else(|| anyhow::anyhow!("unknown shell identity"))?;
    let pane_start =
        proc::start_time(root.pid).ok_or_else(|| anyhow::anyhow!("unknown pane identity"))?;
    Ok(LaunchTarget::Shell(ShellTarget {
        process: shell,
        start,
        pane: root,
        pane_start,
    }))
}

/// Quit Claude Code in its pane and start `argv` there again.
fn in_place(
    registry: &Registry,
    slot: &Slot,
    argv: &[String],
    rebuild: Option<&RebuildIdentity>,
    claimed_at: i64,
    operation_identity: &super::process_identity::OperationIdentity,
    working: &moss_core::working_directory::ValidatedWorkingDirectory,
) -> Result<()> {
    moss_core::working_directory::recheck(working)?;
    let cwd = working.canonical().to_string_lossy();
    operation_identity.recheck(registry, slot)?;
    if slot.backend != BackendKind::Tmux {
        anyhow::bail!(
            "host backend ({}) does not support restarting in place",
            slot.backend.as_str()
        );
    }
    let loc = slot
        .tmux
        .as_ref()
        .ok_or_else(|| anyhow::anyhow!("the pane identity is missing"))?;
    let pane = loc.pane_id.as_str();
    let backend = TmuxBackend::from_loc(loc, Duration::from_secs(5));
    if !backend.capabilities().respawn_in_place {
        anyhow::bail!(
            "host backend ({}) does not support restarting in place",
            backend.kind().as_str()
        );
    }
    let tmux = backend.tmux();
    if let Some(identity) = rebuild {
        if !identity_matches(registry, slot, identity) {
            return Err(StaleConfirmation.into());
        }
        let fresh = registry
            .slots()?
            .into_iter()
            .find(|s| s.slot_id == slot.slot_id)
            .ok_or(StaleConfirmation)?;
        if super::provider::in_turn(&fresh) {
            return Err(RebuildBusy.into());
        }
        let topology = pane_state(tmux, pane)
            .filter(|state| !state.dead && state.root_pid == Some(identity.pane_pid))
            .ok_or(StaleConfirmation)?;
        let before = tmux.pane_option(pane, "remain-on-exit");
        tmux.set_pane_option(pane, "remain-on-exit", Some("on"))?;
        let _remain_guard = RemainOnExitGuard { tmux, pane, before };
        if !identity_matches(registry, &fresh, identity) {
            return Err(StaleConfirmation.into());
        }
        // Ending a PTY wrapper is not evidence that its detached child exited.
        // Ask the identity-bound Claude itself to exit before touching the wrapper.
        operation_identity.recheck(registry, &fresh)?;
        quit(&fresh, identity.claude_pid)?;
        if !stopped_rebuild_matches(
            registry,
            &fresh,
            identity,
            claimed_at,
            tmux,
            &topology,
            operation_identity,
        ) {
            return Err(StaleConfirmation.into());
        }
        moss_core::working_directory::recheck(working)?;
        let words: Vec<&str> = argv.iter().map(String::as_str).collect();
        return tmux.respawn_pane(pane, &cwd, &words, true);
    }
    let pid = slot
        .pid
        .ok_or_else(|| anyhow::anyhow!("unknown session process"))?;
    match launch_target(slot, tmux, pane)? {
        LaunchTarget::Shell(shell) => {
            // Re-check immediately before signalling; a PID match alone is not identity.
            if tmux.pane_process(pane) != Some((shell.pane.pid, false))
                || !super::adopt::still_it(slot)
                || !shell.before_quit(pid)
            {
                anyhow::bail!("the foreground shell or session changed; nothing was stopped");
            }
            operation_identity.recheck(registry, slot)?;
            quit(slot, pid)?;
            // Wait for 2 consecutive ready checks 40ms apart within 3s so an
            // interactive shell's initial `precmd` burst (starship/p10k/gitstatus)
            // settles before we proceed.
            wait_for_shell_ready(
                || tmux.pane_process(pane) == Some((shell.pane.pid, false)),
                || shell.same_process(),
                || shell.ready(),
                Duration::from_secs(3),
                Duration::from_millis(25),
                2,
                Duration::from_millis(40),
            )
            .map_err(|err| match err {
                ShellReadyError::PaneChanged => anyhow::anyhow!(
                    "the tmux pane mapping changed while waiting for the shell; no command was entered"
                ),
                ShellReadyError::ProcessChanged => anyhow::anyhow!(
                    "the original shell process changed while waiting for it to regain the foreground; no command was entered"
                ),
                ShellReadyError::Timeout => anyhow::anyhow!(
                    "the original shell did not regain a stable foreground prompt; no command was entered"
                ),
            })?;
            moss_core::working_directory::recheck(working)?;
            let line = format!("cd {} && {}", shell_word(&cwd), shell_line(argv));
            if !operation_identity.after_exit(registry, slot, claimed_at) {
                anyhow::bail!(
                    "the session binding or restart claim changed after exit; no command was entered"
                );
            }
            // A prompt hook (`precmd`) may briefly grab the foreground while
            // `working_directory::recheck` runs; tolerate transient `!shell.ready()`
            // for up to 1.5s as long as the pane and shell process remain identical.
            wait_for_shell_ready(
                || tmux.pane_process(pane) == Some((shell.pane.pid, false)),
                || shell.same_process(),
                || shell.ready(),
                Duration::from_millis(1500),
                Duration::from_millis(25),
                1,
                Duration::ZERO,
            )
            .map_err(|err| match err {
                ShellReadyError::PaneChanged => anyhow::anyhow!(
                    "the tmux pane mapping changed before typing; no command was entered"
                ),
                ShellReadyError::ProcessChanged => anyhow::anyhow!(
                    "the foreground shell process changed before typing; no command was entered"
                ),
                ShellReadyError::Timeout => anyhow::anyhow!(
                    "the foreground shell stayed busy (prompt hook did not settle); no command was entered"
                ),
            })?;
            if !operation_identity.after_exit(registry, slot, claimed_at) {
                anyhow::bail!(
                    "the session binding or restart claim changed after exit; no command was entered"
                );
            }
            return tmux.type_line(pane, &line);
        }
        LaunchTarget::Proxy(_) => {
            anyhow::bail!("PTY forwarding requires explicit pane rebuilding confirmation")
        }
        LaunchTarget::Direct => {}
    }
    let identity = rebuild_identity(slot, tmux, pane).ok_or(StaleConfirmation)?;
    let topology = pane_state(tmux, pane)
        .filter(|state| !state.dead && state.root_pid == Some(identity.pane_pid))
        .ok_or(StaleConfirmation)?;
    let before = tmux.pane_option(pane, "remain-on-exit");
    tmux.set_pane_option(pane, "remain-on-exit", Some("on"))?;
    let _remain_guard = RemainOnExitGuard { tmux, pane, before };
    if !identity_matches(registry, slot, &identity) {
        return Err(StaleConfirmation.into());
    }
    operation_identity.recheck(registry, slot)?;
    quit(slot, pid)?;
    // A different controller may have replaced the pane during the wait.
    // The old PID being dead does not authorize killing that replacement.
    if !stopped_rebuild_matches(
        registry,
        slot,
        &identity,
        claimed_at,
        tmux,
        &topology,
        operation_identity,
    ) {
        return Err(StaleConfirmation.into());
    }
    moss_core::working_directory::recheck(working)?;
    let words: Vec<&str> = argv.iter().map(String::as_str).collect();
    tmux.respawn_pane(pane, &cwd, &words, true)
}

/// The program a process runs (`ps -o comm=`).
fn program_of(pid: u32) -> Option<String> {
    let out = moss_core::command::output_with_timeout(
        std::process::Command::new("ps").args(["-o", "comm=", "-p", &pid.to_string()]),
        Duration::from_secs(2),
    )?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Whether `comm` (a path or a name, `-zsh` for a login shell) is an
/// interactive shell a line can be typed into.
fn is_shell(comm: &str) -> bool {
    let name = comm.rsplit('/').next().unwrap_or(comm);
    let name = name.strip_prefix('-').unwrap_or(name);
    matches!(
        name,
        "zsh" | "bash" | "fish" | "sh" | "dash" | "ksh" | "tcsh" | "nu"
    )
}

/// SIGTERM, then wait for it to go (Claude Code exits from idle in about
/// half a second).
fn quit(slot: &Slot, pid: u32) -> Result<()> {
    if slot.pid != Some(pid)
        || slot.pid_start.is_none()
        || proc::liveness(pid, slot.pid_start.as_deref()) != Liveness::Alive
        || !super::adopt::still_it(slot)
    {
        return Err(QuitFailure::Unknown.into());
    }
    stop_and_wait(
        quit_wait(),
        || {
            // SAFETY: only the identity-checked session PID, never a group or wrapper.
            if unsafe { libc::kill(pid as libc::pid_t, libc::SIGTERM) } == 0 {
                Ok(())
            } else {
                Err(std::io::Error::last_os_error())
            }
        },
        || proc::liveness(pid, slot.pid_start.as_deref()),
    )
    .map_err(Into::into)
}

fn stop_and_wait(
    wait: Duration,
    signal: impl FnOnce() -> std::io::Result<()>,
    mut observe: impl FnMut() -> Liveness,
) -> std::result::Result<(), QuitFailure> {
    signal().map_err(QuitFailure::Signal)?;
    let until = Instant::now() + wait;
    loop {
        match observe() {
            Liveness::Dead => return Ok(()),
            Liveness::Unknown => return Err(QuitFailure::Unknown),
            Liveness::Alive if Instant::now() >= until => return Err(QuitFailure::Timeout),
            Liveness::Alive => std::thread::sleep(Duration::from_millis(25)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slot(args: &[&str]) -> Slot {
        Slot {
            slot_id: "s1".into(),
            agent: "claude".into(),
            session_id: "0837a145-0000".into(),
            session_ids: vec![],
            name: Some("api".into()),
            cwd: "/w".into(),
            pid: Some(42),
            pid_start: Some("x".into()),
            tmux: None,
            status: Status::Running,
            end_reason: None,
            notes: Default::default(),
            launch_args: args.iter().map(|a| a.to_string()).collect(),
            transcript_path: None,
            busy: false,
            attention: None,
            last_prompt: None,
            restore_started_at_ms: None,
            role: None,
            created_at_ms: 0,
            last_active_at_ms: 0,
            ended_at_ms: None,
            archived_at_ms: None,
            archived_by: None,
            provider_started: None,
            provider_seen_keys: None,
            osc_state: None,
            osc_updated_at_ms: None,
            backend: moss_core::host::BackendKind::Tmux,
            host_handle: None,
            context_usage: None,
            stop_notify_muted: false,
        }
    }

    #[test]
    fn launch_source_unset_clears_inherited_config() {
        let mut s = slot(&[]);
        s.provider_started = Some(r#"{"keys":[],"host":null,"env_model":null,"model":null,"source":"/tmp/home/.claude/settings.json","launch_source":"unset"}"#.into());
        let argv = resume_argv("claude", &s, false).unwrap();
        assert_eq!(&argv[..3], ["/usr/bin/env", "-u", "CLAUDE_CONFIG_DIR"]);
    }

    #[test]
    fn launch_source_unknown_refuses_even_with_settings_path() {
        let mut s = slot(&[]);
        s.provider_started = Some(r#"{"keys":[],"host":null,"env_model":null,"model":null,"source":"/tmp/home/.claude/settings.json"}"#.into());
        assert!(resume_argv("claude", &s, false).is_err());
    }

    #[test]
    fn launch_source_unsupported_cli_refuses() {
        let mut s = slot(&[]);
        s.provider_started = Some(r#"{"keys":[],"host":null,"env_model":null,"model":null,"launch_source":"unset","unreplayable_args":["--mcp-config"]}"#.into());
        assert!(resume_argv("claude", &s, false).is_err());
    }

    #[test]
    fn config_source_choice_builds_argv_without_changing_old_snapshot() {
        let mut s = slot(&[]);
        s.provider_started = Some(r#"{"keys":[],"host":null,"env_model":null,"model":null,"source":"/tmp/old/settings.json"}"#.into());
        let original = s.provider_started.clone();
        let default =
            resume_argv_with_source("claude", &s, false, &RestoreConfigSource::Default).unwrap();
        assert_eq!(
            &default[..7],
            [
                "/usr/bin/env",
                "-u",
                "CLAUDE_CONFIG_DIR",
                "CC_MOSS_SLOT_ID=s1",
                "CC_MOSS_SESSION_ID=0837a145-0000",
                "CC_MOSS_SESSION_NAME=api",
                "claude"
            ]
        );
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config with spaces ' quote");
        std::fs::create_dir(&path).unwrap();
        let chosen = RestoreConfigSource::Directory(path.to_string_lossy().into_owned());
        let explicit = resume_argv_with_source("claude", &s, false, &chosen).unwrap();
        assert_eq!(
            &explicit[..6],
            [
                "/usr/bin/env",
                &format!("CLAUDE_CONFIG_DIR={}", path.display()),
                "CC_MOSS_SLOT_ID=s1",
                "CC_MOSS_SESSION_ID=0837a145-0000",
                "CC_MOSS_SESSION_NAME=api",
                "claude"
            ]
        );
        assert_eq!(s.provider_started, original);
        assert!(resume_argv("claude", &s, false)
            .unwrap_err()
            .is::<ResumePreflightError>());
    }

    #[test]
    fn config_source_override_preserves_other_preflight_checks() {
        let mut s = slot(&[]);
        s.cwd = "relative".into();
        assert!(
            resume_argv_with_source("claude", &s, false, &RestoreConfigSource::Default).is_err()
        );
        s.cwd = "/work".into();
        s.name = Some("bad\nname".into());
        assert!(
            resume_argv_with_source("claude", &s, false, &RestoreConfigSource::Default).is_err()
        );
        s.name = None;
        assert!(
            resume_argv_with_source("claude", &s, true, &RestoreConfigSource::Default).is_err()
        );
    }

    #[test]
    fn restart_drops_model_when_settings_pick_one() {
        let s = slot(&[
            "--dangerously-skip-permissions",
            "--model",
            "opus",
            "--effort",
            "high",
        ]);
        // Without a model in the settings, the session keeps its own.
        assert_eq!(
            restart_argv("claude", &s),
            [
                "claude",
                "--resume",
                "0837a145-0000",
                "--name=api",
                "--dangerously-skip-permissions",
                "--model",
                "opus",
                "--effort",
                "high"
            ]
        );
    }

    #[test]
    fn restart_terminal_failure_signal_error_is_immediate() {
        let result = stop_and_wait(
            Duration::ZERO,
            || Err(std::io::Error::from_raw_os_error(libc::EPERM)),
            || panic!("signal failure must not start waiting"),
        );
        assert_eq!(result.unwrap_err().reason(), "signal-failed");
    }

    #[test]
    fn restart_terminal_failure_unknown_is_not_exit_or_timeout() {
        assert_eq!(
            stop_and_wait(Duration::ZERO, || Ok(()), || Liveness::Unknown)
                .unwrap_err()
                .reason(),
            "process-unknown"
        );
        assert_eq!(
            stop_and_wait(Duration::ZERO, || Ok(()), || Liveness::Alive)
                .unwrap_err()
                .reason(),
            "quit-timeout"
        );
        assert!(stop_and_wait(Duration::ZERO, || Ok(()), || Liveness::Dead).is_ok());
    }

    #[test]
    fn restart_terminal_failure_dead_pane_parser_and_topology_are_strict() {
        let before = PaneState::parse("%1|$2|@3|10|20|0\n", "%1", "server-start".into()).unwrap();
        let dead = PaneState::parse("%1|$2|@3|10||1\n", "%1", "server-start".into()).unwrap();
        assert!(before.same_topology(&dead));
        assert!(dead.dead && dead.root_pid.is_none());
        for changed in [
            "%9|$2|@3|10||1",
            "%1|$9|@3|10||1",
            "%1|$2|@9|10||1",
            "%1|$2|@3|99||1",
        ] {
            let now = PaneState::parse(
                changed,
                changed.split('|').next().unwrap(),
                "server-start".into(),
            )
            .unwrap();
            assert!(!before.same_topology(&now));
        }
        let reused = PaneState::parse("%1|$2|@3|10||1", "%1", "new-server-start".into()).unwrap();
        assert!(!before.same_topology(&reused));
        for invalid in [
            "%1|$2|@3|10||0",
            "%1|$2|@3|0||1",
            "%1|bad|@3|10||1",
            "%1|$2|@3|10||1|extra",
            "%1|$2|@3|10||1\n%1|$2|@3|10||1",
        ] {
            assert!(PaneState::parse(invalid, "%1", "start".into()).is_none());
        }
    }

    #[test]
    fn nested_restart_ancestor_guard_is_bounded_and_detects_cycles() {
        let mut parents = std::collections::HashMap::from([(3, 2), (2, 1)]);
        assert!(belongs_to_pane(3, 1, &parents));
        assert!(!belongs_to_pane(3, 99, &parents));
        parents.insert(1, 3);
        assert!(!belongs_to_pane(3, 99, &parents));
        let parents = (1..=18).map(|pid| (pid, pid + 1)).collect();
        assert!(belongs_to_pane(1, 17, &parents));
        assert!(!belongs_to_pane(1, 18, &parents));
    }

    #[test]
    fn nested_restart_shell_argv_is_not_a_script_or_unknown_wrapper() {
        for args in [
            vec!["bash", "--norc", "--noprofile"],
            vec!["/bin/zsh", "-i"],
            vec!["-bash"],
        ] {
            assert!(interactive_shell_argv(
                &args.into_iter().map(str::to_string).collect::<Vec<_>>()
            ));
        }
        for args in [
            vec!["bash", "-c", "cat"],
            vec!["bash", "script.sh"],
            vec!["python3"],
            vec!["zsh (kiro-cli-term)"],
        ] {
            assert!(!interactive_shell_argv(
                &args.into_iter().map(str::to_string).collect::<Vec<_>>()
            ));
        }
    }

    #[test]
    fn nested_restart_foreground_and_tty_guard() {
        let shell = TerminalProcess {
            pid: 2,
            parent: 1,
            group: 2,
            foreground: 3,
            tty: "pts/1".into(),
        };
        let pane = TerminalProcess {
            pid: 1,
            parent: 0,
            group: 1,
            foreground: 3,
            tty: "pts/1".into(),
        };
        let mut claude = TerminalProcess {
            pid: 3,
            parent: 2,
            group: 3,
            foreground: 3,
            tty: "pts/1".into(),
        };
        assert!(same_foreground_terminal(&claude, &shell, &pane));
        claude.foreground = 4;
        assert!(!same_foreground_terminal(&claude, &shell, &pane));
        claude.foreground = 3;
        claude.tty = "pts/2".into();
        assert!(!same_foreground_terminal(&claude, &shell, &pane));
    }

    #[test]
    fn nested_restart_shell_identity_change_is_rejected() {
        let pid = std::process::id();
        let process = TerminalProcess {
            pid,
            parent: 1,
            group: 1,
            foreground: 1,
            tty: "pts/1".into(),
        };
        let target = ShellTarget {
            process: process.clone(),
            start: "wrong-start".into(),
            pane: process,
            pane_start: "wrong-start".into(),
        };
        assert!(!target.same_process());
        assert!(!target.ready());
    }

    #[test]
    fn rebuild_identity_rejects_missing_and_unknown_fields() {
        assert!(RebuildIdentity::from_json("{}").is_none());
        assert!(RebuildIdentity::from_json(r#"{"slot_id":"s","session_id":"id","claude_pid":1,"claude_start":"start","tmux_socket":"/s","pane_id":"%1","pane_pid":2,"pane_start":"start","extra":true}"#).is_none());
    }

    #[test]
    fn provider_model_opusplan_is_not_replaced_by_observed_model() {
        let mut s = slot(&["--model", "opusplan"]);
        s.provider_started =
            Some(r#"{"keys":[],"source":"/nonexistent/channel/settings.json","launch_source":{"explicit":"/nonexistent/channel"}}"#.into());
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(
            file.path(),
            r#"{"type":"assistant","message":{"model":"sonnet"}}"#,
        )
        .unwrap();
        s.transcript_path = Some(file.path().to_string_lossy().into_owned());
        assert!(!resume_argv("claude", &s, false)
            .unwrap()
            .iter()
            .any(|arg| arg == "--model"));
    }

    #[test]
    fn provider_model_ignores_arguments_of_a_process_the_session_no_longer_runs() {
        // A process whose own arguments would make the plan refuse.
        let mut child = std::process::Command::new("/bin/sh")
            .args(["-c", "sleep 30; :", "--settings"])
            .spawn()
            .unwrap();
        let dir = tempfile::tempdir().unwrap();
        let settings = dir.path().join("settings.json");
        std::fs::write(&settings, "{}").unwrap();
        let mut s = slot(&[]);
        s.cwd = dir.path().to_string_lossy().into_owned();
        s.provider_started = Some(
            serde_json::json!({"keys": [], "source": settings, "launch_source": "unset"})
                .to_string(),
        );
        s.pid = Some(child.id());
        // Its pid now belongs to another process: the session's has ended.
        s.pid_start = Some("Thu Jan  1 00:00:00 1970".into());
        let reused = super::super::provider::model_plan(&s);
        s.pid_start = moss_core::proc::start_time(child.id());
        let own = super::super::provider::model_plan(&s);
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(reused.is_ok(), "{reused:?}");
        assert!(own.is_err(), "the session's own --settings still refuses");
    }

    #[test]
    fn provider_model_control_cwd_is_rejected() {
        let mut s = slot(&[]);
        s.cwd = "/nonexistent/work\nunsafe".into();
        s.provider_started =
            Some(r#"{"keys":[],"source":"/nonexistent/channel/settings.json","launch_source":{"explicit":"/nonexistent/channel"}}"#.into());
        assert!(super::super::provider::model_plan(&s).is_err());
    }

    #[test]
    fn restart_types_only_into_a_shell() {
        for shell in [
            "zsh",
            "-zsh",
            "/bin/bash",
            "fish",
            "/usr/local/bin/nu",
            "sh",
        ] {
            assert!(is_shell(shell), "{shell}");
        }
        for other in ["node", "python3", "claude", "tmux", "vim", ""] {
            assert!(!is_shell(other), "{other}");
        }
    }

    #[test]
    fn restart_refuses_a_control_character() {
        let mut s = slot(&[]);
        assert!(!has_control(&restart_argv("claude", &s)));
        s.name = Some("api\u{1b}[2J".into());
        assert!(has_control(&restart_argv("claude", &s)));
    }

    #[test]
    fn restart_types_a_line_a_shell_reads_back() {
        assert_eq!(shell_word("--name=api"), "--name=api");
        assert_eq!(shell_word("my notes"), "'my notes'");
        assert_eq!(shell_word("it's"), r"'it'\''s'");
        assert_eq!(shell_word(""), "''");
        assert_eq!(shell_word("a;rm -rf"), "'a;rm -rf'");
    }

    #[test]
    fn agy_resume_argv_restores_last_transcript_model_without_effort_conflict() {
        let tmp = tempfile::tempdir().unwrap();
        let transcript = tmp.path().join("transcript.jsonl");
        std::fs::write(
            &transcript,
            concat!(
                "{\"type\":\"PLANNER_RESPONSE\",\"model\":\"gemini-4-neon-xhigh\"}\n",
                "{\"type\":\"PLANNER_RESPONSE\",\"model\":\"gemini-4-neon-high\"}\n",
            ),
        )
        .unwrap();

        let mut s = slot(&[
            "--dangerously-skip-permissions",
            "--model",
            "gemini-4-neon-xhigh",
            "--effort",
            "xhigh",
            "--mode",
            "auto",
        ]);
        s.agent = "agy".into();
        s.session_id = "conv-unique-test-no-home-match".into();
        s.transcript_path = Some(transcript.to_string_lossy().into_owned());

        let cfg = moss_core::config::Config::default();
        let argv = agy_resume_argv("agy", &s, &cfg).unwrap();
        assert!(argv.contains(&"--conversation".to_string()), "{argv:?}");
        assert!(argv.contains(&"--mode".to_string()), "{argv:?}");
        assert!(
            !argv.contains(&"--effort".to_string()),
            "stale --effort must be stripped to prevent conflict with transcript --model: {argv:?}"
        );
        let model_pos = argv
            .iter()
            .position(|a| a == "--model")
            .expect("must pass --model from transcript");
        assert_eq!(
            argv.get(model_pos + 1).map(String::as_str),
            Some("gemini-4-neon-high")
        );
        assert_eq!(
            argv.iter().filter(|a| a.as_str() == "--model").count(),
            1,
            "must not duplicate --model: {argv:?}"
        );

        // When no transcript exists yet, preserve `--effort` from launch_args.
        let mut fresh = slot(&["--effort", "medium", "--mode", "auto"]);
        fresh.agent = "agy".into();
        fresh.session_id = "conv-fresh-no-transcript".into();
        fresh.transcript_path = None;
        let fresh_argv = agy_resume_argv("agy", &fresh, &cfg).unwrap();
        let eff_pos = fresh_argv
            .iter()
            .position(|a| a == "--effort")
            .expect("must preserve --effort when no transcript exists");
        assert_eq!(
            fresh_argv.get(eff_pos + 1).map(String::as_str),
            Some("medium")
        );
    }

    #[test]
    fn agy_resume_argv_strips_ssh_vars_before_env_assignments() {
        let mut s = slot(&[]);
        s.agent = "agy".into();
        s.session_id = "conv-ssh-strip-test".into();
        s.transcript_path = None;
        let cfg = moss_core::config::Config::default();
        let mut argv = agy_resume_argv("agy", &s, &cfg).unwrap();
        assert_eq!(
            &argv[..7],
            [
                "env",
                "-u",
                "SSH_CONNECTION",
                "-u",
                "SSH_CLIENT",
                "-u",
                "SSH_TTY"
            ]
        );
        let idx = env_assignment_index(&argv);
        assert_eq!(idx, 7);
        argv.insert(idx, "HOME=/tmp/test-home".into());
        assert_eq!(argv[7], "HOME=/tmp/test-home");
        // Verify single `-u` and zero `-u` argv layouts too.
        assert_eq!(env_assignment_index(&["env".into(), "claude".into()]), 1);
        assert_eq!(
            env_assignment_index(&[
                "env".into(),
                "-u".into(),
                "CLAUDE_CONFIG_DIR".into(),
                "claude".into()
            ]),
            3
        );
    }

    #[test]
    fn agy_resume_argv_respects_restore_bypass_policy() {
        use moss_core::config::{BypassPolicy, Config, PermissionMode, RestoreConfig};

        let mut s = slot(&["--dangerously-skip-permissions", "--mode", "auto"]);
        s.agent = "agy".into();
        s.session_id = "conv-bypass-policy-test".into();
        s.transcript_path = None;

        // Even with agy.permission_mode == Bypass, Strip and OnlyInSandbox(host) MUST NOT
        // keep or re-inject `--dangerously-skip-permissions`.
        let mut strip_cfg = Config::default();
        strip_cfg.agy.permission_mode = PermissionMode::Bypass;
        strip_cfg.restore.bypass_policy = BypassPolicy::Strip;
        let stripped = agy_resume_argv_with_sandbox("agy", &s, &strip_cfg, true).unwrap();
        assert!(
            !stripped
                .iter()
                .any(|a| a == "--dangerously-skip-permissions"),
            "Strip must never inject or keep bypass: {stripped:?}"
        );

        let mut sandbox_cfg = Config::default();
        sandbox_cfg.agy.permission_mode = PermissionMode::Bypass;
        sandbox_cfg.restore.bypass_policy = BypassPolicy::OnlyInSandbox;
        let on_host = agy_resume_argv_with_sandbox("agy", &s, &sandbox_cfg, false).unwrap();
        assert!(
            !on_host
                .iter()
                .any(|a| a == "--dangerously-skip-permissions"),
            "OnlyInSandbox on host must strip and never re-inject bypass: {on_host:?}"
        );
        let in_box = agy_resume_argv_with_sandbox("agy", &s, &sandbox_cfg, true).unwrap();
        assert!(
            in_box.iter().any(|a| a == "--dangerously-skip-permissions"),
            "OnlyInSandbox inside sandbox must keep bypass: {in_box:?}"
        );

        // Also test slot with empty launch_args so the fallback auto-inject branch is exercised.
        let mut bare = slot(&[]);
        bare.agent = "agy".into();
        bare.session_id = "conv-bypass-bare-test".into();
        let bare_host = agy_resume_argv_with_sandbox("agy", &bare, &sandbox_cfg, false).unwrap();
        assert!(
            !bare_host
                .iter()
                .any(|a| a == "--dangerously-skip-permissions"),
            "OnlyInSandbox on host must not auto-inject bypass for bare AGY slot: {bare_host:?}"
        );
        let bare_box = agy_resume_argv_with_sandbox("agy", &bare, &sandbox_cfg, true).unwrap();
        assert!(
            bare_box.iter().any(|a| a == "--dangerously-skip-permissions"),
            "OnlyInSandbox in sandbox may auto-inject bypass when agy.permission_mode=bypass: {bare_box:?}"
        );

        // drop_flags containing --dangerously-skip-permissions also prevents auto-injection.
        let mut drop_cfg = Config::default();
        drop_cfg.agy.permission_mode = PermissionMode::Bypass;
        drop_cfg.restore.drop_flags = vec!["--dangerously-skip-permissions".into()];
        let dropped = agy_resume_argv_with_sandbox("agy", &bare, &drop_cfg, true).unwrap();
        assert!(
            !dropped
                .iter()
                .any(|a| a == "--dangerously-skip-permissions"),
            "drop_flags must block AGY auto-inject bypass: {dropped:?}"
        );

        // Claude resume_argv_with_policy enforces bypass_policy on host vs sandbox.
        let mut c = slot(&[
            "--dangerously-skip-permissions",
            "--permission-mode",
            "bypassPermissions",
            "--effort",
            "high",
        ]);
        c.provider_started = Some(r#"{"keys":[],"launch_source":"unset"}"#.into());
        let policy = RestoreConfig {
            bypass_policy: BypassPolicy::OnlyInSandbox,
            ..RestoreConfig::default()
        };
        let c_host = resume_argv_with_policy("claude", &c, false, &policy, false).unwrap();
        assert!(
            !c_host
                .iter()
                .any(|a| a == "--dangerously-skip-permissions" || a == "bypassPermissions"),
            "claude host must strip bypass: {c_host:?}"
        );
        assert!(c_host.iter().any(|a| a == "--effort"), "{c_host:?}");
        let c_box = resume_argv_with_policy("claude", &c, false, &policy, true).unwrap();
        assert!(
            c_box.iter().any(|a| a == "--dangerously-skip-permissions"),
            "claude sandbox must keep bypass: {c_box:?}"
        );
    }

    #[test]
    fn dual_agent_resume_argv_injects_slot_env_in_bsd_order() {
        let cfg = moss_core::config::Config::default();

        // 1. Claude resume argv puts all three CC_MOSS_* assignments after `-u` and before binary.
        let mut c = slot(&[]);
        c.slot_id = "01JABCDEFGHJKMNPQRSTVWXYZ1".into();
        c.session_id = "11111111-1111-4111-8111-111111111111".into();
        c.name = Some("worker-claude".into());
        let c_argv =
            resume_argv_with_source("claude", &c, false, &RestoreConfigSource::Default).unwrap();
        let c_env_start = env_assignment_index(&c_argv);
        let c_bin_pos = c_argv.iter().position(|a| a == "claude").unwrap();
        assert!(c_env_start < c_bin_pos, "{c_argv:?}");
        let c_env_slice = &c_argv[c_env_start..c_bin_pos];
        assert!(c_env_slice.contains(&"CC_MOSS_SLOT_ID=01JABCDEFGHJKMNPQRSTVWXYZ1".to_string()));
        assert!(c_env_slice
            .contains(&"CC_MOSS_SESSION_ID=11111111-1111-4111-8111-111111111111".to_string()));
        assert!(c_env_slice.contains(&"CC_MOSS_SESSION_NAME=worker-claude".to_string()));

        // 2. AGY resume argv puts all three CC_MOSS_* assignments after `-u` SSH strips and before binary.
        let mut a = slot(&[]);
        a.agent = "agy".into();
        a.slot_id = "01JABCDEFGHJKMNPQRSTVWXYZ2".into();
        a.session_id = "22222222-2222-4222-8222-222222222222".into();
        a.name = Some("worker-agy".into());
        a.transcript_path = None;
        let a_argv = agy_resume_argv("agy", &a, &cfg).unwrap();
        let a_env_start = env_assignment_index(&a_argv);
        let a_bin_pos = a_argv.iter().position(|a| a == "agy").unwrap();
        assert_eq!(a_env_start, 7);
        assert!(a_env_start < a_bin_pos, "{a_argv:?}");
        let a_env_slice = &a_argv[a_env_start..a_bin_pos];
        assert!(a_env_slice.contains(&"CC_MOSS_SLOT_ID=01JABCDEFGHJKMNPQRSTVWXYZ2".to_string()));
        assert!(a_env_slice
            .contains(&"CC_MOSS_SESSION_ID=22222222-2222-4222-8222-222222222222".to_string()));
        assert!(a_env_slice.contains(&"CC_MOSS_SESSION_NAME=worker-agy".to_string()));

        // 3. Control characters in slot_id or name are rejected fail-closed on both engines.
        let mut bad_c = c.clone();
        bad_c.slot_id = "bad\nid".into();
        assert!(
            resume_argv_with_source("claude", &bad_c, false, &RestoreConfigSource::Default)
                .is_err()
        );
        let mut bad_a = a.clone();
        bad_a.slot_id = "bad\x1bid".into();
        assert!(agy_resume_argv("agy", &bad_a, &cfg).is_err());
        let mut bad_a_name = a.clone();
        bad_a_name.name = Some("bad\nname".into());
        assert!(agy_resume_argv("agy", &bad_a_name, &cfg).is_err());

        // 4. Unnamed slots explicitly unset `CC_MOSS_SESSION_NAME` inside the leading `-u`
        //    option block (before any `KEY=VALUE` assignment, per BSD `env` rules).
        for unnamed in [None, Some(String::new())] {
            let mut c_un = c.clone();
            c_un.name = unnamed.clone();
            let c_def =
                resume_argv_with_source("claude", &c_un, false, &RestoreConfigSource::Default)
                    .unwrap();
            let c_def_idx = env_assignment_index(&c_def);
            assert_eq!(
                &c_def[..c_def_idx],
                [
                    "/usr/bin/env",
                    "-u",
                    "CLAUDE_CONFIG_DIR",
                    "-u",
                    "CC_MOSS_SESSION_NAME"
                ]
            );
            assert!(!c_def
                .iter()
                .any(|arg| arg.starts_with("CC_MOSS_SESSION_NAME=")));

            let dir = tempfile::tempdir().unwrap();
            let explicit_src =
                RestoreConfigSource::Directory(dir.path().to_string_lossy().into_owned());
            let c_exp = resume_argv_with_source("claude", &c_un, false, &explicit_src).unwrap();
            let c_exp_idx = env_assignment_index(&c_exp);
            assert_eq!(
                &c_exp[..c_exp_idx],
                ["/usr/bin/env", "-u", "CC_MOSS_SESSION_NAME"]
            );
            assert_eq!(
                c_exp[c_exp_idx],
                format!("CLAUDE_CONFIG_DIR={}", dir.path().display())
            );
            assert!(!c_exp
                .iter()
                .any(|arg| arg.starts_with("CC_MOSS_SESSION_NAME=")));

            let mut a_un = a.clone();
            a_un.name = unnamed;
            let a_un_argv = agy_resume_argv("agy", &a_un, &cfg).unwrap();
            let a_un_idx = env_assignment_index(&a_un_argv);
            assert_eq!(
                &a_un_argv[..a_un_idx],
                [
                    "env",
                    "-u",
                    "SSH_CONNECTION",
                    "-u",
                    "SSH_CLIENT",
                    "-u",
                    "SSH_TTY",
                    "-u",
                    "CC_MOSS_SESSION_NAME",
                ]
            );
            assert!(!a_un_argv
                .iter()
                .any(|arg| arg.starts_with("CC_MOSS_SESSION_NAME=")));
        }
    }

    #[test]
    fn wait_for_shell_ready_handles_precmd_flicker_and_distinct_errors() {
        // 1. Consecutive stabilization tolerates a transient precmd dip (`true -> false -> true -> true`).
        let mut samples = [true, false, true, true].into_iter();
        let mut calls = 0usize;
        assert_eq!(
            wait_for_shell_ready(
                || true,
                || true,
                || {
                    calls += 1;
                    samples.next().unwrap_or(true)
                },
                Duration::from_secs(1),
                Duration::ZERO,
                2,
                Duration::ZERO,
            ),
            Ok(())
        );
        assert_eq!(calls, 4);

        // 2. Post-recheck retry recovers when prompt hook briefly grabs foreground.
        let mut busy_samples = [false, false, true].into_iter();
        assert_eq!(
            wait_for_shell_ready(
                || true,
                || true,
                || busy_samples.next().unwrap_or(true),
                Duration::from_secs(1),
                Duration::ZERO,
                1,
                Duration::ZERO,
            ),
            Ok(())
        );

        // 3. Distinct errors for pane change, shell process change, and timeout.
        assert_eq!(
            wait_for_shell_ready(
                || false,
                || true,
                || true,
                Duration::from_secs(1),
                Duration::ZERO,
                1,
                Duration::ZERO,
            ),
            Err(ShellReadyError::PaneChanged)
        );
        assert_eq!(
            wait_for_shell_ready(
                || true,
                || false,
                || true,
                Duration::from_secs(1),
                Duration::ZERO,
                1,
                Duration::ZERO,
            ),
            Err(ShellReadyError::ProcessChanged)
        );
        assert_eq!(
            wait_for_shell_ready(
                || true,
                || true,
                || false,
                Duration::from_millis(5),
                Duration::from_millis(1),
                1,
                Duration::ZERO,
            ),
            Err(ShellReadyError::Timeout)
        );
    }

    #[test]
    fn stopped_rebuild_verdict_allows_orphaned_pty_holder_after_grace_but_rejects_replacement() {
        // 1. tmux already marked pane dead & root dead -> immediately Ready.
        assert_eq!(
            evaluate_stopped_rebuild(true, None, 4242, Liveness::Dead, false),
            StoppedRebuildVerdict::Ready
        );
        assert_eq!(
            evaluate_stopped_rebuild(true, Some(4242), 4242, Liveness::Dead, false),
            StoppedRebuildVerdict::Ready
        );

        // 2. Root dead, same root_pid still recorded, tmux not dead yet (e.g. MCP child holds PTY):
        //    Waits during grace, then proceeds Ready once grace elapses so `respawn-pane -k` cleans up.
        assert_eq!(
            evaluate_stopped_rebuild(false, Some(4242), 4242, Liveness::Dead, false),
            StoppedRebuildVerdict::Wait
        );
        assert_eq!(
            evaluate_stopped_rebuild(false, Some(4242), 4242, Liveness::Dead, true),
            StoppedRebuildVerdict::Ready
        );

        // 3. Another controller replaced the pane with a new root PID -> MUST Abort even after grace!
        assert_eq!(
            evaluate_stopped_rebuild(false, Some(9999), 4242, Liveness::Dead, true),
            StoppedRebuildVerdict::Abort
        );
        assert_eq!(
            evaluate_stopped_rebuild(true, Some(9999), 4242, Liveness::Dead, true),
            StoppedRebuildVerdict::Abort
        );

        // 4. Unknown liveness -> Abort.
        assert_eq!(
            evaluate_stopped_rebuild(false, Some(4242), 4242, Liveness::Unknown, true),
            StoppedRebuildVerdict::Abort
        );
    }
}
