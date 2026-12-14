//! Owner & Moss CLI handlers for enriched feedback summary (`moss feedback summary`)
//! and targeted Slack emoji reactions (`moss react`).
//!
//! Security invariants:
//! - `run_feedback_summary`: refuses `moss-worker` and `moss-subtask` (`CC_MOSS_ROLE`
//!   and unforgeable `cwd` checks); allows Owner CLI and main Moss (`CC_MOSS_ROLE=moss`).
//! - `run_react`: refuses `moss-subtask`; allows Owner CLI, main Moss, and Plane B
//!   channel workers ONLY for their own bound `CC_MOSS_WORKER_CHANNEL`.
//! - Validates Slack `channel` (`C`/`G`/`D`), `ts` (`<digits>.<digits>`), and `emoji`
//!   (optional matching `:...:` wrapper stripped, `[a-z0-9_+-]` max 48 chars).
//! - Verifies target channel authorization against `config.toml`, `active-slack-target.json`,
//!   `slack-status.json` / Owner DM before invoking Slack Web API.
//! - Redacts any credential material from errors and records every call in `audit.jsonl`.

use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use moss_core::brain::CallerScope;
use moss_core::config::Config;
use moss_core::daemon::Paths;
use moss_core::moss;
use moss_core::moss::act::{append_audit, audit_path};
use moss_core::moss::feedback::{summarize_feedback, FeedbackSummary};
use moss_core::moss::orchestrator::{self, SUBTASK_ROLE};
use moss_core::moss::progress;
use moss_core::slack::api::{HttpSlackApi, SlackApi};
use moss_core::slack::{self, keychain, redact_text, routing};
use moss_core::slot::{now_ms, rfc3339};
use serde::Deserialize;
use serde_json::json;

use super::brain::{detect_worker_scope_from_cwd, effective_state_dir};
use super::daemon;
use super::moss::is_worker_context_for;
use super::moss_worker::{self, BRAIN_SCOPE_ENV, WORKER_CHANNEL_ENV, WORKER_ROLE};

/// Maximum normalized Slack emoji shortcode length (`[a-z0-9_+-]`).
const MAX_EMOJI_LEN: usize = 48;
/// Maximum Slack message timestamp string length (`<secs>.<micros>`).
const MAX_TS_LEN: usize = 32;
/// Daemon-owned Owner DM thread pointer filename (`<state>/daemon/slack-owner-dm-thread.json`).
const OWNER_DM_THREAD_FILE: &str = "slack-owner-dm-thread.json";
const OWNER_DM_THREAD_SCHEMA: u32 = 1;
const OWNER_DM_THREAD_MAX_BYTES: u64 = 4096;

#[derive(Debug, Deserialize)]
struct OwnerDmThreadRecord {
    schema: u32,
    channel_id: String,
}

fn active_state_dir() -> PathBuf {
    let state = effective_state_dir();
    let daemon_state = daemon::state();
    if let Ok(cwd) = std::env::current_dir() {
        if detect_worker_scope_from_cwd(&state, &cwd).is_none()
            && daemon_state != state
            && detect_worker_scope_from_cwd(&daemon_state, &cwd).is_some()
        {
            return daemon_state;
        }
    }
    state
}

fn effective_config_path() -> PathBuf {
    if let Some(p) = std::env::var_os("CC_MOSS_CONFIG").filter(|v| !v.is_empty()) {
        return PathBuf::from(p);
    }
    daemon::pinned_config().unwrap_or_else(moss_core::config::config_path)
}

/// Validate a Slack channel/group/DM ID (`C`/`G`/`D` prefix, >= 9 alphanumeric chars).
pub(crate) fn validate_react_channel(raw: &str) -> Result<String> {
    if raw.chars().any(|c| c.is_control()) {
        bail!("invalid Slack channel: contains control characters");
    }
    let trimmed = raw.trim_matches(' ');
    routing::validate_channel_id(trimmed)
        .map_err(|e| anyhow::anyhow!("invalid Slack channel `{trimmed}`: {e}"))?;
    Ok(trimmed.to_string())
}

/// Validate a Slack message timestamp strictly in `<digits>.<digits>` form.
pub(crate) fn validate_message_ts(raw: &str) -> Result<String> {
    if raw.chars().any(|c| c.is_control()) {
        bail!("invalid Slack message ts: contains control characters");
    }
    let trimmed = raw.trim_matches(' ');
    if trimmed.is_empty() || trimmed.len() > MAX_TS_LEN {
        bail!("invalid Slack message ts `{trimmed}`: expected <digits>.<digits>");
    }
    if trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
        bail!("invalid Slack message ts `{trimmed}`: contains whitespace or control characters");
    }
    let Some((secs, micros)) = trimmed.split_once('.') else {
        bail!("invalid Slack message ts `{trimmed}`: expected <digits>.<digits>");
    };
    if secs.is_empty()
        || micros.is_empty()
        || !secs.bytes().all(|b| b.is_ascii_digit())
        || !micros.bytes().all(|b| b.is_ascii_digit())
    {
        bail!("invalid Slack message ts `{trimmed}`: expected <digits>.<digits>");
    }
    Ok(trimmed.to_string())
}

/// Normalize and validate a Slack emoji shortcode: strips a matching surrounding `:...:`
/// pair and enforces `[a-z0-9_+-]` with length `1..=48`.
pub(crate) fn validate_and_normalize_emoji(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    let stripped = trimmed
        .strip_prefix(':')
        .and_then(|s| s.strip_suffix(':'))
        .unwrap_or(trimmed);
    if stripped.is_empty() || stripped.len() > MAX_EMOJI_LEN {
        bail!("invalid emoji `{raw}`: expected 1..={MAX_EMOJI_LEN} chars matching [a-z0-9_+-]");
    }
    if !stripped
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'+' | b'-'))
    {
        bail!(
            "invalid emoji `{raw}`: only lowercase letters, digits, '_', '+', and '-' are allowed"
        );
    }
    Ok(stripped.to_string())
}

fn enforce_feedback_summary_caller_with(
    role_env: Option<&str>,
    is_worker: bool,
    is_subtask: bool,
) -> Result<()> {
    let role = role_env.map(str::trim).filter(|s| !s.is_empty());
    if is_subtask || role == Some(SUBTASK_ROLE) {
        bail!(tr!(
            format!("Read-only subtasks (`{SUBTASK_ROLE}`) cannot run `moss feedback summary`."),
            format!("只读子任务（`{SUBTASK_ROLE}`）不能执行 `moss feedback summary`。")
        ));
    }
    if is_worker || role == Some(WORKER_ROLE) {
        bail!(tr!(
            "Channel workers cannot read Owner DM feedback summary.",
            "频道工作进程无权读取主人私聊反馈汇总。"
        ));
    }
    if let Some(other) = role {
        if other != moss::ROLE {
            bail!(tr!(
                format!("Unsupported caller role `{other}` for `moss feedback summary`."),
                format!("不支持的调用角色 `{other}` 执行 `moss feedback summary`。")
            ));
        }
    }
    Ok(())
}

fn enforce_react_caller_with(
    channel: &str,
    role_env: Option<&str>,
    is_worker: bool,
    worker_bound_channel: Option<&str>,
    is_subtask: bool,
) -> Result<&'static str> {
    let role = role_env.map(str::trim).filter(|s| !s.is_empty());
    if is_subtask || role == Some(SUBTASK_ROLE) {
        bail!(tr!(
            format!("Read-only subtasks (`{SUBTASK_ROLE}`) cannot run `moss react`."),
            format!("只读子任务（`{SUBTASK_ROLE}`）不能执行 `moss react`。")
        ));
    }
    if is_worker || role == Some(WORKER_ROLE) {
        let Some(bound) = worker_bound_channel
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            bail!("Plane B worker has no verifiable bound Slack channel; refusing fail-closed");
        };
        if bound.starts_with('D') || routing::validate_channel_id(bound).is_err() {
            bail!("Plane B worker bound channel `{bound}` is invalid; refusing fail-closed");
        }
        if channel != bound {
            bail!(
                "Plane B channel worker is locked to `{bound}`; refusing reaction in `{channel}`"
            );
        }
        return Ok(WORKER_ROLE);
    }
    match role {
        None => Ok("owner"),
        Some(r) if r == moss::ROLE => Ok(moss::ROLE),
        Some(other) => bail!("unsupported caller role `{other}` for `moss react`"),
    }
}

fn detect_worker_bound_channel(state: &Path, cwd: &Path) -> Result<(bool, Option<String>)> {
    let cwd_cid = match detect_worker_scope_from_cwd(state, cwd) {
        Some(CallerScope::Channel(cid)) => Some(cid),
        _ => None,
    };
    let env_worker_ch = std::env::var(WORKER_CHANNEL_ENV)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let env_scope_ch =
        std::env::var(BRAIN_SCOPE_ENV)
            .ok()
            .and_then(|raw| match CallerScope::parse(raw.trim()) {
                Ok(CallerScope::Channel(cid)) => Some(cid),
                _ => None,
            });
    let is_worker = moss_worker::is_worker_context()
        || is_worker_context_for(state)
        || moss::guard::is_worker_context()
        || cwd_cid.is_some()
        || env_worker_ch.is_some();
    if !is_worker {
        return Ok((false, None));
    }

    let mut canonical: Option<String> = None;
    for candidate in [cwd_cid, env_scope_ch, env_worker_ch].into_iter().flatten() {
        if let Some(ref existing) = canonical {
            if existing != &candidate {
                bail!(
                    "conflicting Plane B worker channel scopes (`{existing}` vs `{candidate}`); refusing fail-closed"
                );
            }
        } else {
            canonical = Some(candidate);
        }
    }
    Ok((true, canonical))
}

fn read_owner_dm_channel_id(state: &Path) -> Option<String> {
    let path = Paths::new(state).dir.join(OWNER_DM_THREAD_FILE);
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(&path)
        .ok()?;
    if !file.metadata().ok()?.file_type().is_file() {
        return None;
    }
    let mut buf = Vec::new();
    file.take(OWNER_DM_THREAD_MAX_BYTES + 1)
        .read_to_end(&mut buf)
        .ok()?;
    if buf.len() as u64 > OWNER_DM_THREAD_MAX_BYTES {
        return None;
    }
    let rec: OwnerDmThreadRecord = serde_json::from_slice(&buf).ok()?;
    if rec.schema != OWNER_DM_THREAD_SCHEMA || !rec.channel_id.starts_with('D') {
        return None;
    }
    routing::validate_channel_id(&rec.channel_id).ok()?;
    Some(rec.channel_id)
}

fn is_channel_authorized_locally(
    state: &Path,
    cfg: &Config,
    channel: &str,
    worker_bound_channel: Option<&str>,
) -> bool {
    if let Some(bound) = worker_bound_channel {
        if channel != bound || channel.starts_with('D') {
            return false;
        }
        if cfg.slack.allowed_channel_ids.iter().any(|c| c == channel)
            || cfg.slack.home_channel_id.as_deref() == Some(channel)
        {
            return true;
        }
        if let Ok(worker_home) = moss::home::worker_home_dir(state, bound) {
            if progress::read_active_target(&worker_home).is_some_and(|t| t.channel_id == channel) {
                return true;
            }
        }
        return false;
    }

    let moss_home = moss::home_dir(state);
    if progress::read_active_target(&moss_home).is_some_and(|t| t.channel_id == channel) {
        return true;
    }
    if cfg.slack.alert_target.as_deref() == Some(channel) {
        return true;
    }
    if channel.starts_with('D') {
        return read_owner_dm_channel_id(state).as_deref() == Some(channel);
    }
    cfg.slack.allowed_channel_ids.iter().any(|c| c == channel)
        || cfg.slack.home_channel_id.as_deref() == Some(channel)
}

fn verify_channel_authorized(
    state: &Path,
    cfg: &Config,
    api: &dyn SlackApi,
    bot_token: &str,
    channel: &str,
    worker_bound_channel: Option<&str>,
) -> Result<()> {
    if is_channel_authorized_locally(state, cfg, channel, worker_bound_channel) {
        return Ok(());
    }
    if channel.starts_with('D') && worker_bound_channel.is_none() {
        let owner_user_id = cfg
            .slack
            .owner_user_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| {
                slack::read_status(state)
                    .and_then(|s| s.owner_user_id)
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
            });
        if let Some(owner_uid) = owner_user_id {
            match api.conversations_open(bot_token, &owner_uid) {
                Ok(resp) if resp.channel_id == channel => return Ok(()),
                Ok(_) => {
                    bail!(
                        "DM channel `{channel}` does not match Owner DM; refusing unauthorized reaction"
                    );
                }
                Err(e) => {
                    bail!(
                        "failed verifying Owner DM channel `{channel}`: {}",
                        redact_text(&e.to_string())
                    );
                }
            }
        }
    }
    bail!("channel `{channel}` is not authorized in config.toml, active Slack target, or Owner DM");
}

fn load_slack_bot_token() -> Result<String> {
    if let Some(tok) = std::env::var("CC_MOSS_SLACK_BOT_TOKEN")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
    {
        return Ok(tok);
    }
    let store = keychain::default_store();
    let tokens = keychain::load_tokens(&*store).map_err(|e| {
        anyhow::anyhow!(
            "cannot load Slack bot token: {}",
            redact_text(&e.to_string())
        )
    })?;
    Ok(tokens.bot_token)
}

fn format_feedback_summary_human(summary: &FeedbackSummary) -> String {
    if summary.total == 0 {
        return tr!(
            format!(
                "No Owner DM feedback recorded in the last {} day(s).",
                summary.window_days
            ),
            format!("最近 {} 天暂无主人私聊反馈记录。", summary.window_days)
        );
    }
    let rate = summary
        .up_rate_pct
        .map(|p| format!("{p:.1}%"))
        .unwrap_or_else(|| "-".to_string());
    let mut lines = vec![tr!(
        format!(
            "Feedback (last {}d): {} total — {} up, {} down ({} positive)",
            summary.window_days, summary.total, summary.up, summary.down, rate
        ),
        format!(
            "反馈汇总（最近 {} 天）：共 {} 条 — 👍 {} · 👎 {}（好评率 {}）",
            summary.window_days, summary.total, summary.up, summary.down, rate
        )
    )];
    if summary.avg_up_chars.is_some() || summary.avg_down_chars.is_some() {
        let up_avg = summary
            .avg_up_chars
            .map(|n| n.to_string())
            .unwrap_or_else(|| "-".to_string());
        let down_avg = summary
            .avg_down_chars
            .map(|n| n.to_string())
            .unwrap_or_else(|| "-".to_string());
        lines.push(tr!(
            format!("Avg reply length: up {up_avg} chars, down {down_avg} chars"),
            format!("平均回复长度：好评 {up_avg} 字 · 差评 {down_avg} 字")
        ));
    }
    if !summary.reason_counts.is_empty() {
        let reasons = summary
            .reason_counts
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join(", ");
        lines.push(tr!(
            format!("Down reasons: {reasons}"),
            format!("差评原因：{reasons}")
        ));
    }
    if !summary.recent_down_samples.is_empty() {
        lines.push(tr!(
            "Recent down samples:".to_string(),
            "最近差评样本：".to_string()
        ));
        for sample in &summary.recent_down_samples {
            let reason = sample
                .reason_tag
                .as_deref()
                .map(|r| format!(" [{r}]"))
                .unwrap_or_default();
            let chars = sample
                .reply_chars
                .map(|c| format!(" ({c} chars)"))
                .unwrap_or_default();
            let preview = sample
                .reply_preview
                .as_deref()
                .map(|p| format!(" — {p}"))
                .unwrap_or_default();
            lines.push(format!(
                "  • {} {}{reason}{chars}{preview}",
                sample.at, sample.msg_id
            ));
        }
    }
    lines.join("\n")
}

/// Print a time-windowed summary of `<moss_home>/feedback-log.jsonl`.
///
/// Refuses Plane B channel workers (`moss-worker`) and read-only subtasks (`moss-subtask`);
/// allows Owner CLI and main Moss (`CC_MOSS_ROLE=moss`).
pub fn run_feedback_summary(since_days: u32, json: bool) -> Result<()> {
    let state = active_state_dir();
    let role_env = std::env::var(moss::ROLE_ENV).ok();
    let is_worker = moss_worker::is_worker_context()
        || is_worker_context_for(&state)
        || moss::guard::is_worker_context();
    let is_subtask = orchestrator::is_subtask_env();
    enforce_feedback_summary_caller_with(role_env.as_deref(), is_worker, is_subtask)?;

    let moss_home = moss::home_dir(&state);
    let summary = summarize_feedback(&moss_home, since_days, now_ms());
    if json {
        println!("{}", serde_json::to_string_pretty(&summary)?);
    } else {
        println!("{}", format_feedback_summary_human(&summary));
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn execute_react(
    state: &Path,
    cfg: &Config,
    api: &dyn SlackApi,
    bot_token: &str,
    channel: &str,
    ts: &str,
    emoji: &str,
    remove: bool,
    role_env: Option<&str>,
    is_worker: bool,
    worker_bound_channel: Option<&str>,
    is_subtask: bool,
) -> Result<(String, String, String, &'static str)> {
    let clean_channel = validate_react_channel(channel)?;
    let clean_ts = validate_message_ts(ts)?;
    let clean_emoji = validate_and_normalize_emoji(emoji)?;

    let caller = enforce_react_caller_with(
        &clean_channel,
        role_env,
        is_worker,
        worker_bound_channel,
        is_subtask,
    )?;

    verify_channel_authorized(
        state,
        cfg,
        api,
        bot_token,
        &clean_channel,
        if is_worker {
            worker_bound_channel
        } else {
            None
        },
    )?;

    let action = if remove {
        "slack_react_remove"
    } else {
        "slack_react_add"
    };
    let api_res = if remove {
        api.reactions_remove(bot_token, &clean_channel, &clean_ts, &clean_emoji)
    } else {
        api.reactions_add(bot_token, &clean_channel, &clean_ts, &clean_emoji)
    };

    let now_iso = rfc3339(now_ms());
    match api_res {
        Ok(()) => {
            let audit_line = json!({
                "schema": 1,
                "at": now_iso,
                "by": caller,
                "action": action,
                "args": [&clean_channel, &clean_ts, &clean_emoji],
                "channel_id": &clean_channel,
                "ts": &clean_ts,
                "emoji": &clean_emoji,
                "outcome": "done",
                "message": if remove {
                    format!("removed :{clean_emoji}: from {clean_channel}/{clean_ts}")
                } else {
                    format!("added :{clean_emoji}: to {clean_channel}/{clean_ts}")
                },
            });
            let _ = append_audit(&audit_path(state), &audit_line.to_string());
            Ok((clean_channel, clean_ts, clean_emoji, caller))
        }
        Err(e) => {
            let safe_err = redact_text(&e.to_string());
            let audit_line = json!({
                "schema": 1,
                "at": now_iso,
                "by": caller,
                "action": action,
                "args": [&clean_channel, &clean_ts, &clean_emoji],
                "channel_id": &clean_channel,
                "ts": &clean_ts,
                "emoji": &clean_emoji,
                "outcome": "failed",
                "message": safe_err,
            });
            let _ = append_audit(&audit_path(state), &audit_line.to_string());
            bail!("Slack {action} failed: {safe_err}");
        }
    }
}

/// Add or remove a targeted Slack emoji reaction on a specific message (`channel`, `ts`).
///
/// Refuses read-only subtasks (`moss-subtask`); allows Owner CLI, main Moss, and Plane B
/// channel workers strictly for their own bound `CC_MOSS_WORKER_CHANNEL`.
pub fn run_react(channel: &str, ts: &str, emoji: &str, remove: bool, json: bool) -> Result<()> {
    let state = active_state_dir();
    let cfg_path = effective_config_path();
    let cfg = Config::load_from(&cfg_path).unwrap_or_default();
    let cwd = std::env::current_dir().context("determine current working directory")?;
    let (is_worker, worker_bound_channel) = detect_worker_bound_channel(&state, &cwd)?;
    let role_env = std::env::var(moss::ROLE_ENV).ok();
    let is_subtask = orchestrator::is_subtask_env();

    // Validate inputs and caller scope before touching Keychain.
    let _ = validate_react_channel(channel)?;
    let _ = validate_message_ts(ts)?;
    let _ = validate_and_normalize_emoji(emoji)?;
    let _ = enforce_react_caller_with(
        channel.trim(),
        role_env.as_deref(),
        is_worker,
        worker_bound_channel.as_deref(),
        is_subtask,
    )?;

    let bot_token = load_slack_bot_token()?;
    let api = HttpSlackApi::from_env();
    let (clean_channel, clean_ts, clean_emoji, _caller) = execute_react(
        &state,
        &cfg,
        &api,
        &bot_token,
        channel,
        ts,
        emoji,
        remove,
        role_env.as_deref(),
        is_worker,
        worker_bound_channel.as_deref(),
        is_subtask,
    )?;

    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "schema": 1,
                "ok": true,
                "action": if remove { "remove" } else { "add" },
                "channel": clean_channel,
                "ts": clean_ts,
                "emoji": clean_emoji,
            }))?
        );
    } else if remove {
        println!(
            "{}",
            tr!(
                format!("Removed :{clean_emoji}: from {clean_channel} ({clean_ts})."),
                format!("已从 {clean_channel}（{clean_ts}）移除 :{clean_emoji}:。")
            )
        );
    } else {
        println!(
            "{}",
            tr!(
                format!("Added :{clean_emoji}: to {clean_channel} ({clean_ts})."),
                format!("已向 {clean_channel}（{clean_ts}）添加 :{clean_emoji}:。")
            )
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use moss_core::moss::act::read_audit_entries;
    use moss_core::slack::api::{
        AuthTestResponse, ConnectionsOpenResponse, ConversationOpenResponse, PostMessageRequest,
        PostMessageResponse, SlackApiError, UpdateMessageRequest, UserInfoResponse,
    };

    use super::*;

    #[derive(Default)]
    struct MockReactApi {
        added: Mutex<Vec<(String, String, String)>>,
        removed: Mutex<Vec<(String, String, String)>>,
        owner_dm_channel: Option<String>,
    }

    impl SlackApi for MockReactApi {
        fn auth_test(&self, _bot_token: &str) -> Result<AuthTestResponse, SlackApiError> {
            unimplemented!()
        }
        fn apps_connections_open(
            &self,
            _app_token: &str,
        ) -> Result<ConnectionsOpenResponse, SlackApiError> {
            unimplemented!()
        }
        fn conversations_open(
            &self,
            _bot_token: &str,
            _user_id: &str,
        ) -> Result<ConversationOpenResponse, SlackApiError> {
            match &self.owner_dm_channel {
                Some(ch) => Ok(ConversationOpenResponse {
                    channel_id: ch.clone(),
                }),
                None => Err(SlackApiError::SlackErrorCode("user_not_found".into())),
            }
        }
        fn users_info(
            &self,
            _bot_token: &str,
            _user_id: &str,
        ) -> Result<UserInfoResponse, SlackApiError> {
            unimplemented!()
        }
        fn chat_post_message(
            &self,
            _bot_token: &str,
            _req: &PostMessageRequest,
        ) -> Result<PostMessageResponse, SlackApiError> {
            unimplemented!()
        }
        fn chat_update(
            &self,
            _bot_token: &str,
            _req: &UpdateMessageRequest,
        ) -> Result<(), SlackApiError> {
            unimplemented!()
        }
        fn views_open(
            &self,
            _bot_token: &str,
            _trigger_id: &str,
            _view: &serde_json::Value,
        ) -> Result<(), SlackApiError> {
            unimplemented!()
        }
        fn reactions_add(
            &self,
            _bot_token: &str,
            channel: &str,
            timestamp: &str,
            name: &str,
        ) -> Result<(), SlackApiError> {
            self.added.lock().unwrap().push((
                channel.to_string(),
                timestamp.to_string(),
                name.to_string(),
            ));
            Ok(())
        }
        fn reactions_remove(
            &self,
            _bot_token: &str,
            channel: &str,
            timestamp: &str,
            name: &str,
        ) -> Result<(), SlackApiError> {
            self.removed.lock().unwrap().push((
                channel.to_string(),
                timestamp.to_string(),
                name.to_string(),
            ));
            Ok(())
        }
    }

    #[test]
    fn validates_channel_ts_and_emoji_strictly() {
        // Channel validation: accepts C/G/D >= 9 alnum, rejects malformed/traversal.
        assert_eq!(
            validate_react_channel(" C0123456789 ").unwrap(),
            "C0123456789"
        );
        assert_eq!(
            validate_react_channel("G0987654321").unwrap(),
            "G0987654321"
        );
        assert_eq!(
            validate_react_channel("D0OWNERDM01").unwrap(),
            "D0OWNERDM01"
        );
        for bad in ["", "U0123456789", "C123", "../C01234567", "C0123456789\n"] {
            assert!(
                validate_react_channel(bad).is_err(),
                "expected channel `{bad}` to fail"
            );
        }

        // Message ts validation: strictly <digits>.<digits>.
        assert_eq!(
            validate_message_ts(" 1733000001.000100 ").unwrap(),
            "1733000001.000100"
        );
        for bad in [
            "",
            "1733000001",
            ".000100",
            "1733000001.",
            "1733000001.000.100",
            "1733000001.abc100",
            "1733000001.000100\n",
        ] {
            assert!(
                validate_message_ts(bad).is_err(),
                "expected ts `{bad}` to fail"
            );
        }

        // Emoji validation: strips matching :...:, enforces [a-z0-9_+-] <= 48 chars.
        assert_eq!(
            validate_and_normalize_emoji("thumbsup").unwrap(),
            "thumbsup"
        );
        assert_eq!(validate_and_normalize_emoji(":+1:").unwrap(), "+1");
        assert_eq!(
            validate_and_normalize_emoji(" :white_check_mark: ").unwrap(),
            "white_check_mark"
        );
        assert_eq!(
            validate_and_normalize_emoji(&"a".repeat(MAX_EMOJI_LEN)).unwrap(),
            "a".repeat(MAX_EMOJI_LEN)
        );
        for bad in [
            "",
            "::",
            ":unbalanced",
            "::double::",
            "ThumbsUp",
            "bad emoji",
            "bad/emoji",
            &"a".repeat(MAX_EMOJI_LEN + 1),
        ] {
            assert!(
                validate_and_normalize_emoji(bad).is_err(),
                "expected emoji `{bad}` to fail"
            );
        }
    }

    #[test]
    fn enforces_caller_boundaries_for_summary_and_react() {
        // Feedback summary: Owner CLI and main Moss allowed; worker & subtask refused.
        assert!(enforce_feedback_summary_caller_with(None, false, false).is_ok());
        assert!(enforce_feedback_summary_caller_with(Some("moss"), false, false).is_ok());
        assert!(enforce_feedback_summary_caller_with(Some("moss-worker"), true, false).is_err());
        assert!(enforce_feedback_summary_caller_with(None, true, false).is_err());
        assert!(enforce_feedback_summary_caller_with(Some("moss-subtask"), false, true).is_err());
        assert!(enforce_feedback_summary_caller_with(Some("unknown"), false, false).is_err());

        // React: subtask refused; worker allowed ONLY for its bound channel; Owner/Moss allowed.
        assert_eq!(
            enforce_react_caller_with("C0123456789", None, false, None, false).unwrap(),
            "owner"
        );
        assert_eq!(
            enforce_react_caller_with("D0OWNERDM01", Some("moss"), false, None, false).unwrap(),
            "moss"
        );
        assert_eq!(
            enforce_react_caller_with(
                "C0123456789",
                Some("moss-worker"),
                true,
                Some("C0123456789"),
                false,
            )
            .unwrap(),
            "moss-worker"
        );
        assert!(enforce_react_caller_with(
            "C0OTHER9999",
            Some("moss-worker"),
            true,
            Some("C0123456789"),
            false,
        )
        .is_err());
        assert!(enforce_react_caller_with(
            "D0OWNERDM01",
            Some("moss-worker"),
            true,
            Some("C0123456789"),
            false,
        )
        .is_err());
        assert!(
            enforce_react_caller_with("C0123456789", Some("moss-worker"), true, None, false,)
                .is_err()
        );
        assert!(
            enforce_react_caller_with("C0123456789", Some("moss-subtask"), false, None, true,)
                .is_err()
        );
    }

    #[test]
    fn execute_react_checks_authorization_calls_api_and_audits() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path();
        let mut cfg = Config::default();
        cfg.slack.owner_user_id = Some("U0OWNER1234".into());
        cfg.slack.allowed_channel_ids = vec!["C0123456789".into()];

        let api = MockReactApi {
            owner_dm_channel: Some("D0OWNERDM01".into()),
            ..Default::default()
        };

        let fake_bot_token = concat!("xox", "b-test-token-value");

        // 1. Authorized channel worker reaction succeeds and writes audit.
        execute_react(
            state,
            &cfg,
            &api,
            fake_bot_token,
            "C0123456789",
            "1733000001.000100",
            ":thumbsup:",
            false,
            Some("moss-worker"),
            true,
            Some("C0123456789"),
            false,
        )
        .unwrap();
        assert_eq!(
            api.added.lock().unwrap().as_slice(),
            &[(
                "C0123456789".to_string(),
                "1733000001.000100".to_string(),
                "thumbsup".to_string(),
            )]
        );

        // 2. Main Moss removing reaction in verified Owner DM succeeds.
        execute_react(
            state,
            &cfg,
            &api,
            fake_bot_token,
            "D0OWNERDM01",
            "1733000002.000200",
            "eyes",
            true,
            Some("moss"),
            false,
            None,
            false,
        )
        .unwrap();
        assert_eq!(
            api.removed.lock().unwrap().as_slice(),
            &[(
                "D0OWNERDM01".to_string(),
                "1733000002.000200".to_string(),
                "eyes".to_string(),
            )]
        );

        // 3. Unauthorized channel or foreign DM is rejected before calling Slack reactions API.
        assert!(execute_react(
            state,
            &cfg,
            &api,
            fake_bot_token,
            "C0UNLISTED9",
            "1733000003.000300",
            "wave",
            false,
            Some("moss"),
            false,
            None,
            false,
        )
        .is_err());
        assert!(execute_react(
            state,
            &cfg,
            &api,
            fake_bot_token,
            "D0STRANGER9",
            "1733000003.000300",
            "wave",
            false,
            Some("moss"),
            false,
            None,
            false,
        )
        .is_err());

        let audits = read_audit_entries(state, 10);
        assert_eq!(audits.len(), 2);
        assert_eq!(audits[0].action.as_deref(), Some("slack_react_remove"));
        assert_eq!(audits[1].action.as_deref(), Some("slack_react_add"));
    }
}
