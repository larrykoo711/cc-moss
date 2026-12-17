//! Native-loading & anti-stall response SLA state machine plus crash/restart-safe
//! pending turn persistence for Slack.
//!
//! Design goals (digital-colleague UX):
//! - Never impersonate the agent with canned fake-human chat bubbles ("收到，这边正在跑命令核查…").
//! - Surfaces with native Slack Agent status bars (`assistant.threads.setStatus` +
//!   rotating `loading_messages`) stay 100% bubble-free during normal execution and refresh
//!   every `status_refresh_every` (~75s) so Slack's ~2-minute auto-clear never drops the shimmer.
//! - Surfaces without native status bars stay quiet for `l2_checkin_after` (90s), skip
//!   fallback whenever the agent already sent a mid-turn `moss progress --say` update, and
//!   post at most one minimal system placeholder that is deleted (`chat.delete`) when the
//!   real reply arrives.
//! - Real blockers (`WaitingConfirm`, `BlockedDialog`, `Offline`, `InputBusy`, `BackendError`)
//!   surface fast (`12s`) without leaking Owner terminal internals into shared channels.
//! - Zero-progress stalls (`stall_prompt_after`, default 180s) surface an interactive
//!   `[Keep waiting] / [Stop task]` card (`PostStallCard`) WITHOUT silently dropping
//!   `PendingReply`, so actively-working long tasks never lose their final reply and genuinely
//!   wedged turns can be aborted out-of-band in one click.

use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::moss::progress::{self, TurnPhase, TurnProgress};
use crate::slack::routing::{ChatKey, TurnOrigin};

/// Schema version for `<state>/daemon/slack-pending.json`.
pub const PENDING_SCHEMA: u32 = 1;

/// Filename under `<state>/daemon/` storing persisted in-flight Slack turns.
pub const PENDING_FILE: &str = "slack-pending.json";

/// Maximum persisted in-flight Slack turns retained on disk.
pub const MAX_PERSISTED_PENDING: usize = 128;

/// Maximum number of L3 in-place edits per turn for non-status-bar placeholders/blockers.
pub const MAX_L3_UPDATES: u8 = 2;

/// SLA escalation levels for an in-flight Slack user turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[repr(u8)]
pub enum SlaLevel {
    /// Immediate receipt (`:eyes:` + native loading bar).
    L0Ack = 0,
    /// Native loading bar refinement (`assistant.threads.setStatus` + `loading_messages`).
    L1Status = 1,
    /// Blocker notice or minimal non-status-bar channel placeholder (deleted on reply).
    L2CheckIn = 2,
    /// In-place `chat.update` refresh on a blocker/placeholder or interactive stall card.
    L3Progress = 3,
    /// Hard safety ceiling timeout (clears indicators + honest notice).
    L4Timeout = 4,
}

/// Configurable thresholds for the response SLA ladder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SlaConfig {
    /// Elapsed time before L1 native status bar refinement.
    pub l1_status_after: Duration,
    /// Periodic keep-alive cadence for `assistant.threads.setStatus` so Slack's ~2m
    /// auto-clear never clears an active long-running turn's shimmer bar.
    pub status_refresh_every: Duration,
    /// Elapsed time before posting a minimal placeholder ONLY on surfaces without a native
    /// status bar (skipped when the agent already sent a mid-turn `moss progress --say`).
    pub l2_checkin_after: Duration,
    /// Faster elapsed time before L2 when Moss is blocked/waiting/offline/errored.
    pub l2_blocker_after: Duration,
    /// Elapsed time before the first L3 in-place update on a blocker/channel placeholder.
    pub l3_update_after: Duration,
    /// Minimum spacing between L3 in-place updates.
    pub l3_repeat_every: Duration,
    /// Silence window (no transcript, screen, or agent progress) before showing status warning.
    pub stall_warn_after: Duration,
    /// Silence window before showing an interactive `[Keep waiting] / [Stop task]` card
    /// (does NOT drop `PendingReply`).
    pub stall_prompt_after: Duration,
    /// Absolute safety ceiling before L4 timeout cleanup.
    pub hard_timeout: Duration,
}

impl Default for SlaConfig {
    fn default() -> Self {
        Self {
            l1_status_after: Duration::from_secs(8),
            status_refresh_every: Duration::from_secs(75),
            l2_checkin_after: Duration::from_secs(90),
            l2_blocker_after: Duration::from_secs(12),
            l3_update_after: Duration::from_secs(180),
            l3_repeat_every: Duration::from_secs(180),
            stall_warn_after: Duration::from_secs(120),
            stall_prompt_after: Duration::from_secs(180),
            hard_timeout: Duration::from_secs(30 * 60),
        }
    }
}

impl SlaConfig {
    /// Build a config honoring a custom overall `hard_timeout` (e.g. test override
    /// `CC_MOSS_SLACK_REPLY_TIMEOUT_MS`).
    pub fn with_hard_timeout(hard_timeout: Duration) -> Self {
        let defaults = Self::default();
        Self {
            hard_timeout,
            stall_prompt_after: defaults.stall_prompt_after.min(hard_timeout),
            ..defaults
        }
    }
}

/// Per-turn mutable SLA progression state (also serialized across restarts).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlaTracker {
    pub level: SlaLevel,
    /// Slack `ts` of the single blocker / placeholder / stall card message (deleted on reply).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress_msg_ts: Option<String>,
    /// Most recent native status string sent via `assistant.threads.setStatus`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_status_text: Option<String>,
    /// Unix ms when `assistant.threads.setStatus` was last sent (for 75s keep-alive).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_status_sent_ms: Option<i64>,
    /// Most recent placeholder/blocker message text posted/updated (prevents no-op `chat.update`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_checkin_text: Option<String>,
    /// Unix ms of the last L3 edit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_l3_update_ms: Option<i64>,
    /// Number of L3 edits performed so far (capped at [`MAX_L3_UPDATES`]).
    #[serde(default)]
    pub l3_updates_sent: u8,
    /// Last Unix ms when real forward progress was observed (dispatch, transcript
    /// growth, screen output change, or explicit `moss progress`). Initialized to `queued_at_ms`.
    pub last_progress_seen_ms: i64,
    /// Whether this turn has transitioned from `inbox/` queued into active dispatch.
    #[serde(default)]
    pub observed_dispatched: bool,
    /// Unix ms when the interactive stall card was posted for the current silence window
    /// (cleared automatically when forward progress resumes or the user clicks Keep Waiting).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stall_card_sent_at_ms: Option<i64>,
    /// Slack `ts` of the live Block Kit `plan` card posted for this turn (updated in place).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan_msg_ts: Option<String>,
    /// Last `TurnPlan.updated_at_ms` rendered to Slack (prevents redundant `chat.update`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan_updated_at_ms: Option<i64>,
}

impl SlaTracker {
    pub fn new(queued_at_ms: i64) -> Self {
        Self {
            level: SlaLevel::L0Ack,
            progress_msg_ts: None,
            last_status_text: None,
            last_status_sent_ms: Some(queued_at_ms),
            last_checkin_text: None,
            last_l3_update_ms: None,
            l3_updates_sent: 0,
            last_progress_seen_ms: queued_at_ms,
            observed_dispatched: false,
            stall_card_sent_at_ms: None,
            plan_msg_ts: None,
            plan_updated_at_ms: None,
        }
    }
}

/// Real-world runtime observations gathered for one pending turn before running
/// [`evaluate_sla`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ObservedTurnContext {
    /// `Some(n)` when this `msg_id` is still in `<worker_home>/inbox/` with `n`
    /// earlier messages ahead of it; `None` once dispatched (or already removed).
    pub queued_ahead: Option<usize>,
    /// Live `<worker_home>/turn-progress.json` if present and fresh.
    pub active_progress: Option<TurnProgress>,
    /// Whether this `active_progress` belongs to THIS `msg_id` (vs an earlier turn).
    pub progress_matches_this_turn: bool,
    /// Whether the underlying Moss / worker runtime is believed alive.
    pub backend_running: bool,
    /// Whether Moss is blocked on a startup/auth/trust dialog (`moss-blocked.json`).
    pub backend_blocked: bool,
    /// Whether Moss's terminal input is blocked by unsent text (`input-busy`).
    pub input_busy: bool,
    /// Whether this turn is in the Owner's private DM (allows local-terminal hints;
    /// `false` for shared channels / peer DMs so host internals never leak).
    pub is_owner_dm: bool,
    /// Whether Slack accepted `assistant.threads.setStatus` for this thread.
    pub supports_status_bar: bool,
}

/// Concrete Slack side effect emitted by [`evaluate_sla`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SlaAction {
    /// Update Slack's native Agent/Assistant loading bar (`assistant.threads.setStatus`
    /// with rotating `loading_messages`).
    UpdateStatusBar {
        status: String,
        loading_messages: Vec<String>,
    },
    /// Post ONE concise blocker notice or minimal non-status-bar placeholder (deleted on reply).
    PostCheckIn(String),
    /// Edit the existing blocker/placeholder message in-place.
    UpdateCheckIn { ts: String, text: String },
    /// Post (or update) an interactive `[Keep waiting] / [Stop task]` Block Kit card when
    /// no progress has been observed for `stall_prompt_after`. Does NOT drop `PendingReply`.
    PostStallCard {
        text: String,
        update_ts: Option<String>,
    },
    /// Absolute hard safety timeout (L4): clear indicators, clean up placeholder,
    /// and send this honest notice.
    TimeoutFallback { notice: String, stalled: bool },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EffectiveState<'a> {
    Offline,
    BlockedDialog,
    WaitingConfirm,
    InputBusy,
    BackendError(&'a str),
    Queued { ahead: usize },
    Tool(&'a str),
    Thinking,
}

fn classify_state(ctx: &ObservedTurnContext) -> EffectiveState<'_> {
    if !ctx.backend_running {
        return EffectiveState::Offline;
    }
    if ctx.backend_blocked {
        return EffectiveState::BlockedDialog;
    }
    if let Some(ref p) = ctx.active_progress {
        if ctx.progress_matches_this_turn {
            match p.phase {
                TurnPhase::WaitingConfirm => return EffectiveState::WaitingConfirm,
                TurnPhase::BlockedDialog => return EffectiveState::BlockedDialog,
                TurnPhase::BackendError => {
                    return EffectiveState::BackendError(
                        p.error_hint.as_deref().unwrap_or("backend error"),
                    );
                }
                TurnPhase::Tool => {
                    if let Some(ref t) = p.tool_name {
                        return EffectiveState::Tool(t.as_str());
                    }
                    return EffectiveState::Thinking;
                }
                TurnPhase::Starting | TurnPhase::Thinking => return EffectiveState::Thinking,
            }
        }
    }
    if ctx.input_busy {
        return EffectiveState::InputBusy;
    }
    if let Some(ahead) = ctx.queued_ahead {
        if let Some(ref p) = ctx.active_progress {
            if p.phase == TurnPhase::WaitingConfirm {
                return EffectiveState::WaitingConfirm;
            }
            if p.phase == TurnPhase::BlockedDialog {
                return EffectiveState::BlockedDialog;
            }
        }
        return EffectiveState::Queued { ahead };
    }
    EffectiveState::Thinking
}

fn is_blocker(state: EffectiveState<'_>) -> bool {
    matches!(
        state,
        EffectiveState::Offline
            | EffectiveState::BlockedDialog
            | EffectiveState::WaitingConfirm
            | EffectiveState::InputBusy
            | EffectiveState::BackendError(_)
    )
}

fn ms(d: Duration) -> i64 {
    i64::try_from(d.as_millis()).unwrap_or(i64::MAX)
}

/// Evaluate one tick of the response SLA state machine for a pending turn.
/// Mutates `tracker` in place and returns the ordered Slack actions to execute.
pub fn evaluate_sla(
    origin: TurnOrigin,
    queued_at_ms: i64,
    now_ms: i64,
    ctx: &ObservedTurnContext,
    cfg: &SlaConfig,
    zh: bool,
    tracker: &mut SlaTracker,
) -> Vec<SlaAction> {
    let mut actions = Vec::new();
    let elapsed_ms = now_ms.saturating_sub(queued_at_ms);

    // Internal turns never emit check-in bubbles; they only expire silently at hard_timeout.
    if origin != TurnOrigin::User {
        if elapsed_ms >= ms(cfg.hard_timeout) {
            tracker.level = SlaLevel::L4Timeout;
            actions.push(SlaAction::TimeoutFallback {
                notice: String::new(),
                stalled: false,
            });
        }
        return actions;
    }

    // Track real forward progress from dispatch transition, transcript/screen, and `moss progress`.
    if ctx.queued_ahead.is_none() && !tracker.observed_dispatched {
        tracker.observed_dispatched = true;
        tracker.last_progress_seen_ms = tracker.last_progress_seen_ms.max(now_ms);
    }
    let mut custom_status: Option<&str> = None;
    let mut agent_spoke_recently = false;
    let mut observed_phase = TurnPhase::Thinking;
    let mut observed_tool: Option<&str> = None;
    if let Some(ref p) = ctx.active_progress {
        if ctx.progress_matches_this_turn {
            observed_phase = p.phase;
            observed_tool = p.tool_name.as_deref();
            custom_status = p.custom_status.as_deref();
            let best_progress = p
                .last_progress_at_ms
                .max(p.agent_progress_at_ms.unwrap_or(0))
                .max(p.agent_say_at_ms.unwrap_or(0));
            if best_progress > tracker.last_progress_seen_ms {
                tracker.last_progress_seen_ms = best_progress;
                // Forward progress resumed -> re-arm stall prompt for any future silence.
                tracker.stall_card_sent_at_ms = None;
            }
            if let Some(say_at) = p.agent_say_at_ms {
                if now_ms.saturating_sub(say_at) < ms(cfg.l2_checkin_after) {
                    agent_spoke_recently = true;
                }
            }
        }
    }

    let state = classify_state(ctx);
    let silent_ms = now_ms.saturating_sub(tracker.last_progress_seen_ms);
    let stalled_warn =
        silent_ms >= ms(cfg.stall_warn_after) && elapsed_ms >= ms(cfg.stall_warn_after);
    let stalled_prompt_due = silent_ms >= ms(cfg.stall_prompt_after)
        && elapsed_ms >= ms(cfg.stall_prompt_after)
        && !matches!(
            state,
            EffectiveState::WaitingConfirm | EffectiveState::BlockedDialog
        );

    // --- L4: Absolute safety ceiling ---
    if elapsed_ms >= ms(cfg.hard_timeout) {
        let stalled = silent_ms >= ms(cfg.stall_prompt_after);
        tracker.level = SlaLevel::L4Timeout;
        let notice = build_timeout_notice(state, elapsed_ms, stalled, ctx.is_owner_dm, zh);
        actions.push(SlaAction::TimeoutFallback { notice, stalled });
        return actions;
    }

    // --- L1: Native Agent loading bar (`assistant.threads.setStatus` + `loading_messages`) ---
    // Fires immediately when the agent sets `--status`, at `l1_status_after`, on blocker,
    // on phase change, OR every `status_refresh_every` (~75s) to beat Slack's ~2m auto-clear.
    let status_due = custom_status.is_some()
        || elapsed_ms >= ms(cfg.l1_status_after)
        || (is_blocker(state) && elapsed_ms >= ms(cfg.l2_blocker_after));
    if ctx.supports_status_bar && status_due {
        let desired = build_status_text(state, custom_status, stalled_warn, ctx.is_owner_dm, zh);
        let text_changed = tracker.last_status_text.as_deref() != Some(desired.as_str());
        let keepalive_due = tracker
            .last_status_sent_ms
            .is_none_or(|last| now_ms.saturating_sub(last) >= ms(cfg.status_refresh_every));
        if text_changed || keepalive_due {
            let loading_messages = build_loading_messages(
                state,
                observed_phase,
                observed_tool,
                custom_status,
                elapsed_ms,
                stalled_warn,
                ctx.is_owner_dm,
                zh,
            );
            tracker.last_status_text = Some(desired.clone());
            tracker.last_status_sent_ms = Some(now_ms);
            if tracker.level < SlaLevel::L1Status {
                tracker.level = SlaLevel::L1Status;
            }
            actions.push(SlaAction::UpdateStatusBar {
                status: desired,
                loading_messages,
            });
        }
    }

    // --- Interactive Stall Card (180s zero progress): NEVER silently drops PendingReply! ---
    if stalled_prompt_due && tracker.stall_card_sent_at_ms.is_none() {
        tracker.stall_card_sent_at_ms = Some(now_ms);
        if tracker.level < SlaLevel::L3Progress {
            tracker.level = SlaLevel::L3Progress;
        }
        let text = build_stall_prompt(silent_ms, ctx.is_owner_dm, zh);
        actions.push(SlaAction::PostStallCard {
            text,
            update_ts: tracker.progress_msg_ts.clone(),
        });
        return actions;
    }

    // --- L2: ONLY for real blockers (12s) OR non-status-bar surfaces (90s, zero fake-human spam!) ---
    let allow_l2 = if is_blocker(state) {
        elapsed_ms >= ms(cfg.l2_blocker_after.min(cfg.l2_checkin_after))
    } else if !ctx.supports_status_bar && !agent_spoke_recently {
        elapsed_ms >= ms(cfg.l2_checkin_after)
    } else {
        // Native status-bar surfaces (DM / Agent threads) NEVER post canned filler bubbles!
        false
    };

    if allow_l2 && tracker.level < SlaLevel::L2CheckIn && tracker.progress_msg_ts.is_none() {
        let text = build_l2_notice(state, ctx.is_owner_dm, zh);
        tracker.level = SlaLevel::L2CheckIn;
        tracker.last_checkin_text = Some(text.clone());
        actions.push(SlaAction::PostCheckIn(text));
        return actions;
    }

    // --- L3: Bounded in-place refresh ONLY when an L2 blocker/channel placeholder exists
    //         and no interactive stall card is currently displayed ---
    if tracker.level >= SlaLevel::L2CheckIn
        && tracker.stall_card_sent_at_ms.is_none()
        && tracker.l3_updates_sent < MAX_L3_UPDATES
        && elapsed_ms >= ms(cfg.l3_update_after)
    {
        if let Some(ref ts) = tracker.progress_msg_ts {
            let repeat_ok = tracker
                .last_l3_update_ms
                .is_none_or(|last| now_ms.saturating_sub(last) >= ms(cfg.l3_repeat_every));
            if repeat_ok {
                let text = build_l3_update(state, elapsed_ms, stalled_warn, ctx.is_owner_dm, zh);
                if tracker.last_checkin_text.as_deref() != Some(text.as_str()) {
                    tracker.level = SlaLevel::L3Progress;
                    tracker.last_l3_update_ms = Some(now_ms);
                    tracker.l3_updates_sent = tracker.l3_updates_sent.saturating_add(1);
                    tracker.last_checkin_text = Some(text.clone());
                    actions.push(SlaAction::UpdateCheckIn {
                        ts: ts.clone(),
                        text,
                    });
                }
            }
        }
    }

    actions
}

/// Map a raw backend/transport error string into a plain, user-friendly phrase
/// without ever leaking HTTP status traces, stack details, or internal error text.
fn friendly_error_reason(raw: &str, zh: bool) -> &'static str {
    let lower = raw.to_ascii_lowercase();
    if lower.contains("429")
        || lower.contains("rate limit")
        || lower.contains("rate_limit")
        || lower.contains("quota")
        || lower.contains("too many requests")
    {
        if zh {
            "额度紧张或暂时限流"
        } else {
            "a rate limit or quota pause"
        }
    } else if lower.contains("401")
        || lower.contains("403")
        || lower.contains("auth")
        || lower.contains("login")
        || lower.contains("unauthenticated")
        || lower.contains("token")
    {
        if zh {
            "登录状态或鉴权异常"
        } else {
            "a sign-in or auth issue"
        }
    } else if lower.contains("timeout") || lower.contains("timed out") {
        if zh {
            "响应超时"
        } else {
            "a response timeout"
        }
    } else if lower.contains("502")
        || lower.contains("503")
        || lower.contains("504")
        || lower.contains("529")
        || lower.contains("overloaded")
        || lower.contains("unavailable")
    {
        if zh {
            "服务端暂时繁忙"
        } else {
            "the service being temporarily busy"
        }
    } else if lower.contains("network")
        || lower.contains("connect")
        || lower.contains("dns")
        || lower.contains("tls")
        || lower.contains("reset")
        || lower.contains("eof")
    {
        if zh {
            "网络连接波动"
        } else {
            "a brief connection hiccup"
        }
    } else if zh {
        "模型接口临时异常"
    } else {
        "a temporary service snag"
    }
}

/// Concise human notice when a turn fails before completion (`state == "failed"`).
pub fn build_failed_notice(error: Option<&str>, is_owner_dm: bool, zh: bool) -> String {
    let reason = error
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| friendly_error_reason(s, zh));
    if is_owner_dm {
        match reason {
            Some(r) if zh => {
                format!("刚才没接上这条（遇到{r}），你方便再发一次或瞄一眼本机。")
            }
            Some(r) => {
                format!(
                    "Hit a snag picking that up ({r}) — feel free to send it again or check your Mac."
                )
            }
            None if zh => "刚才没接上这条，方便再发我一次吗？".into(),
            None => "Hit a snag picking that up — could you send it again?".into(),
        }
    } else if zh {
        "刚才中断了一下，麻烦再发我一次试试。".into()
    } else {
        "Hit a brief snag — could you send that once more?".into()
    }
}

fn format_elapsed(elapsed_ms: i64, zh: bool) -> String {
    let secs = (elapsed_ms / 1_000).max(1);
    let mins = secs / 60;
    if mins >= 1 {
        if zh {
            format!("{mins} 分钟")
        } else if mins == 1 {
            "1 min".into()
        } else {
            format!("{mins} mins")
        }
    } else if zh {
        format!("{secs} 秒")
    } else {
        format!("{secs}s")
    }
}

fn build_status_text(
    state: EffectiveState<'_>,
    custom_status: Option<&str>,
    stalled_warn: bool,
    is_owner_dm: bool,
    zh: bool,
) -> String {
    if is_blocker(state) {
        return match state {
            EffectiveState::Offline => if zh {
                "正在重连…"
            } else {
                "Reconnecting…"
            }
            .into(),
            EffectiveState::BlockedDialog => if is_owner_dm {
                if zh {
                    "终端有个确认框卡着…"
                } else {
                    "Waiting on terminal dialog…"
                }
            } else if zh {
                "等待确认中…"
            } else {
                "Waiting for confirmation…"
            }
            .into(),
            EffectiveState::WaitingConfirm => if is_owner_dm {
                if zh {
                    "等你点一下终端确认…"
                } else {
                    "Waiting for terminal confirmation…"
                }
            } else if zh {
                "等待确认中…"
            } else {
                "Waiting for confirmation…"
            }
            .into(),
            EffectiveState::InputBusy => if is_owner_dm {
                if zh {
                    "终端输入框被占着…"
                } else {
                    "Terminal input is busy…"
                }
            } else if zh {
                "手头正忙，马上看…"
            } else {
                "Wrapping up another item…"
            }
            .into(),
            EffectiveState::BackendError(_) => if zh {
                "遇到点异常，收尾中…"
            } else {
                "Hit a snag, wrapping up…"
            }
            .into(),
            _ => unreachable!(),
        };
    }
    if stalled_warn {
        return if zh {
            "还在等结果，稍微有点慢…"
        } else {
            "Taking a bit longer than usual…"
        }
        .into();
    }
    if let Some(custom) = custom_status.and_then(progress::sanitize_custom_status) {
        return custom;
    }
    match state {
        EffectiveState::Queued { ahead } => {
            if ahead > 0 {
                if zh {
                    format!("手头还有 {ahead} 件事在收尾…")
                } else {
                    format!("Finishing {ahead} item(s) ahead…")
                }
            } else if zh {
                "手头这条快收尾了，马上看…".into()
            } else {
                "Finishing up, on yours next…".into()
            }
        }
        EffectiveState::Tool(tool_name) => {
            let phrase = progress::human_tool_phrase(tool_name, zh);
            if zh {
                format!("{phrase}…")
            } else {
                let mut chars = phrase.chars();
                let capitalized = match chars.next() {
                    Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                    None => "Working".into(),
                };
                format!("{capitalized}…")
            }
        }
        EffectiveState::Thinking => if zh {
            "梳理中…"
        } else {
            "Thinking it through…"
        }
        .into(),
        EffectiveState::Offline
        | EffectiveState::BlockedDialog
        | EffectiveState::WaitingConfirm
        | EffectiveState::InputBusy
        | EffectiveState::BackendError(_) => unreachable!(),
    }
}

#[allow(clippy::too_many_arguments)]
fn build_loading_messages(
    state: EffectiveState<'_>,
    phase: TurnPhase,
    tool_name: Option<&str>,
    custom_status: Option<&str>,
    elapsed_ms: i64,
    stalled_warn: bool,
    is_owner_dm: bool,
    zh: bool,
) -> Vec<String> {
    if is_blocker(state) || matches!(state, EffectiveState::Queued { .. }) || stalled_warn {
        return vec![build_status_text(
            state,
            custom_status,
            stalled_warn,
            is_owner_dm,
            zh,
        )];
    }
    progress::loading_messages_for_phase(phase, tool_name, custom_status, elapsed_ms, zh)
}

fn build_stall_prompt(silent_ms: i64, is_owner_dm: bool, zh: bool) -> String {
    let span = format_elapsed(silent_ms, zh);
    if is_owner_dm {
        if zh {
            format!("这边有 {span} 没新动静了，可能卡住了——要继续等，还是先停掉？")
        } else {
            format!("No new progress for {span} — might be stuck. Keep waiting or stop this task?")
        }
    } else if zh {
        format!("这边卡了有 {span} 没新进展，要继续等，还是先停掉？")
    } else {
        format!("No progress for {span} — keep waiting or stop this?")
    }
}

fn build_l2_notice(state: EffectiveState<'_>, is_owner_dm: bool, zh: bool) -> String {
    match state {
        EffectiveState::Offline => {
            if is_owner_dm {
                if zh {
                    "这边刚断线或在重启，拉起来后马上接你这条。".into()
                } else {
                    "Reconnecting right now — I'll pick this up as soon as it's back.".into()
                }
            } else if zh {
                "这边刚在重连，恢复后马上看。".into()
            } else {
                "Reconnecting right now — I'll follow up as soon as I'm back.".into()
            }
        }
        EffectiveState::BlockedDialog | EffectiveState::WaitingConfirm => {
            if is_owner_dm {
                if zh {
                    "本地终端卡在一个确认框上了，你点一下确认我就能接着走。".into()
                } else {
                    "Paused on a confirmation prompt in the terminal — approve it there so I can continue.".into()
                }
            } else if zh {
                "这边卡在一步确认上，等确认完我马上回你。".into()
            } else {
                "Paused on a confirmation step on my side — I'll reply right after it clears."
                    .into()
            }
        }
        EffectiveState::InputBusy => {
            if is_owner_dm {
                if zh {
                    "终端输入框里还有没发出去的字挡着，清掉后就能接这条。".into()
                } else {
                    "Unsent text in the terminal input is holding up the queue — clear it there and I'll pick this up.".into()
                }
            } else if zh {
                "⏳ 手头还有点积压，马上看…".into()
            } else {
                "⏳ Finishing up a backlog, one moment…".into()
            }
        }
        EffectiveState::BackendError(err) => {
            if is_owner_dm {
                let reason = friendly_error_reason(err, zh);
                if zh {
                    format!("刚才遇到{reason}，正在收尾恢复，稍等一下。")
                } else {
                    format!("Ran into {reason} — wrapping up recovery now.")
                }
            } else if zh {
                "刚遇到个短暂异常，确认下状态马上回你。".into()
            } else {
                "Hit a brief hiccup — checking status now.".into()
            }
        }
        EffectiveState::Queued { ahead } => {
            if ahead > 0 {
                if zh {
                    format!("⏳ 前面还有 {ahead} 条在收尾…")
                } else {
                    format!("⏳ Wrapping up {ahead} item(s) ahead…")
                }
            } else if zh {
                "⏳ 前面那条快收尾了…".into()
            } else {
                "⏳ Finishing up the previous request…".into()
            }
        }
        // Non-status-bar channel placeholder ONLY (automatically deleted via `chat.delete` on reply).
        EffectiveState::Tool(_) | EffectiveState::Thinking => {
            if zh {
                "⏳ 处理中…".into()
            } else {
                "⏳ Working on it…".into()
            }
        }
    }
}

fn build_l3_update(
    state: EffectiveState<'_>,
    elapsed_ms: i64,
    stalled_warn: bool,
    is_owner_dm: bool,
    zh: bool,
) -> String {
    let span = format_elapsed(elapsed_ms, zh);
    if stalled_warn {
        return if zh {
            format!("⏳ 还在等结果（已 {span}）…")
        } else {
            format!("⏳ Still waiting ({span})…")
        };
    }
    match state {
        EffectiveState::WaitingConfirm | EffectiveState::BlockedDialog => {
            if is_owner_dm {
                if zh {
                    format!("已经等了 {span}，终端里的确认框还没点，点完就能接着跑。")
                } else {
                    format!(
                        "Still paused on the terminal prompt ({span}) — confirm there to continue."
                    )
                }
            } else if zh {
                format!("还在等确认（已 {span}），确认完马上回你。")
            } else {
                format!("Still waiting on confirmation ({span}) — I'll reply right after.")
            }
        }
        _ => {
            if zh {
                format!("⏳ 仍在处理中（已 {span}）…")
            } else {
                format!("⏳ Still working on it ({span})…")
            }
        }
    }
}

fn build_timeout_notice(
    state: EffectiveState<'_>,
    elapsed_ms: i64,
    stalled: bool,
    is_owner_dm: bool,
    zh: bool,
) -> String {
    let span = format_elapsed(elapsed_ms, zh);
    match state {
        EffectiveState::Offline => {
            if is_owner_dm {
                if zh {
                    format!("等了 {span} 还没重连上来，我先把这条收掉了，拉起来后再发我一次。")
                } else {
                    format!("Stayed offline for {span}, so I closed this wait — send it again once it's back.")
                }
            } else if zh {
                format!("等了 {span} 这边还没恢复连接，先收掉了，稍后再发一次试试。")
            } else {
                format!(
                    "Stayed offline for {span}, so I timed this out — please try again shortly."
                )
            }
        }
        EffectiveState::BackendError(err) => {
            if is_owner_dm {
                let reason = friendly_error_reason(err, zh);
                if zh {
                    format!("这边一直遇到{reason}，等了 {span} 还是没恢复，我先帮你停掉，稍后方便时再发我。")
                } else {
                    format!(
                        "Kept running into {reason} for {span}, so I closed this out for now — send it again anytime."
                    )
                }
            } else if zh {
                "刚一直遇到异常没跑完，先帮你停掉了，稍后方便再试一次。".into()
            } else {
                "Hit a persistent snag and couldn't finish — please try again shortly.".into()
            }
        }
        _ if stalled => {
            if is_owner_dm {
                if zh {
                    format!(
                        "这条卡着 {span} 没动静，我已自动停掉释放队列，你可以直接再发或换个问法。"
                    )
                } else {
                    format!("This stalled for {span}, so I stopped it to keep things moving — send it again anytime.")
                }
            } else if zh {
                format!("这条卡住超过 {span}，已先停掉，麻烦再发一次试试。")
            } else {
                format!("Stalled for {span}, so I stopped it — please send it again to retry.")
            }
        }
        _ => {
            if is_owner_dm {
                if zh {
                    format!("这条等了超过 {span} 还没收尾，我先帮你停掉免得一直卡着，有需要随时再发我。")
                } else {
                    format!(
                        "This has been running over {span} without wrapping up, so I've closed it out for now — send it again anytime if you still need it."
                    )
                }
            } else if zh {
                format!("这条等了超过 {span} 还没收尾，先帮你停掉了，有需要随时再发我。")
            } else {
                format!(
                    "This ran over {span} without wrapping up, so I closed it out — send it again anytime if you still need it."
                )
            }
        }
    }
}

// ---------------------------------------------------------------- persistence

/// Serializable snapshot of one in-flight Slack reply stored in `<state>/daemon/slack-pending.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersistedPendingReply {
    pub msg_id: String,
    pub worker_home: PathBuf,
    pub chat_key: String,
    pub origin: String,
    pub channel: String,
    pub thread_ts: String,
    pub top_level_dm: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_ts: Option<String>,
    pub eyes_attached: bool,
    pub status_active: bool,
    pub queued_at_ms: i64,
    pub sla: SlaTracker,
}

#[derive(Debug, Serialize, Deserialize)]
struct PendingStoreFile {
    schema: u32,
    items: Vec<PersistedPendingReply>,
}

pub fn pending_path(state: &Path) -> PathBuf {
    crate::daemon::Paths::new(state).dir.join(PENDING_FILE)
}

/// Atomically persist active pending Slack replies to `<state>/daemon/slack-pending.json`
/// (`0o600`, symlink-safe). Removes the file cleanly when `items` is empty.
pub fn save_pending(state: &Path, items: &[PersistedPendingReply]) -> io::Result<()> {
    let target = pending_path(state);
    if items.is_empty() {
        return crate::moss::remove(&target);
    }
    if let Some(parent) = target.parent() {
        crate::store_dir::ensure_private_dir(parent)?;
    }
    if std::fs::symlink_metadata(&target).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(io::Error::other(
            "refusing to write slack-pending.json through symlink",
        ));
    }
    let mut bounded: Vec<PersistedPendingReply> = items.to_vec();
    if bounded.len() > MAX_PERSISTED_PENDING {
        bounded.sort_by_key(|i| i.queued_at_ms);
        let drop_n = bounded.len() - MAX_PERSISTED_PENDING;
        bounded.drain(0..drop_n);
    }
    let payload = PendingStoreFile {
        schema: PENDING_SCHEMA,
        items: bounded,
    };
    let text = serde_json::to_string_pretty(&payload).map_err(io::Error::other)?;
    let tmp = target.with_extension(format!("json.{}.tmp", std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&tmp)?;
    f.write_all(text.as_bytes())?;
    f.write_all(b"\n")?;
    drop(f);
    std::fs::rename(&tmp, &target)?;
    Ok(())
}

/// Load persisted pending Slack replies from `<state>/daemon/slack-pending.json`.
/// Rejects symlinks / corrupted files gracefully (returning empty vec).
pub fn load_pending(state: &Path) -> Vec<PersistedPendingReply> {
    let target = pending_path(state);
    let Ok(meta) = std::fs::symlink_metadata(&target) else {
        return Vec::new();
    };
    if !meta.file_type().is_file() {
        return Vec::new();
    }
    let Ok(raw) = std::fs::read_to_string(&target) else {
        return Vec::new();
    };
    let Ok(parsed) = serde_json::from_str::<PendingStoreFile>(&raw) else {
        return Vec::new();
    };
    if parsed.schema != PENDING_SCHEMA {
        return Vec::new();
    }
    parsed
        .items
        .into_iter()
        .filter(|i| !i.msg_id.is_empty() && ChatKey::parse(&i.chat_key).is_ok())
        .take(MAX_PERSISTED_PENDING)
        .collect()
}

pub fn origin_to_str(origin: TurnOrigin) -> &'static str {
    match origin {
        TurnOrigin::User => "user",
        TurnOrigin::Internal => "internal",
    }
}

pub fn origin_from_str(s: &str) -> TurnOrigin {
    match s {
        "internal" => TurnOrigin::Internal,
        _ => TurnOrigin::User,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::moss::progress::PROGRESS_SCHEMA;

    fn base_ctx() -> ObservedTurnContext {
        ObservedTurnContext {
            queued_ahead: None,
            active_progress: None,
            progress_matches_this_turn: false,
            backend_running: true,
            backend_blocked: false,
            input_busy: false,
            is_owner_dm: true,
            supports_status_bar: true,
        }
    }

    fn mk_progress(t_ms: i64, phase: TurnPhase, tool: Option<&str>) -> TurnProgress {
        TurnProgress {
            schema: PROGRESS_SCHEMA,
            updated_at_ms: t_ms,
            active_msg_id: "m1".into(),
            phase,
            tool_name: tool.map(str::to_string),
            dispatched_at_ms: t_ms - 1_000,
            last_progress_at_ms: t_ms,
            error_hint: None,
            custom_status: None,
            agent_progress_at_ms: None,
            agent_say_at_ms: None,
        }
    }

    #[test]
    fn fast_turn_under_8s_emits_zero_extra_actions() {
        let cfg = SlaConfig::default();
        let t0 = 1_796_695_000_000i64;
        let mut tracker = SlaTracker::new(t0);
        let ctx = base_ctx();
        let actions = evaluate_sla(
            TurnOrigin::User,
            t0,
            t0 + 5_000,
            &ctx,
            &cfg,
            true,
            &mut tracker,
        );
        assert!(actions.is_empty(), "{actions:?}");
        assert_eq!(tracker.level, SlaLevel::L0Ack);
    }

    #[test]
    fn dm_with_status_bar_never_posts_canned_chat_bubbles_and_refreshes_keepalive() {
        let cfg = SlaConfig::default();
        let t0 = 1_796_695_000_000i64;
        let mut tracker = SlaTracker::new(t0);
        let mut ctx = base_ctx();
        ctx.progress_matches_this_turn = true;
        ctx.active_progress = Some(mk_progress(t0 + 10_000, TurnPhase::Tool, Some("Bash")));

        // 10s -> native loading bar with rotating loading_messages, ZERO PostCheckIn!
        let a1 = evaluate_sla(
            TurnOrigin::User,
            t0,
            t0 + 10_000,
            &ctx,
            &cfg,
            true,
            &mut tracker,
        );
        assert_eq!(tracker.level, SlaLevel::L1Status);
        assert!(matches!(
            a1.as_slice(),
            [SlaAction::UpdateStatusBar { status, loading_messages }]
                if status.contains("查一下现状") && !loading_messages.is_empty()
        ));

        // 45s actively working -> STILL ZERO canned chat bubbles!
        ctx.active_progress.as_mut().unwrap().last_progress_at_ms = t0 + 45_000;
        let a2 = evaluate_sla(
            TurnOrigin::User,
            t0,
            t0 + 45_000,
            &ctx,
            &cfg,
            true,
            &mut tracker,
        );
        assert!(a2.is_empty(), "must never post robotic 40s bubble: {a2:?}");

        // 86s (76s since last status send) -> native status keep-alive fires to beat Slack 2m auto-clear!
        ctx.active_progress.as_mut().unwrap().last_progress_at_ms = t0 + 86_000;
        let a3 = evaluate_sla(
            TurnOrigin::User,
            t0,
            t0 + 86_000,
            &ctx,
            &cfg,
            true,
            &mut tracker,
        );
        assert!(
            matches!(a3.as_slice(), [SlaAction::UpdateStatusBar { .. }]),
            "keep-alive must refresh native status bar every 75s: {a3:?}"
        );

        // Agent publishes custom `--status` -> immediately overrides native loading bar!
        ctx.active_progress.as_mut().unwrap().custom_status = Some("核对权限配置…".into());
        ctx.active_progress.as_mut().unwrap().agent_progress_at_ms = Some(t0 + 95_000);
        let a4 = evaluate_sla(
            TurnOrigin::User,
            t0,
            t0 + 95_000,
            &ctx,
            &cfg,
            true,
            &mut tracker,
        );
        assert!(matches!(
            a4.as_slice(),
            [SlaAction::UpdateStatusBar { status, loading_messages }]
                if status == "核对权限配置…" && loading_messages[0] == "核对权限配置…"
        ));

        // 12 minutes of active work -> STILL alive (30m ceiling, never silently dropped at 10m)!
        ctx.active_progress.as_mut().unwrap().last_progress_at_ms = t0 + 715_000;
        let a5 = evaluate_sla(
            TurnOrigin::User,
            t0,
            t0 + 720_000,
            &ctx,
            &cfg,
            true,
            &mut tracker,
        );
        assert!(
            !a5.iter().any(|a| matches!(
                a,
                SlaAction::TimeoutFallback { .. } | SlaAction::PostCheckIn(_)
            )),
            "active long turn at 12m must never time out or spam: {a5:?}"
        );
    }

    #[test]
    fn channel_without_status_bar_posts_minimal_placeholder_at_90s_unless_agent_spoke() {
        let cfg = SlaConfig::default();
        let t0 = 1_796_695_000_000i64;

        // Without agent `--say`: quiet at 50s, minimal placeholder at 90s.
        let mut t_ch = SlaTracker::new(t0);
        let mut ctx = base_ctx();
        ctx.is_owner_dm = false;
        ctx.supports_status_bar = false;
        ctx.progress_matches_this_turn = true;
        ctx.active_progress = Some(mk_progress(t0 + 50_000, TurnPhase::Tool, Some("Bash")));
        assert!(evaluate_sla(
            TurnOrigin::User,
            t0,
            t0 + 50_000,
            &ctx,
            &cfg,
            true,
            &mut t_ch
        )
        .is_empty());

        ctx.active_progress.as_mut().unwrap().last_progress_at_ms = t0 + 90_000;
        let a90 = evaluate_sla(
            TurnOrigin::User,
            t0,
            t0 + 90_000,
            &ctx,
            &cfg,
            true,
            &mut t_ch,
        );
        assert!(matches!(a90.as_slice(), [SlaAction::PostCheckIn(s)] if s == "⏳ 处理中…"));

        // `--status` ONLY (`agent_progress_at_ms` without `agent_say_at_ms`) must NOT
        // suppress the 90s channel placeholder when `supports_status_bar == false`.
        let mut t_status_only = SlaTracker::new(t0);
        ctx.active_progress.as_mut().unwrap().custom_status = Some("核对配置中…".into());
        ctx.active_progress.as_mut().unwrap().agent_progress_at_ms = Some(t0 + 60_000);
        ctx.active_progress.as_mut().unwrap().agent_say_at_ms = None;
        let a_status_only = evaluate_sla(
            TurnOrigin::User,
            t0,
            t0 + 90_000,
            &ctx,
            &cfg,
            true,
            &mut t_status_only,
        );
        assert!(
            matches!(a_status_only.as_slice(), [SlaAction::PostCheckIn(s)] if s == "⏳ 处理中…"),
            "--status alone must not suppress non-status-bar channel placeholder: {a_status_only:?}"
        );

        // With agent `--say` at 60s -> channel placeholder suppressed at 90s!
        let mut t_said = SlaTracker::new(t0);
        ctx.active_progress.as_mut().unwrap().agent_say_at_ms = Some(t0 + 60_000);
        let a_sup = evaluate_sla(
            TurnOrigin::User,
            t0,
            t0 + 90_000,
            &ctx,
            &cfg,
            true,
            &mut t_said,
        );
        assert!(
            a_sup.is_empty(),
            "agent mid-turn say must suppress placeholder: {a_sup:?}"
        );
    }

    #[test]
    fn custom_status_never_masks_blockers_or_stall_warnings() {
        let cfg = SlaConfig::default();
        let t0 = 1_796_695_000_000i64;

        // Blocker overrides stale custom_status.
        let mut t_blk = SlaTracker::new(t0);
        let mut ctx_blk = base_ctx();
        ctx_blk.progress_matches_this_turn = true;
        let mut prog_blk = mk_progress(t0 + 15_000, TurnPhase::WaitingConfirm, None);
        prog_blk.custom_status = Some("正在检查日志…".into());
        ctx_blk.active_progress = Some(prog_blk);
        let a_blk = evaluate_sla(
            TurnOrigin::User,
            t0,
            t0 + 15_000,
            &ctx_blk,
            &cfg,
            true,
            &mut t_blk,
        );
        assert!(
            a_blk.iter().any(|a| matches!(
                a,
                SlaAction::UpdateStatusBar { status, .. } if status.contains("确认")
            )),
            "blocker must override stale custom_status: {a_blk:?}"
        );

        // Stall warning overrides stale custom_status after 120s silence.
        let mut t_stall = SlaTracker::new(t0);
        let mut ctx_stall = base_ctx();
        ctx_stall.progress_matches_this_turn = true;
        let mut prog_stall = mk_progress(t0 + 1_000, TurnPhase::Tool, Some("Bash"));
        prog_stall.custom_status = Some("正在检查日志…".into());
        ctx_stall.active_progress = Some(prog_stall);
        // Initial tick records dispatch at t0 + 1s; subsequent 124s silence triggers stall warning.
        let _ = evaluate_sla(
            TurnOrigin::User,
            t0,
            t0 + 1_000,
            &ctx_stall,
            &cfg,
            true,
            &mut t_stall,
        );
        let a_stall = evaluate_sla(
            TurnOrigin::User,
            t0,
            t0 + 125_000,
            &ctx_stall,
            &cfg,
            true,
            &mut t_stall,
        );
        assert!(
            a_stall.iter().any(|a| matches!(
                a,
                SlaAction::UpdateStatusBar { status, .. } if status.contains("有点慢")
            )),
            "stall warning must override stale custom_status: {a_stall:?}"
        );
    }

    #[test]
    fn blocker_escalates_fast_at_12s_and_channel_never_leaks_owner_terminal_details() {
        let cfg = SlaConfig::default();
        let t0 = 1_796_695_000_000i64;

        let mut dm_tracker = SlaTracker::new(t0);
        let mut dm_ctx = base_ctx();
        dm_ctx.progress_matches_this_turn = true;
        dm_ctx.active_progress = Some(mk_progress(t0 + 12_000, TurnPhase::WaitingConfirm, None));
        let dm_actions = evaluate_sla(
            TurnOrigin::User,
            t0,
            t0 + 12_000,
            &dm_ctx,
            &cfg,
            true,
            &mut dm_tracker,
        );
        assert!(dm_actions
            .iter()
            .any(|a| matches!(a, SlaAction::PostCheckIn(s) if s.contains("终端"))));

        let mut ch_tracker = SlaTracker::new(t0);
        let mut ch_ctx = dm_ctx;
        ch_ctx.is_owner_dm = false;
        ch_ctx.supports_status_bar = false;
        let ch_actions = evaluate_sla(
            TurnOrigin::User,
            t0,
            t0 + 12_000,
            &ch_ctx,
            &cfg,
            true,
            &mut ch_tracker,
        );
        assert!(ch_actions
            .iter()
            .any(|a| matches!(a, SlaAction::PostCheckIn(s) if !s.contains("终端"))));
    }

    #[test]
    fn zero_progress_stall_emits_interactive_card_at_180s_without_dropping_turn() {
        let cfg = SlaConfig::default();
        let t0 = 1_796_695_000_000i64;
        let mut tracker = SlaTracker::new(t0);
        let mut ctx = base_ctx();
        ctx.queued_ahead = Some(0);

        let a = evaluate_sla(
            TurnOrigin::User,
            t0,
            t0 + 180_000,
            &ctx,
            &cfg,
            true,
            &mut tracker,
        );
        assert_eq!(tracker.level, SlaLevel::L3Progress);
        assert!(tracker.stall_card_sent_at_ms.is_some());
        assert!(
            a.iter()
                .any(|act| matches!(act, SlaAction::PostStallCard { text, .. } if text.contains("继续等"))),
            "expected interactive stall card: {a:?}"
        );
        assert!(
            !a.iter()
                .any(|act| matches!(act, SlaAction::TimeoutFallback { .. })),
            "stall card must NOT drop PendingReply: {a:?}"
        );
    }

    #[test]
    fn persisted_pending_roundtrip_and_clear() {
        let dir = tempfile::tempdir().unwrap();
        assert!(load_pending(dir.path()).is_empty());
        let item = PersistedPendingReply {
            msg_id: "1796695000000-abcdef".into(),
            worker_home: dir.path().join("moss"),
            chat_key: "slack:T0123456789:D0123456789:1733000700.000100".into(),
            origin: "user".into(),
            channel: "D0123456789".into(),
            thread_ts: "1733000700.000100".into(),
            top_level_dm: true,
            source_ts: Some("1733000700.000100".into()),
            eyes_attached: true,
            status_active: true,
            queued_at_ms: 1_796_695_000_000,
            sla: SlaTracker::new(1_796_695_000_000),
        };
        save_pending(dir.path(), std::slice::from_ref(&item)).unwrap();
        let loaded = load_pending(dir.path());
        assert_eq!(loaded, vec![item]);
        save_pending(dir.path(), &[]).unwrap();
        assert!(load_pending(dir.path()).is_empty());
    }

    #[test]
    fn failed_and_timeout_notices_hide_raw_backend_errors_and_use_natural_copy() {
        let raw_err = "HTTP 502 Bad Gateway: upstream connection reset by peer (req_id=abc123)";
        let failed_zh = build_failed_notice(Some(raw_err), true, true);
        assert!(!failed_zh.contains("502"), "{failed_zh}");
        assert!(!failed_zh.contains("req_id"), "{failed_zh}");
        assert!(failed_zh.contains("服务端暂时繁忙"), "{failed_zh}");

        let failed_en = build_failed_notice(Some(raw_err), true, false);
        assert!(!failed_en.contains("502"), "{failed_en}");
        assert!(!failed_en.contains("req_id"), "{failed_en}");
        assert!(failed_en.contains("temporarily busy"), "{failed_en}");

        let l2_zh = build_l2_notice(EffectiveState::BackendError(raw_err), true, true);
        assert!(!l2_zh.contains("502"), "{l2_zh}");
        assert!(!l2_zh.contains("Bad Gateway"), "{l2_zh}");

        let to_err_en = build_timeout_notice(
            EffectiveState::BackendError(raw_err),
            300_000,
            false,
            true,
            false,
        );
        assert!(!to_err_en.contains("502"), "{to_err_en}");
        assert!(!to_err_en.contains("Bad Gateway"), "{to_err_en}");

        let ceiling_en =
            build_timeout_notice(EffectiveState::Thinking, 1_800_000, false, true, false);
        assert!(
            !ceiling_en.contains("ceiling without a final reply"),
            "{ceiling_en}"
        );
        assert!(ceiling_en.contains("without wrapping up"), "{ceiling_en}");

        let ceiling_zh =
            build_timeout_notice(EffectiveState::Thinking, 1_800_000, false, true, true);
        assert!(ceiling_zh.contains("还没收尾"), "{ceiling_zh}");
    }
}
