//! Native Slack Block Kit interactive question/permission UI, presence-aware
//! forwarding rules, Modal custom reply, and read-only `chat.update` receipts.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::ask::{self, Answer, Ask, Behavior, By, Kind};
use crate::config::{is_valid_slack_user_id, MossMode, SlackConfig};
use crate::moss::chat;
use crate::slack::approval::scrub_internal_leaks_for_human;
use crate::slack::format::SLACK_MAX_BLOCKS_PER_MSG;
use crate::slack::policy::sanitize_outbound;

/// Action IDs used in interactive Block Kit payloads.
pub const ACTION_PERM_ALLOW: &str = "moss_ask_perm_allow";
pub const ACTION_PERM_DENY: &str = "moss_ask_perm_deny";
pub const ACTION_PICK_PREFIX: &str = "moss_ask_pick:";
pub const ACTION_CUSTOM_MODAL: &str = "moss_ask_custom";
pub const ACTION_SUBMIT_FORM: &str = "moss_ask_submit_form";
pub const ACTION_RADIO_PREFIX: &str = "moss_ask_radio:";
pub const ACTION_CHECK_PREFIX: &str = "moss_ask_check:";
/// Action ID prefixes for translated Moss reply markers (`[[buttons:]]` and `[[confirm:]]`).
pub const ACTION_REPLY_BTN_PREFIX: &str = "moss_reply_btn:";
pub const ACTION_REPLY_CONFIRM_PREFIX: &str = "moss_reply_confirm:";
/// Action ID prefixes for `skills-user/` Owner Diff approval cards.
pub const ACTION_SKILL_APPROVE_PREFIX: &str = "moss_skill_approve:";
pub const ACTION_SKILL_REJECT_PREFIX: &str = "moss_skill_reject:";
/// Action ID prefixes for `%learn` 1-Tap Evolution Proposal cards (T8.12).
pub const ACTION_EVOLVE_APPLY_PREFIX: &str = "moss_evolve_apply:";
pub const ACTION_EVOLVE_MEMORY_PREFIX: &str = "moss_evolve_memory:";
pub const ACTION_EVOLVE_UPGRADE_SAVE_PREFIX: &str = "moss_evolve_upgrade_save:";
pub const ACTION_EVOLVE_UPGRADE_DISPATCH_PREFIX: &str = "moss_evolve_upgrade_dispatch:";
pub const ACTION_EVOLVE_DISCARD_PREFIX: &str = "moss_evolve_discard:";
/// Action ID prefixes for Cron 1-Tap approval cards.
pub const ACTION_CRON_APPROVE_PREFIX: &str = "moss_cron_approve:";
pub const ACTION_CRON_REJECT_PREFIX: &str = "moss_cron_reject:";
/// Action ID prefixes for single-turn Step-Up approval cards.
pub const ACTION_STEP_UP_APPROVE_PREFIX: &str = "moss_stepup_approve:";
pub const ACTION_STEP_UP_DENY_PREFIX: &str = "moss_stepup_deny:";
/// Action ID prefixes for in-flight stalled turn control cards (`[Keep waiting]` / `[Stop task]`).
pub const ACTION_TURN_KEEP_PREFIX: &str = "moss_turn_keep:";
pub const ACTION_TURN_ABORT_PREFIX: &str = "moss_turn_abort:";
/// Action ID prefix for native Slack Agentic `feedback_buttons` (thumbs up / down).
pub const ACTION_FEEDBACK_PREFIX: &str = "moss_feedback:";

/// Modal callback & input IDs.
pub const MODAL_CUSTOM_CALLBACK_ID: &str = "moss_ask_custom_modal";
pub const MODAL_CUSTOM_BLOCK_ID: &str = "custom_reply_block";
pub const MODAL_CUSTOM_ACTION_ID: &str = "custom_reply_input";

const BLOCK_QUESTION_PREFIX: &str = "ask_q:";

/// Slack Block Kit length limits.
const HEADER_MAX: usize = 150;
const BUTTON_TEXT_MAX: usize = 75;
const SECTION_TEXT_MAX: usize = 2900;
const MAX_BUTTONS_PER_ACTIONS_BLOCK: usize = 5;
const REPLY_BTN_VALUE_LABEL_MAX: usize = 1400;
/// Slack's hard limit for a Block Kit button's `value` string (bytes/characters).
const BUTTON_VALUE_MAX_BYTES: usize = 2000;

const PENDING_FOOTER_ZH: &str = "直接回复，或给这条消息贴个表情（👍 / 👎）就行";
const PENDING_FOOTER_EN: &str = "Just reply here, or react to this message (👍 / 👎)";
const PENDING_OPTIONS_FOOTER_ZH: &str = "直接回复序号或你的想法，也可以给这条消息贴表情（👍 / 👎）";
const PENDING_OPTIONS_FOOTER_EN: &str = "Reply with a number or your answer, or react (👍 / 👎)";

fn conversational_blocks(body: &str, footer: &str) -> Vec<Value> {
    vec![
        json!({
            "type": "section",
            "text": {
                "type": "mrkdwn",
                "text": clip(body, SECTION_TEXT_MAX)
            }
        }),
        json!({
            "type": "context",
            "elements": [{
                "type": "mrkdwn",
                "text": clip(footer, SECTION_TEXT_MAX)
            }]
        }),
    ]
}

fn clean_human_text(raw: &str) -> String {
    scrub_internal_leaks_for_human(&sanitize_outbound(raw.trim()))
}

/// User presence on macOS, matching `SlackPresenceState` in `SlackPresence.swift`
/// (accepts both `snake_case` and `camelCase` on deserialization).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PresenceState {
    #[serde(rename = "active_at_mac", alias = "activeAtMac")]
    ActiveAtMac,
    #[serde(rename = "idle_away", alias = "idleAway")]
    IdleAway,
    #[serde(rename = "screen_locked", alias = "screenLocked")]
    ScreenLocked,
}

fn default_schema() -> u32 {
    1
}

/// Presence hint written to `<state>/desktop/presence.json` by the macOS app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PresenceHint {
    #[serde(default = "default_schema")]
    pub schema: u32,
    pub state: PresenceState,
    #[serde(default, alias = "routeToSlack")]
    pub route_to_slack: Option<bool>,
    #[serde(default, alias = "idleSeconds")]
    pub idle_seconds: Option<u64>,
    #[serde(default, alias = "awayAfterMinutes")]
    pub away_after_minutes: Option<u32>,
    #[serde(default, alias = "updatedAt")]
    pub updated_at: Option<String>,
}

impl PresenceHint {
    pub fn is_away_or_locked(&self) -> bool {
        matches!(
            self.state,
            PresenceState::IdleAway | PresenceState::ScreenLocked
        )
    }
}

/// `<state>/desktop/presence.json`.
pub fn presence_path(state_dir: &Path) -> PathBuf {
    state_dir.join("desktop").join("presence.json")
}

/// Maximum age of `<state>/desktop/presence.json` before treating the desktop app as absent.
const PRESENCE_MAX_AGE_SECS: u64 = 5 * 60;
/// Maximum tolerated future clock skew for presence file mtime / `updated_at` before rejecting.
const PRESENCE_MAX_FUTURE_SKEW_SECS: u64 = 60;

/// Read the desktop presence hint, if present, valid, and recently refreshed.
pub fn read_presence_hint(state_dir: &Path) -> Option<PresenceHint> {
    let path = presence_path(state_dir);
    let meta = std::fs::metadata(&path).ok()?;
    let modified = meta.modified().ok()?;
    let now_sys = std::time::SystemTime::now();
    match now_sys.duration_since(modified) {
        Ok(age) if age.as_secs() > PRESENCE_MAX_AGE_SECS => return None,
        Ok(_) => {}
        Err(skew) if skew.duration().as_secs() > PRESENCE_MAX_FUTURE_SKEW_SECS => return None,
        Err(_) => {}
    }
    let text = std::fs::read_to_string(&path).ok()?;
    let hint: PresenceHint = serde_json::from_str(&text).ok()?;
    if let Some(ref updated_at) = hint.updated_at {
        let updated_ms = ask::parse_time(updated_at)?;
        let now_ms = i64::try_from(
            now_sys
                .duration_since(std::time::UNIX_EPOCH)
                .ok()?
                .as_millis(),
        )
        .ok()?;
        let age_ms = now_ms - updated_ms;
        if age_ms > (PRESENCE_MAX_AGE_SECS as i64) * 1_000 {
            return None;
        }
        if age_ms < -((PRESENCE_MAX_FUTURE_SKEW_SECS as i64) * 1_000) {
            return None;
        }
    }
    Some(hint)
}

/// Decide whether a pending session question (`Ask`) should be forwarded to
/// the Owner's Slack DM.
///
/// Both `Host` and `Steward` modes respect `cfg.forward_ask` and `cfg.presence_route`:
/// - Requires `connected`, a valid `owner_user_id`, and `cfg.forward_ask == true`.
/// - When `cfg.presence_route == false`: always forwards.
/// - When `cfg.presence_route == true`:
///   - If desktop presence is fresh (`Some(p)`): forwards ONLY when away or screen-locked
///     (never spams Slack while the Owner is actively using this Mac).
///   - If no desktop presence file exists (`None`, e.g. a headless remote Mac):
///     forwards in `Host` mode, stays quiet in `Steward` mode.
pub fn should_forward_ask(
    cfg: &SlackConfig,
    moss_mode: MossMode,
    connected: bool,
    presence: Option<&PresenceHint>,
) -> bool {
    if !connected || !cfg.forward_ask {
        return false;
    }
    let has_valid_owner = cfg
        .owner_user_id
        .as_deref()
        .is_some_and(is_valid_slack_user_id);
    if !has_valid_owner {
        return false;
    }
    if !cfg.presence_route {
        return true;
    }
    match presence {
        Some(p) => p.is_away_or_locked(),
        None => matches!(moss_mode, MossMode::Host),
    }
}

/// Truncate already-sanitized UTF-8 text to at most `max_chars` characters, appending `…` if cut.
fn clip_raw(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    let take = max_chars.saturating_sub(1);
    let mut out: String = text.chars().take(take).collect();
    out.push('…');
    out
}

/// Truncate UTF-8 text to at most `max_chars` characters, appending `…` if cut.
fn clip(text: &str, max_chars: usize) -> String {
    let clean = sanitize_outbound(text);
    clip_raw(&clean, max_chars)
}

/// Serialize a Moss reply button's `value` JSON while guaranteeing the final JSON
/// string is strictly `<= BUTTON_VALUE_MAX_BYTES` (2000 bytes) even under heavy JSON
/// escaping (`"`, `\`, control characters, or multi-byte UTF-8).
fn encode_reply_button_value(
    label: &str,
    safe_chat_key: &str,
    is_confirm: bool,
    proposal_id: Option<&str>,
) -> String {
    let clean_label = sanitize_outbound(label);
    let safe_proposal_id = proposal_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|id| clip(id, 120));

    let serialize_with = |lbl: &str, chat_key: &str, pid: Option<&str>| -> String {
        let mut value_obj = json!({
            "label": lbl,
            "chat_key": chat_key,
            "confirm": is_confirm,
        });
        if let Some(id) = pid {
            value_obj["proposal_id"] = json!(id);
        }
        serde_json::to_string(&value_obj).unwrap_or_default()
    };

    let initial_max = clean_label.chars().count().min(REPLY_BTN_VALUE_LABEL_MAX);
    let initial = serialize_with(
        &clip_raw(&clean_label, initial_max),
        safe_chat_key,
        safe_proposal_id.as_deref(),
    );
    if initial.len() <= BUTTON_VALUE_MAX_BYTES {
        return initial;
    }

    // Binary search for the largest non-empty clipped label whose serialized JSON fits <= 2000 bytes.
    let mut lo = 1usize;
    let mut hi = initial_max.saturating_sub(1);
    let mut best: Option<String> = None;
    while lo <= hi {
        let mid = lo + (hi - lo) / 2;
        let candidate = serialize_with(
            &clip_raw(&clean_label, mid),
            safe_chat_key,
            safe_proposal_id.as_deref(),
        );
        if candidate.len() <= BUTTON_VALUE_MAX_BYTES {
            best = Some(candidate);
            lo = mid + 1;
        } else if mid == 0 {
            break;
        } else {
            hi = mid - 1;
        }
    }
    if let Some(fitted) = best {
        return fitted;
    }

    // Extreme fallback: metadata alone exceeded 2000 bytes (e.g., heavily escaped chat_key).
    let minimal_label = clip_raw(&clean_label, 1);
    let mut ck_limit = safe_chat_key.chars().count().min(200);
    loop {
        let candidate = serialize_with(&minimal_label, &clip_raw(safe_chat_key, ck_limit), None);
        if candidate.len() <= BUTTON_VALUE_MAX_BYTES || ck_limit == 0 {
            return candidate;
        }
        ck_limit /= 2;
    }
}

fn session_label(ask: &Ask) -> String {
    let raw = ask
        .session_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| ask.session_id.chars().take(8).collect());
    sanitize_outbound(&raw)
}

/// Canonical redacted short title for `ask` (reused in the resolved receipt).
pub fn ask_card_header(ask: &Ask) -> String {
    ask_card_header_lang(ask, true)
}

/// Bilingual variant of [`ask_card_header`].
pub fn ask_card_header_lang(ask: &Ask, zh: bool) -> String {
    let who = scrub_internal_leaks_for_human(&session_label(ask));
    match ask.kind {
        Kind::Permission => {
            if zh {
                clip(&format!("💬 会话「{who}」等待权限确认"), HEADER_MAX)
            } else {
                clip(
                    &format!("💬 Session \"{who}\" is waiting for permission"),
                    HEADER_MAX,
                )
            }
        }
        Kind::Question => {
            if zh {
                clip(&format!("💬 会话「{who}」等你确认"), HEADER_MAX)
            } else {
                clip(&format!("💬 Session \"{who}\" has a question"), HEADER_MAX)
            }
        }
    }
}

fn ask_conversational_body(ask: &Ask, zh: bool) -> (String, bool) {
    let who = scrub_internal_leaks_for_human(&session_label(ask));
    match ask.kind {
        Kind::Permission => {
            let tool_name = ask.tool.as_ref().map(|t| t.name.as_str()).unwrap_or("Tool");
            let preview = ask.tool.as_ref().map(|t| t.preview.as_str()).unwrap_or("");
            let safe_tool = sanitize_outbound(tool_name);
            let safe_preview = clip(&clean_human_text(preview).replace("```", "'''"), 600);
            let body = if safe_preview.is_empty() {
                if zh {
                    format!("💬 会话「{who}」这边卡住等你确认：想执行 `{safe_tool}`，可以放行吗？")
                } else {
                    format!(
                        "💬 Session \"{who}\" is paused waiting for your go-ahead to run `{safe_tool}` — okay to proceed?"
                    )
                }
            } else if zh {
                format!(
                    "💬 会话「{who}」这边卡住等你确认：想执行 `{safe_tool}`：\n`{safe_preview}`"
                )
            } else {
                format!(
                    "💬 Session \"{who}\" is paused waiting for your go-ahead to run `{safe_tool}`:\n`{safe_preview}`"
                )
            };
            (body, false)
        }
        Kind::Question => {
            let questions = ask.questions.as_deref().unwrap_or_default();
            if questions.is_empty() {
                let text = if zh {
                    format!("💬 会话「{who}」这边卡住等你确认，方便的话回我一下怎么处理。")
                } else {
                    format!(
                        "💬 Session \"{who}\" is waiting for your input — reply whenever you have a moment."
                    )
                };
                return (text, false);
            }
            if questions.len() == 1 {
                let q = &questions[0];
                let fallback_q = if zh {
                    "等你确认"
                } else {
                    "waiting for your input"
                };
                let prompt = clean_human_text(
                    q.get("question")
                        .and_then(Value::as_str)
                        .unwrap_or(fallback_q),
                );
                let multi = q.get("multiSelect").and_then(Value::as_bool) == Some(true);
                let opts = extract_options(q);
                let mut body = if zh {
                    format!("💬 会话「{who}」这边卡住等你确认：{}", clip(&prompt, 1000))
                } else {
                    format!("💬 Session \"{who}\" is asking: {}", clip(&prompt, 1000))
                };
                if !opts.is_empty() {
                    if multi {
                        body.push_str(if zh {
                            "（可多选）"
                        } else {
                            " (multi-select)"
                        });
                    }
                    for (i, opt) in opts.iter().enumerate() {
                        let lbl = clip(&clean_human_text(&opt.label), 120);
                        let desc = clip(&clean_human_text(&opt.description), 200);
                        if desc.is_empty() {
                            body.push_str(&format!("\n{}. {lbl}", i + 1));
                        } else {
                            body.push_str(&format!("\n{}. {lbl} — {desc}", i + 1));
                        }
                    }
                }
                return (body, !opts.is_empty());
            }

            let mut body = if zh {
                format!(
                    "💬 会话「{who}」这边有 {} 个问题等你确认：",
                    questions.len()
                )
            } else {
                format!(
                    "💬 Session \"{who}\" has {} questions for you:",
                    questions.len()
                )
            };
            let mut has_opts = false;
            let fallback_q = if zh {
                "等你确认"
            } else {
                "waiting for your input"
            };
            for (qi, q) in questions.iter().enumerate() {
                let prompt = clean_human_text(
                    q.get("question")
                        .and_then(Value::as_str)
                        .unwrap_or(fallback_q),
                );
                let multi = q.get("multiSelect").and_then(Value::as_bool) == Some(true);
                let hint = if multi {
                    if zh {
                        "（可多选）"
                    } else {
                        " (multi-select)"
                    }
                } else {
                    ""
                };
                body.push_str(&format!("\n\n*{}. {}{hint}*", qi + 1, clip(&prompt, 400)));
                let opts = extract_options(q);
                if !opts.is_empty() {
                    has_opts = true;
                    for (oi, opt) in opts.iter().enumerate() {
                        let lbl = clip(&clean_human_text(&opt.label), 120);
                        let desc = clip(&clean_human_text(&opt.description), 160);
                        if desc.is_empty() {
                            body.push_str(&format!("\n  {}. {lbl}", oi + 1));
                        } else {
                            body.push_str(&format!("\n  {}. {lbl} — {desc}", oi + 1));
                        }
                    }
                }
            }
            (body, has_opts)
        }
    }
}

/// Fallback plain text (for Slack push notifications) paired with `render_ask_blocks`.
pub fn ask_fallback_text(ask: &Ask) -> String {
    ask_fallback_text_lang(ask, true)
}

/// Bilingual variant of [`ask_fallback_text`].
pub fn ask_fallback_text_lang(ask: &Ask, zh: bool) -> String {
    let (body, _) = ask_conversational_body(ask, zh);
    clip(&body, 200)
}

struct ParsedOption {
    label: String,
    description: String,
}

fn extract_options(q: &Value) -> Vec<ParsedOption> {
    q.get("options")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|o| {
            let label = o.get("label").and_then(Value::as_str)?.trim();
            if label.is_empty() {
                return None;
            }
            let description = o
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            Some(ParsedOption {
                label: label.to_string(),
                description: description.to_string(),
            })
        })
        .collect()
}

/// Render a clean conversational Slack message (1 natural `section` + 1 minimal
/// `context` footer, zero mechanical confirm buttons) for any [`Ask`].
pub fn render_ask_blocks(ask: &Ask) -> Vec<Value> {
    render_ask_blocks_lang(ask, true)
}

/// Bilingual variant of [`render_ask_blocks`].
pub fn render_ask_blocks_lang(ask: &Ask, zh: bool) -> Vec<Value> {
    let (body, has_options) = ask_conversational_body(ask, zh);
    let footer = match (has_options, zh) {
        (true, true) => PENDING_OPTIONS_FOOTER_ZH,
        (true, false) => PENDING_OPTIONS_FOOTER_EN,
        (false, true) => PENDING_FOOTER_ZH,
        (false, false) => PENDING_FOOTER_EN,
    };
    conversational_blocks(&body, footer)
}

/// Native Slack Modal JSON for `views.open` custom free-text reply.
pub fn render_custom_reply_modal(
    ask_id: &str,
    question_index: usize,
    question_prompt: &str,
    channel_id: &str,
    message_ts: &str,
) -> Value {
    render_custom_reply_modal_lang(
        ask_id,
        question_index,
        question_prompt,
        channel_id,
        message_ts,
        true,
    )
}

/// Bilingual variant of [`render_custom_reply_modal`].
pub fn render_custom_reply_modal_lang(
    ask_id: &str,
    question_index: usize,
    question_prompt: &str,
    channel_id: &str,
    message_ts: &str,
    zh: bool,
) -> Value {
    let metadata = json!({
        "ask_id": ask_id,
        "question_index": question_index,
        "channel_id": channel_id,
        "message_ts": message_ts
    })
    .to_string();

    let (title_txt, submit_txt, close_txt, label_txt, placeholder_txt) = if zh {
        (
            "自定义回复",
            "提交",
            "取消",
            "你的回答",
            "输入自定义说明或选项…",
        )
    } else {
        (
            "Custom Reply",
            "Submit",
            "Cancel",
            "Your answer",
            "Type your custom reply…",
        )
    };

    json!({
        "type": "modal",
        "callback_id": MODAL_CUSTOM_CALLBACK_ID,
        "private_metadata": metadata,
        "title": { "type": "plain_text", "text": title_txt, "emoji": true },
        "submit": { "type": "plain_text", "text": submit_txt, "emoji": true },
        "close": { "type": "plain_text", "text": close_txt, "emoji": true },
        "blocks": [
            {
                "type": "section",
                "text": {
                    "type": "mrkdwn",
                    "text": format!("*{}*", clip(question_prompt, 1500))
                }
            },
            {
                "type": "input",
                "block_id": MODAL_CUSTOM_BLOCK_ID,
                "label": { "type": "plain_text", "text": label_txt, "emoji": true },
                "element": {
                    "type": "plain_text_input",
                    "action_id": MODAL_CUSTOM_ACTION_ID,
                    "multiline": true,
                    "placeholder": { "type": "plain_text", "text": placeholder_txt }
                }
            }
        ]
    })
}

/// Resolution status rendered into read-only `chat.update` receipts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolvedStatus {
    AnsweredInSlack,
    AnsweredLocally,
    Expired,
    Denied,
    NotWaiting,
}

impl ResolvedStatus {
    fn footer_badge_lang(self, zh: bool) -> &'static str {
        match (self, zh) {
            (ResolvedStatus::AnsweredInSlack | ResolvedStatus::AnsweredLocally, true) => "已确认",
            (ResolvedStatus::AnsweredInSlack | ResolvedStatus::AnsweredLocally, false) => {
                "Confirmed"
            }
            (ResolvedStatus::Denied, true) => "已取消",
            (ResolvedStatus::Denied, false) => "Cancelled",
            (ResolvedStatus::Expired | ResolvedStatus::NotWaiting, true) => "已过期",
            (ResolvedStatus::Expired | ResolvedStatus::NotWaiting, false) => "Expired",
        }
    }
}

/// Render a clean settled conversational receipt (ZERO interactive elements)
/// used with `chat.update` once answered, resolved locally, or expired.
pub fn render_resolved_blocks(
    header: &str,
    selection_summary: &str,
    status: ResolvedStatus,
) -> Vec<Value> {
    render_resolved_blocks_lang(header, selection_summary, status, true)
}

/// Bilingual variant of [`render_resolved_blocks`].
pub fn render_resolved_blocks_lang(
    header: &str,
    selection_summary: &str,
    status: ResolvedStatus,
    zh: bool,
) -> Vec<Value> {
    let safe_header = clip(&clean_human_text(header), HEADER_MAX);
    let safe_summary = clip(&clean_human_text(selection_summary), SECTION_TEXT_MAX);
    let body = match (safe_header.is_empty(), safe_summary.is_empty()) {
        (false, false) => format!("{safe_header}\n{safe_summary}"),
        (false, true) => safe_header,
        (true, false) => safe_summary,
        (true, true) => if zh {
            "会话确认已更新"
        } else {
            "Session confirmation updated"
        }
        .to_string(),
    };
    conversational_blocks(&body, status.footer_badge_lang(zh))
}

/// Typed action parsed from a Slack `block_actions` or `view_submission` payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SlackAskAction {
    Permission {
        user_id: String,
        ask_id: String,
        allow: bool,
        channel_id: String,
        message_ts: String,
    },
    SingleButton {
        user_id: String,
        ask_id: String,
        option_index: usize,
        channel_id: String,
        message_ts: String,
    },
    FormSubmit {
        user_id: String,
        ask_id: String,
        /// `question_index -> selected option indices`.
        selections: BTreeMap<usize, Vec<usize>>,
        channel_id: String,
        message_ts: String,
    },
    OpenCustomModal {
        user_id: String,
        ask_id: String,
        question_index: usize,
        trigger_id: String,
        channel_id: String,
        message_ts: String,
    },
    CustomReplySubmit {
        user_id: String,
        ask_id: String,
        question_index: usize,
        text: String,
        channel_id: String,
        message_ts: String,
    },
    /// Radio/checkbox selection event before clicking Submit — ACK silently.
    StateChangeOnly { user_id: String },
}

/// Parse an interactive Socket Mode payload (`block_actions` or `view_submission`).
pub fn parse_interaction(payload: &Value) -> Result<SlackAskAction, String> {
    let kind = payload
        .get("type")
        .and_then(Value::as_str)
        .ok_or_else(|| "missing interaction payload type".to_string())?;
    let user_id = payload
        .get("user")
        .and_then(|u| u.get("id"))
        .and_then(Value::as_str)
        .ok_or_else(|| "missing interaction user.id".to_string())?
        .to_string();

    match kind {
        "block_actions" => {
            let action = payload
                .get("actions")
                .and_then(Value::as_array)
                .and_then(|arr| arr.first())
                .ok_or_else(|| "missing actions[0]".to_string())?;
            let action_id = action
                .get("action_id")
                .and_then(Value::as_str)
                .ok_or_else(|| "missing action_id".to_string())?;

            if action_id.starts_with(ACTION_RADIO_PREFIX)
                || action_id.starts_with(ACTION_CHECK_PREFIX)
            {
                return Ok(SlackAskAction::StateChangeOnly { user_id });
            }

            let channel_id = payload
                .get("channel")
                .and_then(|c| c.get("id"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            let message_ts = payload
                .get("message")
                .and_then(|m| m.get("ts"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            let value = action
                .get("value")
                .and_then(Value::as_str)
                .unwrap_or_default();

            if action_id == ACTION_PERM_ALLOW || action_id == ACTION_PERM_DENY {
                if value.is_empty() {
                    return Err("missing ask_id on permission button".into());
                }
                return Ok(SlackAskAction::Permission {
                    user_id,
                    ask_id: value.to_string(),
                    allow: action_id == ACTION_PERM_ALLOW,
                    channel_id,
                    message_ts,
                });
            }

            if action_id.starts_with(ACTION_PICK_PREFIX) {
                let (ask_id, opt_str) = value
                    .split_once(':')
                    .ok_or_else(|| "invalid pick button value".to_string())?;
                let option_index: usize = opt_str
                    .parse()
                    .map_err(|_| "invalid option index".to_string())?;
                return Ok(SlackAskAction::SingleButton {
                    user_id,
                    ask_id: ask_id.to_string(),
                    option_index,
                    channel_id,
                    message_ts,
                });
            }

            if action_id == ACTION_CUSTOM_MODAL {
                let trigger_id = payload
                    .get("trigger_id")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "missing trigger_id".to_string())?
                    .to_string();
                let (ask_id, qi_str) = value
                    .split_once(':')
                    .ok_or_else(|| "invalid custom modal button value".to_string())?;
                let question_index: usize = qi_str
                    .parse()
                    .map_err(|_| "invalid question index".to_string())?;
                return Ok(SlackAskAction::OpenCustomModal {
                    user_id,
                    ask_id: ask_id.to_string(),
                    question_index,
                    trigger_id,
                    channel_id,
                    message_ts,
                });
            }

            if action_id == ACTION_SUBMIT_FORM {
                if value.is_empty() {
                    return Err("missing ask_id on submit button".into());
                }
                let ask_id = value.to_string();
                let mut selections: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
                if let Some(state_values) = payload
                    .get("state")
                    .and_then(|s| s.get("values"))
                    .and_then(Value::as_object)
                {
                    let expected_prefix = format!("{BLOCK_QUESTION_PREFIX}{ask_id}:");
                    for (block_id, block_val) in state_values {
                        let Some(qi_str) = block_id.strip_prefix(&expected_prefix) else {
                            continue;
                        };
                        let Ok(qi) = qi_str.parse::<usize>() else {
                            continue;
                        };
                        let Some(actions_map) = block_val.as_object() else {
                            continue;
                        };
                        for (aid, state_obj) in actions_map {
                            if aid.starts_with(ACTION_RADIO_PREFIX) {
                                if let Some(v) = state_obj
                                    .get("selected_option")
                                    .and_then(|o| o.get("value"))
                                    .and_then(Value::as_str)
                                    .and_then(|s| s.parse::<usize>().ok())
                                {
                                    selections.insert(qi, vec![v]);
                                }
                            } else if aid.starts_with(ACTION_CHECK_PREFIX) {
                                if let Some(arr) =
                                    state_obj.get("selected_options").and_then(Value::as_array)
                                {
                                    let idxs: Vec<usize> = arr
                                        .iter()
                                        .filter_map(|o| {
                                            o.get("value")
                                                .and_then(Value::as_str)
                                                .and_then(|s| s.parse::<usize>().ok())
                                        })
                                        .collect();
                                    if !idxs.is_empty() {
                                        selections.insert(qi, idxs);
                                    }
                                }
                            }
                        }
                    }
                }
                return Ok(SlackAskAction::FormSubmit {
                    user_id,
                    ask_id,
                    selections,
                    channel_id,
                    message_ts,
                });
            }

            Err(format!("unsupported block action_id: {action_id}"))
        }
        "view_submission" => {
            let view = payload
                .get("view")
                .ok_or_else(|| "missing view in view_submission".to_string())?;
            let callback_id = view
                .get("callback_id")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if callback_id != MODAL_CUSTOM_CALLBACK_ID {
                return Err(format!("unsupported modal callback_id: {callback_id}"));
            }
            let meta_raw = view
                .get("private_metadata")
                .and_then(Value::as_str)
                .ok_or_else(|| "missing private_metadata".to_string())?;
            let meta: Value = serde_json::from_str(meta_raw)
                .map_err(|e| format!("invalid private_metadata JSON: {e}"))?;
            let ask_id = meta
                .get("ask_id")
                .and_then(Value::as_str)
                .ok_or_else(|| "missing ask_id in private_metadata".to_string())?
                .to_string();
            let question_index = meta
                .get("question_index")
                .and_then(Value::as_u64)
                .unwrap_or(0) as usize;
            let channel_id = meta
                .get("channel_id")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            let message_ts = meta
                .get("message_ts")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            let text = view
                .get("state")
                .and_then(|s| s.get("values"))
                .and_then(|v| v.get(MODAL_CUSTOM_BLOCK_ID))
                .and_then(|b| b.get(MODAL_CUSTOM_ACTION_ID))
                .and_then(|i| i.get("value"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "empty custom reply text".to_string())?
                .to_string();

            Ok(SlackAskAction::CustomReplySubmit {
                user_id,
                ask_id,
                question_index,
                text,
                channel_id,
                message_ts,
            })
        }
        other => Err(format!("unsupported interaction type: {other}")),
    }
}

/// Convert a parsed [`SlackAskAction`] + the target [`Ask`] into a validated
/// [`Answer`] (`by: By::Slack`), a human-readable summary string, and the
/// appropriate [`ResolvedStatus`] for `chat.update`.
pub fn build_ask_answer(
    ask: &Ask,
    action: &SlackAskAction,
) -> Result<(Answer, String, ResolvedStatus), String> {
    build_ask_answer_lang(ask, action, true)
}

/// Bilingual variant of [`build_ask_answer`].
pub fn build_ask_answer_lang(
    ask: &Ask,
    action: &SlackAskAction,
    zh: bool,
) -> Result<(Answer, String, ResolvedStatus), String> {
    match (ask.kind, action) {
        (Kind::Permission, SlackAskAction::Permission { allow, .. }) => {
            let tool = ask
                .tool
                .as_ref()
                .map(|t| format!("`{}`: {}", t.name, t.preview))
                .unwrap_or_default();
            let answer = Answer {
                schema: ask::SCHEMA,
                by: By::Slack,
                answers: None,
                behavior: Some(if *allow {
                    Behavior::Allow
                } else {
                    Behavior::Deny
                }),
                message: None,
            };
            let status = if *allow {
                ResolvedStatus::AnsweredInSlack
            } else {
                ResolvedStatus::Denied
            };
            Ok((answer, tool, status))
        }
        (Kind::Question, SlackAskAction::SingleButton { option_index, .. }) => {
            let questions = ask.questions.as_deref().unwrap_or_default();
            let q = questions
                .first()
                .ok_or_else(|| "ask has no questions".to_string())?;
            let q_text = q
                .get("question")
                .and_then(Value::as_str)
                .ok_or_else(|| "missing question text".to_string())?;
            let opts = extract_options(q);
            let chosen = opts
                .get(*option_index)
                .ok_or_else(|| "option index out of range".to_string())?;
            let mut map = BTreeMap::new();
            map.insert(q_text.to_string(), chosen.label.clone());
            let answer = Answer {
                schema: ask::SCHEMA,
                by: By::Slack,
                answers: Some(map),
                behavior: None,
                message: None,
            };
            let summary = if zh {
                format!("已选：*{}*", chosen.label)
            } else {
                format!("Selected: *{}*", chosen.label)
            };
            Ok((answer, summary, ResolvedStatus::AnsweredInSlack))
        }
        (Kind::Question, SlackAskAction::FormSubmit { selections, .. }) => {
            let questions = ask.questions.as_deref().unwrap_or_default();
            if questions.is_empty() {
                return Err("ask has no questions".into());
            }
            let mut map = BTreeMap::new();
            let mut summary_lines = Vec::new();
            for (qi, q) in questions.iter().enumerate() {
                let q_text = q
                    .get("question")
                    .and_then(Value::as_str)
                    .ok_or_else(|| format!("question {qi} missing text"))?;
                let opts = extract_options(q);
                let picked_idxs = selections
                    .get(&qi)
                    .filter(|v| !v.is_empty())
                    .ok_or_else(|| format!("question {} has no selection", qi + 1))?;
                let labels: Vec<String> = picked_idxs
                    .iter()
                    .filter_map(|&idx| opts.get(idx).map(|o| o.label.clone()))
                    .collect();
                if labels.is_empty() {
                    return Err(format!("question {} selection out of range", qi + 1));
                }
                let joined = labels.join(", ");
                summary_lines.push(if questions.len() > 1 {
                    format!("{}. *{}*", qi + 1, joined)
                } else if zh {
                    format!("已选：*{joined}*")
                } else {
                    format!("Selected: *{joined}*")
                });
                map.insert(q_text.to_string(), joined);
            }
            let answer = Answer {
                schema: ask::SCHEMA,
                by: By::Slack,
                answers: Some(map),
                behavior: None,
                message: None,
            };
            Ok((
                answer,
                summary_lines.join("\n"),
                ResolvedStatus::AnsweredInSlack,
            ))
        }
        (
            Kind::Question,
            SlackAskAction::CustomReplySubmit {
                question_index,
                text,
                ..
            },
        ) => {
            let questions = ask.questions.as_deref().unwrap_or_default();
            let q = questions
                .get(*question_index)
                .ok_or_else(|| "question index out of range".to_string())?;
            let q_text = q
                .get("question")
                .and_then(Value::as_str)
                .ok_or_else(|| "missing question text".to_string())?;
            let mut map = BTreeMap::new();
            map.insert(q_text.to_string(), text.clone());
            let answer = Answer {
                schema: ask::SCHEMA,
                by: By::Slack,
                answers: Some(map),
                behavior: None,
                message: None,
            };
            let summary = if zh {
                format!("自定义回复：{text}")
            } else {
                format!("Custom reply: {text}")
            };
            Ok((answer, summary, ResolvedStatus::AnsweredInSlack))
        }
        _ => Err("action does not match ask kind".into()),
    }
}

/// Append Slack Block Kit blocks translating Moss reply markers (`[[sessions:]]`,
/// `[[buttons:]]`, `[[confirm:]]`) onto `blocks`, staying strictly within
/// [`SLACK_MAX_BLOCKS_PER_MSG`] (50 blocks).
///
/// - `line.sessions` -> compact `context` block listing referenced sessions & states,
///   resolving each slot ID through `session_names` to its human-readable display name
///   and falling back to an 8-char prefix (`slot_id.chars().take(8)`) so raw 26-char
///   ULIDs are never rendered to Slack users.
/// - `line.buttons` / `line.proposals` -> interactive `actions` blocks (<= 5 buttons each):
///   - Labels matching a proposal's `yes` use `ACTION_REPLY_CONFIRM_PREFIX` with
///     `style: "danger"` for destructive actions (`purge`, `purge-archived`, `end`)
///     and `style: "primary"` for all other consent actions.
///   - Regular buttons use `ACTION_REPLY_BTN_PREFIX` with neutral styling.
///   - Button display text is sanitized and clipped to `BUTTON_TEXT_MAX` (75 chars).
pub fn append_reply_marker_blocks(
    blocks: &mut Vec<Value>,
    line: &chat::Line,
    target_chat_key: &str,
    session_names: &std::collections::HashMap<String, String>,
) {
    append_reply_marker_blocks_lang(blocks, line, target_chat_key, session_names, true);
}

/// Bilingual variant of [`append_reply_marker_blocks`].
pub fn append_reply_marker_blocks_lang(
    blocks: &mut Vec<Value>,
    line: &chat::Line,
    target_chat_key: &str,
    session_names: &std::collections::HashMap<String, String>,
    zh: bool,
) {
    if blocks.len() >= SLACK_MAX_BLOCKS_PER_MSG {
        return;
    }

    if !line.sessions.is_empty() {
        let parts: Vec<String> = line
            .sessions
            .iter()
            .map(|slot_id| {
                let raw_label = session_names
                    .get(slot_id)
                    .map(|n| n.trim())
                    .filter(|n| !n.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| slot_id.trim().chars().take(8).collect());
                let safe_label = sanitize_outbound(&raw_label)
                    .replace('`', "'")
                    .replace(['\r', '\n'], " ");
                match line.session_states.get(slot_id) {
                    Some(state) if !state.trim().is_empty() => {
                        format!("`{safe_label}` ({})", sanitize_outbound(state.trim()))
                    }
                    _ => format!("`{safe_label}`"),
                }
            })
            .collect();
        let sessions_prefix = if zh { "*会话*:" } else { "*Sessions*:" };
        blocks.push(json!({
            "type": "context",
            "elements": [{
                "type": "mrkdwn",
                "text": clip(&format!("{sessions_prefix} {}", parts.join("  ·  ")), SECTION_TEXT_MAX)
            }]
        }));
    }

    // Collect unique button labels from `line.buttons` plus any proposal `yes` labels
    // not already present in `line.buttons`.
    let mut labels: Vec<&str> = Vec::new();
    for b in &line.buttons {
        let trimmed = b.trim();
        if !trimmed.is_empty() && !labels.contains(&trimmed) {
            labels.push(trimmed);
        }
    }
    for p in &line.proposals {
        for y in &p.yes {
            let trimmed = y.trim();
            if !trimmed.is_empty() && !labels.contains(&trimmed) {
                labels.push(trimmed);
            }
        }
    }

    if labels.is_empty() {
        return;
    }

    let safe_chat_key = clip(target_chat_key, 200);
    let mut button_elements: Vec<Value> = Vec::with_capacity(labels.len());

    for (idx, label) in labels.into_iter().enumerate() {
        let matching_proposals: Vec<&chat::Proposal> = line
            .proposals
            .iter()
            .filter(|p| p.yes.iter().any(|y| y.trim() == label))
            .collect();
        let is_confirm = !matching_proposals.is_empty();
        let is_destructive = matching_proposals
            .iter()
            .any(|p| matches!(p.action.as_str(), "purge" | "purge-archived" | "end"));

        let display_text = clip(label, BUTTON_TEXT_MAX);
        if display_text.trim().is_empty() {
            continue;
        }
        let proposal_id = is_confirm.then_some(line.id.as_str());
        let encoded_value =
            encode_reply_button_value(label, &safe_chat_key, is_confirm, proposal_id);

        let action_id = if is_confirm {
            format!("{ACTION_REPLY_CONFIRM_PREFIX}{idx}")
        } else {
            format!("{ACTION_REPLY_BTN_PREFIX}{idx}")
        };
        let mut btn = json!({
            "type": "button",
            "text": {
                "type": "plain_text",
                "text": display_text,
                "emoji": true
            },
            "action_id": action_id,
            "value": encoded_value
        });
        if is_confirm {
            btn["style"] = json!(if is_destructive { "danger" } else { "primary" });
        }
        button_elements.push(btn);
    }

    for (chunk_idx, chunk) in button_elements
        .chunks(MAX_BUTTONS_PER_ACTIONS_BLOCK)
        .enumerate()
    {
        if blocks.len() >= SLACK_MAX_BLOCKS_PER_MSG {
            break;
        }
        let block_id = if line.id.trim().is_empty() {
            format!("moss_reply_actions:{chunk_idx}")
        } else {
            format!("moss_reply_actions:{}:{chunk_idx}", clip(&line.id, 120))
        };
        blocks.push(json!({
            "type": "actions",
            "block_id": block_id,
            "elements": chunk
        }));
    }
}

/// Parsed click on a translated Moss reply button (`[[buttons:]]` or `[[confirm:]]`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlackReplyButtonAction {
    pub user_id: String,
    pub channel_id: String,
    pub message_ts: String,
    pub thread_ts: Option<String>,
    pub label: String,
    pub chat_key: String,
    pub is_confirm: bool,
    pub proposal_id: Option<String>,
    pub is_ext_shared_channel: bool,
}

/// Parse a Slack `block_actions` payload if it originated from a Moss reply button
/// (`moss_reply_btn:*` or `moss_reply_confirm:*`).
///
/// Returns:
/// - `Ok(Some(action))` for a valid Moss reply button click.
/// - `Ok(None)` for non-reply interactions (Ask cards, modals, radio/checkbox state updates).
/// - `Err(...)` when the payload carries a Moss reply button `action_id` but is malformed.
pub fn parse_reply_button_interaction(
    payload: &Value,
) -> Result<Option<SlackReplyButtonAction>, String> {
    if payload.get("type").and_then(Value::as_str) != Some("block_actions") {
        return Ok(None);
    }
    let Some(action) = payload
        .get("actions")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
    else {
        return Ok(None);
    };
    let Some(action_id) = action.get("action_id").and_then(Value::as_str) else {
        return Ok(None);
    };

    let prefix_confirm = if action_id.starts_with(ACTION_REPLY_CONFIRM_PREFIX) {
        true
    } else if action_id.starts_with(ACTION_REPLY_BTN_PREFIX) {
        false
    } else {
        return Ok(None);
    };

    let user_id = payload
        .get("user")
        .and_then(|u| u.get("id"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "missing interaction user.id".to_string())?
        .to_string();
    let channel_id = payload
        .get("channel")
        .and_then(|c| c.get("id"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let message_ts = payload
        .get("message")
        .and_then(|m| m.get("ts"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let thread_ts = payload
        .get("message")
        .and_then(|m| m.get("thread_ts"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let raw_value = action
        .get("value")
        .and_then(Value::as_str)
        .ok_or_else(|| "missing reply button value".to_string())?;
    let parsed: Value = serde_json::from_str(raw_value)
        .map_err(|e| format!("invalid reply button value JSON: {e}"))?;

    let label = parsed
        .get("label")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "missing label in reply button value".to_string())?
        .to_string();
    let chat_key = parsed
        .get("chat_key")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let json_confirm = parsed
        .get("confirm")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let proposal_id = parsed
        .get("proposal_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let is_ext_shared_channel = payload
        .get("is_ext_shared_channel")
        .and_then(Value::as_bool)
        .unwrap_or(false)
        || payload
            .get("channel")
            .and_then(|c| c.get("is_ext_shared"))
            .and_then(Value::as_bool)
            .unwrap_or(false);

    Ok(Some(SlackReplyButtonAction {
        user_id,
        channel_id,
        message_ts,
        thread_ts,
        label,
        chat_key,
        // Fail-closed: if either action_id prefix or payload claims confirm, treat as confirm.
        is_confirm: prefix_confirm || json_confirm,
        proposal_id,
        is_ext_shared_channel,
    }))
}

// ---------------------------------------------------------------- Skill Proposal Diff Approval Cards

/// Parsed click on a Slack Skill Proposal Diff approval/rejection button
/// (`moss_skill_approve:<proposal_id>` or `moss_skill_reject:<proposal_id>`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlackSkillAction {
    pub proposal_id: String,
    pub expected_content_sha256: Option<String>,
    pub approve: bool,
    pub user_id: String,
    pub channel_id: String,
    pub message_ts: String,
    pub is_ext_shared_channel: bool,
}

fn skill_conversational_body(proposal: &crate::skills_user::SkillProposal, zh: bool) -> String {
    use crate::skills_user::GuardVerdict;

    let safe_skill = clip(&clean_human_text(&proposal.skill_name), 120);
    let safe_summary = clip(&clean_human_text(&proposal.summary), 400);
    let mut body = if safe_summary.is_empty() {
        if zh {
            format!("📝 我把这套做法整理成了可复用技能「{safe_skill}」。要保存下来以后直接用吗？")
        } else {
            format!(
                "📝 I packaged this workflow as a reusable skill \"{safe_skill}\". Want to save it for next time?"
            )
        }
    } else if zh {
        format!(
            "📝 我把这套做法整理成了可复用技能「{safe_skill}」：{safe_summary}。要保存下来以后直接用吗？"
        )
    } else {
        format!(
            "📝 I packaged this workflow as a reusable skill \"{safe_skill}\": {safe_summary}. Want to save it for next time?"
        )
    };
    if proposal.guard.verdict != GuardVerdict::Safe && !proposal.guard.findings.is_empty() {
        let notes: Vec<String> = proposal
            .guard
            .findings
            .iter()
            .take(2)
            .map(|f| clip(&clean_human_text(&f.detail), 140))
            .filter(|s| !s.is_empty())
            .collect();
        if !notes.is_empty() {
            if zh {
                body.push_str(&format!("\n⚠️ 顺便提醒：{}", notes.join("；")));
            } else {
                body.push_str(&format!("\n⚠️ Heads up: {}", notes.join("; ")));
            }
        }
    }
    body
}

/// Fallback plain text (for Slack push notifications) paired with
/// [`render_skill_proposal_blocks`].
pub fn skill_proposal_fallback_text(proposal: &crate::skills_user::SkillProposal) -> String {
    skill_proposal_fallback_text_lang(proposal, true)
}

/// Bilingual variant of [`skill_proposal_fallback_text`].
pub fn skill_proposal_fallback_text_lang(
    proposal: &crate::skills_user::SkillProposal,
    zh: bool,
) -> String {
    clip(&skill_conversational_body(proposal, zh), 200)
}

/// Render a clean conversational Slack message (1 natural `section` + 1 minimal
/// `context` footer, zero mechanical confirm buttons) for a pending
/// [`crate::skills_user::SkillProposal`].
pub fn render_skill_proposal_blocks(proposal: &crate::skills_user::SkillProposal) -> Vec<Value> {
    render_skill_proposal_blocks_lang(proposal, true)
}

/// Bilingual variant of [`render_skill_proposal_blocks`].
pub fn render_skill_proposal_blocks_lang(
    proposal: &crate::skills_user::SkillProposal,
    zh: bool,
) -> Vec<Value> {
    let footer = if zh {
        PENDING_FOOTER_ZH
    } else {
        PENDING_FOOTER_EN
    };
    conversational_blocks(&skill_conversational_body(proposal, zh), footer)
}

/// Render a clean settled conversational receipt (ZERO interactive elements)
/// replacing a skill proposal message via `chat.update`.
pub fn render_skill_resolved_blocks(skill_name: &str, approved: bool, actor: &str) -> Vec<Value> {
    render_skill_resolved_blocks_lang(skill_name, approved, actor, true)
}

/// Bilingual variant of [`render_skill_resolved_blocks`].
pub fn render_skill_resolved_blocks_lang(
    skill_name: &str,
    approved: bool,
    _actor: &str,
    zh: bool,
) -> Vec<Value> {
    let safe_skill = clip(&clean_human_text(skill_name), 120);
    let body = if zh {
        format!("📝 可复用技能「{safe_skill}」")
    } else {
        format!("📝 Reusable skill \"{safe_skill}\"")
    };
    let footer = match (approved, zh) {
        (true, true) => "已确认",
        (true, false) => "Confirmed",
        (false, true) => "已取消",
        (false, false) => "Cancelled",
    };
    conversational_blocks(&body, footer)
}

/// Standalone parser for Slack Skill Proposal approval/rejection `block_actions`
/// payloads (`moss_skill_approve:*` / `moss_skill_reject:*`).
///
/// Returns:
/// - `Ok(Some(action))` for a valid skill approve/reject click.
/// - `Ok(None)` for unrelated interactions (Ask cards, reply buttons, modals).
/// - `Err(...)` if the payload carries a skill approval `action_id` but is malformed.
pub fn parse_skill_approval_interaction(
    payload: &Value,
) -> Result<Option<SlackSkillAction>, String> {
    if payload.get("type").and_then(Value::as_str) != Some("block_actions") {
        return Ok(None);
    }
    let Some(action) = payload
        .get("actions")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
    else {
        return Ok(None);
    };
    let Some(action_id) = action.get("action_id").and_then(Value::as_str) else {
        return Ok(None);
    };

    let (approve, suffix) = if let Some(rest) = action_id.strip_prefix(ACTION_SKILL_APPROVE_PREFIX)
    {
        (true, rest.trim())
    } else if let Some(rest) = action_id.strip_prefix(ACTION_SKILL_REJECT_PREFIX) {
        (false, rest.trim())
    } else {
        return Ok(None);
    };

    let user_id = payload
        .get("user")
        .and_then(|u| u.get("id"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "missing interaction user.id".to_string())?
        .to_string();
    let channel_id = payload
        .get("channel")
        .and_then(|c| c.get("id"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let message_ts = payload
        .get("message")
        .and_then(|m| m.get("ts"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();

    let raw_value = action
        .get("value")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default();
    let (value_id, expected_content_sha256) =
        if let Some((id_part, sha_part)) = raw_value.split_once(':') {
            let id_part = id_part.trim();
            let sha_part = sha_part.trim();
            if sha_part.len() != 64 || !sha_part.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err("invalid content_sha256 digest in skill action value".to_string());
            }
            (id_part, Some(sha_part.to_ascii_lowercase()))
        } else {
            (raw_value, None)
        };
    if !suffix.is_empty() && !value_id.is_empty() && suffix != value_id {
        return Err("mismatched proposal_id between action_id and value".to_string());
    }
    let raw_id = if !value_id.is_empty() {
        value_id
    } else {
        suffix
    };
    let proposal_id = crate::skills_user::validate_proposal_id(raw_id)
        .map_err(|e| format!("invalid skill proposal_id: {e}"))?
        .to_string();

    let is_ext_shared_channel = payload
        .get("is_ext_shared_channel")
        .and_then(Value::as_bool)
        .unwrap_or(false)
        || payload
            .get("channel")
            .and_then(|c| c.get("is_ext_shared"))
            .and_then(Value::as_bool)
            .unwrap_or(false);

    Ok(Some(SlackSkillAction {
        proposal_id,
        expected_content_sha256,
        approve,
        user_id,
        channel_id,
        message_ts,
        is_ext_shared_channel,
    }))
}

// ---------------------------------------------------------------- Single-Turn Step-Up Approval Cards

/// Parsed click on a Slack Step-Up approval/denial button
/// (`moss_stepup_approve:<id>:<sha16>` or `moss_stepup_deny:<id>:<sha16>`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepUpInteraction {
    pub request_id: String,
    pub digest_prefix: String,
    pub approve: bool,
    pub user_id: String,
    pub channel_id: Option<String>,
    pub message_ts: Option<String>,
    pub is_ext_shared_channel: bool,
}

/// Translate a raw technical Step-Up `action_summary` into a concise,
/// human-readable description (keeping secrets strictly redacted).
fn humanize_step_up_summary(
    kind: crate::slack::step_up::StepUpActionKind,
    raw: &str,
    zh: bool,
) -> (String, Option<String>) {
    use crate::slack::step_up::StepUpActionKind;
    let clean = sanitize_outbound(raw.trim()).replace("```", "'''");
    if clean.is_empty() {
        return (kind.label(zh).to_string(), None);
    }

    // `moss act <subcmd> ...` (either from daemon Hands or shell wrapper)
    let act_rest = clean
        .strip_prefix("moss act:")
        .or_else(|| clean.strip_prefix("moss act"))
        .map(str::trim)
        .map(|s| s.strip_prefix("cc-moss moss act").unwrap_or(s).trim());
    if let Some(rest) = act_rest {
        let mut parts = rest.split_whitespace();
        let sub = parts.next().unwrap_or("");
        let a1 = parts.next();
        let a2 = parts.next();
        let headline = if zh {
            match sub {
                "team-parent" => match (a1, a2) {
                    (Some(s), Some(p)) => format!("调整会话 `{s}` 的直属上级为 `{p}`"),
                    _ => "调整会话的组织直属上级".to_string(),
                },
                "team-handoff" => match (a1, a2) {
                    (Some(old), Some(new)) => {
                        format!("交接替换会话 `{old}` → `{new}`（同步继承下级）")
                    }
                    _ => "执行会话交接替换".to_string(),
                },
                "team-enroll" => match a1 {
                    Some(s) => format!("收编游离会话 `{s}` 加入组织架构"),
                    None => "收编会话加入组织架构".to_string(),
                },
                "team-unenroll" => match a1 {
                    Some(s) => format!("将会话 `{s}` 移出组织架构"),
                    None => "将会话移出组织架构".to_string(),
                },
                "team-role" => match a1 {
                    Some(s) => format!("修改会话 `{s}` 的组织角色"),
                    None => "修改会话的组织角色".to_string(),
                },
                "team-group" => match a1 {
                    Some(s) => format!("修改会话 `{s}` 的项目编队"),
                    None => "修改会话的项目编队".to_string(),
                },
                "team-link" => match (a1, a2) {
                    (Some(a), Some(b)) => format!("建立 `{a}` 与 `{b}` 的平级协作连线"),
                    _ => "建立会话平级协作连线".to_string(),
                },
                "team-unlink" => match (a1, a2) {
                    (Some(a), Some(b)) => format!("取消 `{a}` 与 `{b}` 的协作连线"),
                    _ => "取消会话协作连线".to_string(),
                },
                "send" => match a1 {
                    Some(s) => format!("向会话 `{s}` 发送一条消息"),
                    None => "向其他会话发送消息".to_string(),
                },
                "new" => "新建一个工作会话".to_string(),
                "end" => match a1 {
                    Some(s) => format!("结束运行中的会话 `{s}`"),
                    None => "结束会话".to_string(),
                },
                "archive" => match a1 {
                    Some(s) => format!("归档会话 `{s}`"),
                    None => "归档会话".to_string(),
                },
                "restore" => match a1 {
                    Some(s) => format!("恢复已中断的会话 `{s}`"),
                    None => "恢复会话".to_string(),
                },
                "restart" => match a1 {
                    Some(s) => format!("重启会话 `{s}`"),
                    None => "重启会话".to_string(),
                },
                _ => format!("执行会话管理操作（`{sub}`）"),
            }
        } else {
            match sub {
                "team-parent" => match (a1, a2) {
                    (Some(s), Some(p)) => format!("reparent session `{s}` under `{p}`"),
                    _ => "update a session's parent".to_string(),
                },
                "team-handoff" => match (a1, a2) {
                    (Some(old), Some(new)) => format!("hand off session `{old}` to `{new}`"),
                    _ => "hand off a session".to_string(),
                },
                "team-enroll" => match a1 {
                    Some(s) => format!("enroll session `{s}` into the team"),
                    None => "enroll a session into the team".to_string(),
                },
                "team-unenroll" => match a1 {
                    Some(s) => format!("remove session `{s}` from the team"),
                    None => "remove a session from the team".to_string(),
                },
                "team-role" => match a1 {
                    Some(s) => format!("update role for session `{s}`"),
                    None => "update a session's role".to_string(),
                },
                "team-group" => match a1 {
                    Some(s) => format!("update group for session `{s}`"),
                    None => "update a session's group".to_string(),
                },
                "team-link" => match (a1, a2) {
                    (Some(a), Some(b)) => format!("link `{a}` and `{b}` as peers"),
                    _ => "link two sessions as peers".to_string(),
                },
                "team-unlink" => match (a1, a2) {
                    (Some(a), Some(b)) => format!("unlink `{a}` and `{b}`"),
                    _ => "unlink two sessions".to_string(),
                },
                "send" => match a1 {
                    Some(s) => format!("send a message to session `{s}`"),
                    None => "send a message to another session".to_string(),
                },
                "new" => "start a new working session".to_string(),
                "end" => match a1 {
                    Some(s) => format!("end running session `{s}`"),
                    None => "end a running session".to_string(),
                },
                "archive" => match a1 {
                    Some(s) => format!("archive session `{s}`"),
                    None => "archive a session".to_string(),
                },
                "restore" => match a1 {
                    Some(s) => format!("restore interrupted session `{s}`"),
                    None => "restore an interrupted session".to_string(),
                },
                "restart" => match a1 {
                    Some(s) => format!("restart session `{s}`"),
                    None => "restart a session".to_string(),
                },
                _ => format!("run session action (`{sub}`)"),
            }
        };
        let detail = if rest.chars().count() > 140 {
            Some(clip_raw(rest, 140))
        } else {
            None
        };
        return (headline, detail);
    }

    if let Some(rest) = clean.strip_prefix("moss deliver:") {
        let rest = rest.trim();
        let label = if zh {
            "向 Slack 发送文件或图片"
        } else {
            "send a file or image to Slack"
        };
        return (label.to_string(), Some(clip_raw(rest, 120)));
    }

    if kind == StepUpActionKind::SensitiveWrite {
        let target = match clean.split_once(' ') {
            Some((head, rest))
                if !head.contains('/')
                    && (matches!(
                        head,
                        "Write"
                            | "Edit"
                            | "MultiEdit"
                            | "NotebookEdit"
                            | "write_file"
                            | "edit_file"
                            | "replace_file_content"
                            | "multi_replace_file_content"
                    ) || rest.trim().contains('/')) =>
            {
                rest.trim()
            }
            _ => clean.as_str(),
        };
        return (humanize_sensitive_write_target(target, zh), None);
    }

    // Shell commands (`run_command: ...` / `Bash: ...`): strip tool prefix and show clean 1-line summary.
    let shell_body = clean
        .strip_prefix("run_command:")
        .or_else(|| clean.strip_prefix("Bash:"))
        .or_else(|| clean.strip_prefix("Monitor:"))
        .map(str::trim);
    if let Some(cmd) = shell_body {
        let first_line = cmd.lines().next().unwrap_or(cmd).trim();
        let first_pipe = first_line.split('|').next().unwrap_or(first_line).trim();
        let headline = if zh {
            if first_pipe.starts_with("cc-moss ") {
                format!("执行 `cc-moss` 命令：`{}`", clip_raw(first_pipe, 72))
            } else {
                format!("执行本机终端命令：`{}`", clip_raw(first_pipe, 72))
            }
        } else if first_pipe.starts_with("cc-moss ") {
            format!("run `cc-moss` command: `{}`", clip_raw(first_pipe, 72))
        } else {
            format!("run local command: `{}`", clip_raw(first_pipe, 72))
        };
        let detail =
            (first_line != first_pipe || cmd.contains('\n')).then(|| clip_raw(first_line, 120));
        return (headline, detail);
    }

    (clip_raw(&clean, 140), None)
}

/// Turn a raw `SensitiveWrite` target path into a business-meaningful human
/// description, avoiding raw home paths, internal persona filenames, or opaque
/// bare filenames like `2026-12-17.md`.
fn humanize_sensitive_write_target(raw_target: &str, zh: bool) -> String {
    let trimmed = raw_target
        .trim()
        .trim_matches(|c: char| matches!(c, '`' | '"' | '\''))
        .replace('\\', "/");
    if trimmed.is_empty() || trimmed == "<unknown>" {
        return if zh {
            "修改本地文件".to_string()
        } else {
            "edit a local file".to_string()
        };
    }

    let is_abs = trimmed.starts_with('/');
    let segments: Vec<&str> = trimmed
        .split('/')
        .filter(|s| !s.is_empty() && *s != ".")
        .collect();
    if segments.is_empty() {
        return if zh {
            "修改本地文件".to_string()
        } else {
            "edit a local file".to_string()
        };
    }
    let lower: Vec<String> = segments.iter().map(|s| s.to_ascii_lowercase()).collect();

    // 1. Moss persona / long-term memory files.
    if let Some(last) = lower.last().map(String::as_str) {
        if matches!(
            last,
            "memory.md"
                | "user.md"
                | "soul.md"
                | "identity.md"
                | "persona_dials.md"
                | "security.md"
                | "heartbeat.md"
        ) {
            return if zh {
                "更新长期记忆或沟通偏好".to_string()
            } else {
                "update long-term memory or preferences".to_string()
            };
        }
    }

    // 2. User-owned reusable skills (`.../skills-user/<name>/...`).
    if let Some(idx) = lower.iter().position(|s| s == "skills-user") {
        if let Some(skill_name) = segments.get(idx + 1).filter(|s| !s.starts_with('.')) {
            let safe_name = clip_raw(&clean_human_text(skill_name).replace('`', "'"), 64);
            if !safe_name.is_empty() {
                return if zh {
                    format!("修改常用技能 `{safe_name}`")
                } else {
                    format!("update reusable skill `{safe_name}`")
                };
            }
        }
        return if zh {
            "修改常用技能".to_string()
        } else {
            "update a reusable skill".to_string()
        };
    }

    // 3. Known Moss working directories (`journal/`, `memory/`, `threads/`, `todos/`,
    //    `contacts/`, `drafts/`). Avoid misclassifying code source directories like
    //    `my-app/src/memory/pool.rs` unless rooted under a `moss` home directory.
    let dir_part = &lower[..lower.len().saturating_sub(1)];
    let moss_idx = dir_part.iter().rposition(|s| s == "moss" || s == "cc-moss");
    let search_slice: &[String] = match moss_idx {
        Some(idx) => &dir_part[idx + 1..],
        None => dir_part,
    };
    const CODE_DIR_MARKERS: &[&str] = &["src", "crates", "packages", "pkg", "lib", "cmd"];
    let mut saw_code_dir = false;
    for seg in search_slice {
        if moss_idx.is_none() && CODE_DIR_MARKERS.contains(&seg.as_str()) {
            saw_code_dir = true;
            continue;
        }
        if saw_code_dir {
            continue;
        }
        let mapped = match seg.as_str() {
            "journal" => Some(("更新今日工作备忘", "update today's working notes")),
            "memory" => Some(("更新工作笔记", "update working notes")),
            "threads" => Some(("更新当前话题记录", "update thread notes")),
            "todos" => Some(("更新待办清单", "update to-do items")),
            "contacts" => Some(("更新同事档案", "update colleague notes")),
            "drafts" => Some(("整理待交付文档草稿", "update a deliverable draft")),
            _ => None,
        };
        if let Some((zh_txt, en_txt)) = mapped {
            return if zh { zh_txt } else { en_txt }.to_string();
        }
    }

    // 4. Generic project/repo path: strip `/Users/<user>/...` or `/home/<user>/...` and
    //    common workspace container directories, keeping a meaningful 2–3 segment relative path.
    const WORKSPACE_ROOTS: &[&str] = &[
        "documents",
        "desktop",
        "downloads",
        "projects",
        "project",
        "workspace",
        "workspaces",
        "work",
        "repos",
        "repo",
        "code",
        "dev",
        "github",
        "git",
    ];
    let mut tail = &segments[..];
    if is_abs {
        if tail.len() >= 2
            && (tail[0].eq_ignore_ascii_case("users") || tail[0].eq_ignore_ascii_case("home"))
        {
            tail = &tail[2..];
        } else if tail.len() >= 2 && tail[0].eq_ignore_ascii_case("private") {
            tail = &tail[1..];
        }
    } else if tail.first() == Some(&"~") {
        tail = &tail[1..];
    }
    while tail.len() > 2
        && WORKSPACE_ROOTS
            .iter()
            .any(|root| tail[0].eq_ignore_ascii_case(root))
    {
        tail = &tail[1..];
    }
    if tail.len() > 3 {
        tail = &tail[tail.len() - 3..];
    }
    if tail.is_empty() {
        tail = &segments[segments.len().saturating_sub(1)..];
    }
    let rel = clip_raw(&tail.join("/").replace('`', "'"), 80);
    if zh {
        format!("修改项目文件 `{rel}`")
    } else {
        format!("edit project file `{rel}`")
    }
}

/// Translate raw internal taint source tags into plain explanations.
fn humanize_taint_source(raw: &str, zh: bool) -> String {
    let clean = sanitize_outbound(raw.trim());
    if clean.is_empty() {
        return String::new();
    }
    if clean == "slack:attachment" || clean.starts_with("slack:attachment:") {
        return if zh {
            "消息包含图片或文件附件"
        } else {
            "triggered by a message with file attachments"
        }
        .to_string();
    }
    if clean.starts_with("enrolled_delegation:") {
        return if zh {
            "来自团队协作会话的进展汇报"
        } else {
            "from a teammate session update"
        }
        .to_string();
    }
    if clean.starts_with("enrolled_session:") {
        return if zh {
            "来自本机协作会话"
        } else {
            "from a local teammate session"
        }
        .to_string();
    }
    if clean.starts_with("delegation:") {
        return if zh {
            "来自派发任务的会话汇报"
        } else {
            "from a delegated task update"
        }
        .to_string();
    }
    if clean.starts_with("cron:") || clean.starts_with("proactive:") {
        return if zh {
            "来自后台巡检任务"
        } else {
            "from a background task"
        }
        .to_string();
    }
    if clean.starts_with("team-transfer:") {
        return if zh {
            "来自其他协作会话的组织调整申请"
        } else {
            "requested by another working session"
        }
        .to_string();
    }
    if clean.starts_with("team-handoff-request:") {
        return if zh {
            "来自其他协作会话的会话交接申请"
        } else {
            "session handoff requested by another session"
        }
        .to_string();
    }
    if clean.starts_with("slack:channel_meta:") {
        return if zh {
            "包含群组话题或公告信息"
        } else {
            "includes channel topic or description context"
        }
        .to_string();
    }
    if clean.starts_with("slack:thread_history:") || clean.starts_with("slack:channel_history:") {
        return if zh {
            "包含群聊历史消息上下文"
        } else {
            "includes shared channel conversation history"
        }
        .to_string();
    }
    if clean.starts_with("slack:peer_dm:") {
        return if zh {
            "来自非 Owner 用户的私信内容"
        } else {
            "includes a direct message from another user"
        }
        .to_string();
    }
    if clean.starts_with("slack:channel:") || clean.starts_with("slack:message:") {
        return if zh {
            "包含外部群聊消息内容"
        } else {
            "includes shared channel messages"
        }
        .to_string();
    }

    // Fail-closed fallback: never leak unrecognized internal tags containing `:`,
    // ULIDs, or snake_case protocol prefixes into human-facing Slack copy.
    let scrubbed = scrub_internal_leaks_for_human(&clean);
    let looks_like_internal_tag = clean.contains(':')
        || scrubbed != clean
        || clean
            .split(|c: char| c.is_whitespace() || matches!(c, '/' | '=' | ',' | ';'))
            .any(|tok| {
                tok.contains('_')
                    && tok.bytes().all(|b| {
                        b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-'
                    })
            });
    if looks_like_internal_tag || scrubbed.is_empty() {
        return if zh {
            "包含外部或跨会话上下文"
        } else {
            "includes external or cross-session context"
        }
        .to_string();
    }
    clip(&scrubbed, 80)
}

fn step_up_conversational_body(req: &crate::slack::step_up::StepUpRequest, zh: bool) -> String {
    let (raw_headline, detail) = humanize_step_up_summary(req.action_kind, &req.action_summary, zh);
    let headline = clean_human_text(&raw_headline);
    let mut body = if zh {
        format!("🔐 接下来需要执行一项敏感操作：{headline}")
    } else {
        format!("🔐 Quick confirmation before a sensitive action: {headline}")
    };
    if !req.taint_sources.is_empty() {
        let mut reasons: Vec<String> = Vec::new();
        for src in &req.taint_sources {
            let h = clean_human_text(&humanize_taint_source(src, zh));
            if !h.is_empty() && !reasons.contains(&h) {
                reasons.push(h);
            }
            if reasons.len() >= 2 {
                break;
            }
        }
        if !reasons.is_empty() {
            if zh {
                body.push_str(&format!("（{}）", reasons.join("、")));
            } else {
                body.push_str(&format!(" ({})", reasons.join("; ")));
            }
        }
    }
    if zh {
        body.push_str("。确认没问题我就继续。");
    } else {
        body.push_str(". Let me know if it's okay to proceed.");
    }
    if let Some(d) = detail {
        let clean_d = clean_human_text(&d);
        if !clean_d.is_empty() {
            body.push_str(&format!("\n`{clean_d}`"));
        }
    }
    body
}

/// Fallback plain text (for Slack push notifications) paired with
/// [`build_step_up_approval_blocks`].
pub fn step_up_fallback_text(req: &crate::slack::step_up::StepUpRequest) -> String {
    step_up_fallback_text_lang(req, true)
}

/// Bilingual variant of [`step_up_fallback_text`].
pub fn step_up_fallback_text_lang(req: &crate::slack::step_up::StepUpRequest, zh: bool) -> String {
    clip(&step_up_conversational_body(req, zh), 200)
}

/// Render a clean conversational Slack message (1 natural `section` + 1 minimal
/// `context` footer, zero mechanical confirm buttons) for a pending
/// [`crate::slack::step_up::StepUpRequest`].
pub fn build_step_up_approval_blocks(req: &crate::slack::step_up::StepUpRequest) -> Vec<Value> {
    build_step_up_approval_blocks_lang(req, true)
}

/// Bilingual variant of [`build_step_up_approval_blocks`].
pub fn build_step_up_approval_blocks_lang(
    req: &crate::slack::step_up::StepUpRequest,
    zh: bool,
) -> Vec<Value> {
    let footer = if zh {
        PENDING_FOOTER_ZH
    } else {
        PENDING_FOOTER_EN
    };
    conversational_blocks(&step_up_conversational_body(req, zh), footer)
}

/// Render a clean settled conversational receipt (ZERO interactive elements)
/// replacing a Step-Up confirmation message via `chat.update`.
pub fn build_step_up_receipt_blocks(
    req: &crate::slack::step_up::StepUpRequest,
    approved: bool,
    actor_label: &str,
) -> Vec<Value> {
    build_step_up_receipt_blocks_lang(req, approved, actor_label, true)
}

/// Bilingual variant of [`build_step_up_receipt_blocks`].
pub fn build_step_up_receipt_blocks_lang(
    req: &crate::slack::step_up::StepUpRequest,
    approved: bool,
    _actor_label: &str,
    zh: bool,
) -> Vec<Value> {
    let footer = if approved {
        if zh {
            "已确认"
        } else {
            "Confirmed"
        }
    } else if req.status == crate::slack::step_up::StepUpStatus::Expired {
        if zh {
            "已过期"
        } else {
            "Expired"
        }
    } else if zh {
        "已取消"
    } else {
        "Cancelled"
    };
    conversational_blocks(&step_up_conversational_body(req, zh), footer)
}

/// Standalone fail-closed parser for Slack Step-Up approval/denial `block_actions`
/// payloads (`moss_stepup_approve:*` / `moss_stepup_deny:*`).
///
/// Returns `None` for unrelated interactions or any malformed/tampered payload.
pub fn parse_step_up_interaction(payload: &Value) -> Option<StepUpInteraction> {
    use crate::slack::step_up::{validate_request_id, STEP_UP_DIGEST_PREFIX_LEN};

    if payload.get("type").and_then(Value::as_str) != Some("block_actions") {
        return None;
    }
    let action = payload
        .get("actions")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())?;
    let action_id = action.get("action_id").and_then(Value::as_str)?;

    let (approve, suffix) =
        if let Some(rest) = action_id.strip_prefix(ACTION_STEP_UP_APPROVE_PREFIX) {
            (true, rest.trim())
        } else {
            let rest = action_id.strip_prefix(ACTION_STEP_UP_DENY_PREFIX)?;
            (false, rest.trim())
        };

    let user_id = payload
        .get("user")
        .and_then(|u| u.get("id"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())?
        .to_string();

    let channel_id = payload
        .get("channel")
        .and_then(|c| c.get("id"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let message_ts = payload
        .get("message")
        .and_then(|m| m.get("ts"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let raw_value = action.get("value").and_then(Value::as_str)?.trim();
    let (val_id_raw, val_digest_raw) = raw_value.split_once(':')?;
    let val_id = val_id_raw.trim();
    let val_digest = val_digest_raw.trim();

    let request_id = validate_request_id(val_id).ok()?.to_string();
    if val_digest.len() < STEP_UP_DIGEST_PREFIX_LEN
        || val_digest.len() > 64
        || !val_digest.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return None;
    }
    let digest_prefix = val_digest.to_ascii_lowercase();

    // Fail-closed consistency check against action_id suffix (`<id>` or `<id>:<sha16>`).
    if !suffix.is_empty() {
        if let Some((suf_id, suf_digest)) = suffix.split_once(':') {
            if suf_id.trim() != request_id
                || !suf_digest.trim().eq_ignore_ascii_case(&digest_prefix)
            {
                return None;
            }
        } else if suffix != request_id {
            return None;
        }
    }

    let is_ext_shared_channel = payload
        .get("is_ext_shared_channel")
        .and_then(Value::as_bool)
        .unwrap_or(false)
        || payload
            .get("channel")
            .and_then(|c| c.get("is_ext_shared"))
            .and_then(Value::as_bool)
            .unwrap_or(false);

    Some(StepUpInteraction {
        request_id,
        digest_prefix,
        approve,
        user_id,
        channel_id,
        message_ts,
        is_ext_shared_channel,
    })
}

/// Parsed Slack `block_actions` payload from an in-flight stall recovery card
/// (`[Keep waiting]` or `[Stop task]`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnControlInteraction {
    pub msg_id: String,
    pub abort: bool,
    pub user_id: String,
    pub channel_id: Option<String>,
    pub message_ts: Option<String>,
    pub is_ext_shared_channel: bool,
}

/// Render an understated Block Kit card when a turn has produced no forward
/// progress for a while, letting the user either keep waiting or abort out-of-band.
pub fn render_stall_card_blocks(msg_id: &str, text: &str, zh: bool) -> Vec<Value> {
    let safe_id: String = msg_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(64)
        .collect();
    let keep_label = if zh { "继续等" } else { "Keep waiting" };
    let stop_label = if zh { "先停掉" } else { "Stop task" };
    let clean_text = clip(&sanitize_outbound(text), SECTION_TEXT_MAX);
    vec![
        json!({
            "type": "section",
            "text": {
                "type": "mrkdwn",
                "text": clean_text,
            }
        }),
        json!({
            "type": "actions",
            "block_id": format!("turn_ctl:{safe_id}"),
            "elements": [
                {
                    "type": "button",
                    "action_id": format!("{ACTION_TURN_KEEP_PREFIX}{safe_id}"),
                    "text": {
                        "type": "plain_text",
                        "text": keep_label,
                        "emoji": true
                    },
                    "value": safe_id,
                },
                {
                    "type": "button",
                    "action_id": format!("{ACTION_TURN_ABORT_PREFIX}{safe_id}"),
                    "style": "danger",
                    "text": {
                        "type": "plain_text",
                        "text": stop_label,
                        "emoji": true
                    },
                    "value": safe_id,
                }
            ]
        }),
    ]
}

/// Standalone fail-closed parser for stall recovery button clicks
/// (`moss_turn_keep:*` / `moss_turn_abort:*`).
pub fn parse_turn_control_interaction(payload: &Value) -> Option<TurnControlInteraction> {
    if payload.get("type").and_then(Value::as_str) != Some("block_actions") {
        return None;
    }
    let action = payload
        .get("actions")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())?;
    let action_id = action.get("action_id").and_then(Value::as_str)?;

    let (abort, suffix) = if let Some(rest) = action_id.strip_prefix(ACTION_TURN_ABORT_PREFIX) {
        (true, rest.trim())
    } else {
        let rest = action_id.strip_prefix(ACTION_TURN_KEEP_PREFIX)?;
        (false, rest.trim())
    };

    let user_id = payload
        .get("user")
        .and_then(|u| u.get("id"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())?
        .to_string();

    let channel_id = payload
        .get("channel")
        .and_then(|c| c.get("id"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let message_ts = payload
        .get("message")
        .and_then(|m| m.get("ts"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let val_id = action
        .get("value")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    if !val_id
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        || val_id.len() > 64
    {
        return None;
    }
    if suffix.is_empty() || suffix != val_id {
        return None;
    }

    let is_ext_shared_channel = payload
        .get("is_ext_shared_channel")
        .and_then(Value::as_bool)
        .unwrap_or(false)
        || payload
            .get("channel")
            .and_then(|c| c.get("is_ext_shared"))
            .and_then(Value::as_bool)
            .unwrap_or(false);

    Some(TurnControlInteraction {
        msg_id: val_id.to_string(),
        abort,
        user_id,
        channel_id,
        message_ts,
        is_ext_shared_channel,
    })
}

/// Parsed thumbs-up / thumbs-down callback from Slack's native `feedback_buttons` element.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlackFeedbackInteraction {
    pub msg_id: String,
    pub positive: bool,
    pub user_id: String,
    pub channel_id: Option<String>,
    pub message_ts: Option<String>,
    pub is_ext_shared_channel: bool,
    /// Rendered message body extracted from Slack `payload["message"]` (used as fallback
    /// for proactive DMs that were not written as assistant turns in `chat.jsonl`).
    pub message_text: Option<String>,
}

fn is_feedback_footer_line(line: &str) -> bool {
    let norm = line
        .trim()
        .trim_matches(|c: char| matches!(c, '·' | '|' | '-' | '—' | '•' | '*' | '_'))
        .trim();
    if norm.is_empty() {
        return false;
    }
    let lower = norm.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "helpful"
            | "needs work"
            | "helpful · needs work"
            | "helpful | needs work"
            | "helpful / needs work"
            | "有帮助"
            | "需改进"
            | "有帮助 · 需改进"
            | "有帮助 | 需改进"
            | "有帮助 / 需改进"
    )
}

fn strip_trailing_feedback_footer(raw: &str) -> String {
    let mut lines: Vec<&str> = raw.lines().collect();
    while let Some(last) = lines.last() {
        if last.trim().is_empty() || is_feedback_footer_line(last) {
            lines.pop();
        } else {
            break;
        }
    }
    lines.join("\n").trim().to_string()
}

fn extract_rich_text_plain(block: &Value) -> Option<String> {
    let elements = block.get("elements").and_then(Value::as_array)?;
    let mut out = String::new();
    for group in elements {
        let Some(items) = group.get("elements").and_then(Value::as_array) else {
            continue;
        };
        for item in items {
            if let Some(t) = item.get("text").and_then(Value::as_str) {
                out.push_str(t);
            }
        }
    }
    let trimmed = out.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

/// Extract rendered message text from a Slack `block_actions` `payload["message"]` object,
/// preferring content blocks (`markdown`, `section`, `header`) while skipping feedback
/// button footers (`context_actions` / `actions` / `context`), and falling back cleanly to
/// `message["text"]` (or `rich_text` blocks).
pub fn extract_feedback_message_text(message: &Value) -> Option<String> {
    if let Some(blocks) = message.get("blocks").and_then(Value::as_array) {
        let mut parts: Vec<String> = Vec::new();
        for block in blocks {
            match block.get("type").and_then(Value::as_str) {
                Some("markdown") => {
                    if let Some(t) = block
                        .get("text")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        parts.push(t.to_string());
                    }
                }
                Some("section") => {
                    if let Some(t) = block
                        .get("text")
                        .and_then(|v| v.get("text"))
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        parts.push(t.to_string());
                    } else if let Some(fields) = block.get("fields").and_then(Value::as_array) {
                        let field_texts: Vec<&str> = fields
                            .iter()
                            .filter_map(|f| f.get("text").and_then(Value::as_str))
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .collect();
                        if !field_texts.is_empty() {
                            parts.push(field_texts.join(" · "));
                        }
                    }
                }
                Some("header") => {
                    if let Some(t) = block
                        .get("text")
                        .and_then(|v| v.get("text"))
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        parts.push(t.to_string());
                    }
                }
                _ => {}
            }
        }
        if !parts.is_empty() {
            let cleaned = strip_trailing_feedback_footer(&parts.join("\n"));
            if !cleaned.is_empty() {
                return Some(cleaned);
            }
        }
    }

    if let Some(raw_text) = message.get("text").and_then(Value::as_str) {
        let cleaned = strip_trailing_feedback_footer(raw_text);
        if !cleaned.is_empty() {
            return Some(cleaned);
        }
    }

    if let Some(blocks) = message.get("blocks").and_then(Value::as_array) {
        let parts: Vec<String> = blocks
            .iter()
            .filter(|b| b.get("type").and_then(Value::as_str) == Some("rich_text"))
            .filter_map(extract_rich_text_plain)
            .collect();
        if !parts.is_empty() {
            let cleaned = strip_trailing_feedback_footer(&parts.join("\n"));
            if !cleaned.is_empty() {
                return Some(cleaned);
            }
        }
    }

    None
}

/// Append a native Slack `context_actions` block containing `feedback_buttons` to `blocks`
/// if within Slack's 50-block per-message cap.
pub fn append_feedback_buttons_block(blocks: &mut Vec<Value>, msg_id: &str, zh: bool) {
    if blocks.len() >= SLACK_MAX_BLOCKS_PER_MSG {
        return;
    }
    let safe_id: String = msg_id
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(64)
        .collect();
    if safe_id.is_empty() {
        return;
    }
    let pos_text = if zh { "有帮助" } else { "Helpful" };
    let neg_text = if zh { "需改进" } else { "Needs work" };
    blocks.push(json!({
        "type": "context_actions",
        "elements": [
            {
                "type": "feedback_buttons",
                "action_id": format!("{ACTION_FEEDBACK_PREFIX}{safe_id}"),
                "positive_button": {
                    "text": { "type": "plain_text", "text": pos_text },
                    "value": format!("positive:{safe_id}"),
                    "accessibility_label": pos_text
                },
                "negative_button": {
                    "text": { "type": "plain_text", "text": neg_text },
                    "value": format!("negative:{safe_id}"),
                    "accessibility_label": neg_text
                }
            }
        ]
    }));
}

/// Standalone fail-closed parser for Slack `feedback_buttons` clicks (`moss_feedback:<msg_id>`).
pub fn parse_feedback_interaction(payload: &Value) -> Option<SlackFeedbackInteraction> {
    if payload.get("type").and_then(Value::as_str) != Some("block_actions") {
        return None;
    }
    let action = payload
        .get("actions")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())?;
    let action_id = action.get("action_id").and_then(Value::as_str)?;
    let suffix = action_id.strip_prefix(ACTION_FEEDBACK_PREFIX)?.trim();
    if suffix.is_empty()
        || suffix.len() > 64
        || !suffix
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return None;
    }

    let raw_val = action.get("value").and_then(Value::as_str)?.trim();
    let (positive, val_id) = if let Some(id) = raw_val.strip_prefix("positive:") {
        (true, id.trim())
    } else if let Some(id) = raw_val.strip_prefix("negative:") {
        (false, id.trim())
    } else if raw_val == "positive" {
        (true, suffix)
    } else if raw_val == "negative" {
        (false, suffix)
    } else {
        return None;
    };
    if val_id != suffix {
        return None;
    }

    let user_id = payload
        .get("user")
        .and_then(|u| u.get("id"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())?
        .to_string();

    let channel_id = payload
        .get("channel")
        .and_then(|c| c.get("id"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let message_ts = payload
        .get("message")
        .and_then(|m| m.get("ts"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let is_ext_shared_channel = payload
        .get("is_ext_shared_channel")
        .and_then(Value::as_bool)
        .unwrap_or(false)
        || payload
            .get("channel")
            .and_then(|c| c.get("is_ext_shared"))
            .and_then(Value::as_bool)
            .unwrap_or(false);

    let message_text = payload
        .get("message")
        .and_then(extract_feedback_message_text);

    Some(SlackFeedbackInteraction {
        msg_id: suffix.to_string(),
        positive,
        user_id,
        channel_id,
        message_ts,
        is_ext_shared_channel,
        message_text,
    })
}

/// Execution state for one task step inside a Slack Agentic `plan` / `task_card` block.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanTaskStatus {
    Pending,
    InProgress,
    Complete,
    Error,
}

impl PlanTaskStatus {
    pub fn as_slack_str(self) -> &'static str {
        match self {
            PlanTaskStatus::Pending => "pending",
            PlanTaskStatus::InProgress => "in_progress",
            PlanTaskStatus::Complete => "complete",
            PlanTaskStatus::Error => "error",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "pending" | "todo" | "queued" => Some(PlanTaskStatus::Pending),
            "in_progress" | "running" | "working" | "doing" => Some(PlanTaskStatus::InProgress),
            "complete" | "completed" | "done" | "ok" => Some(PlanTaskStatus::Complete),
            "error" | "failed" | "fail" => Some(PlanTaskStatus::Error),
            _ => None,
        }
    }
}

/// One step rendered inside a Slack Block Kit `plan` or standalone `task_card`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanTask {
    pub task_id: String,
    pub title: String,
    pub status: PlanTaskStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
}

/// Render a Slack native Block Kit `task_card` block (sanitized and clipped).
pub fn render_task_card_block(task: &PlanTask) -> Value {
    let safe_id: String = task
        .task_id
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(48)
        .collect();
    let task_id = if safe_id.is_empty() {
        "step-1".to_string()
    } else {
        safe_id
    };
    let clean_title = clip(&sanitize_outbound(&task.title), 140);
    let mut card = json!({
        "type": "task_card",
        "task_id": task_id,
        "title": clean_title,
        "status": task.status.as_slack_str(),
    });
    if let Some(details) = task
        .details
        .as_deref()
        .map(sanitize_outbound)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
    {
        card["details"] = json!({
            "type": "rich_text",
            "elements": [{
                "type": "rich_text_section",
                "elements": [{ "type": "text", "text": clip(&details, 400) }]
            }]
        });
    }
    if let Some(output) = task
        .output
        .as_deref()
        .map(sanitize_outbound)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
    {
        card["output"] = json!({
            "type": "rich_text",
            "elements": [{
                "type": "rich_text_section",
                "elements": [{ "type": "text", "text": clip(&output, 400) }]
            }]
        });
    }
    card
}

/// Render a Slack native Block Kit collapsible `plan` block containing up to 10 `task_card` steps.
pub fn render_plan_block(title: &str, tasks: &[PlanTask]) -> Value {
    let clean_title = clip(&sanitize_outbound(title), 140);
    let rendered_tasks: Vec<Value> = tasks.iter().take(10).map(render_task_card_block).collect();
    json!({
        "type": "plan",
        "title": clean_title,
        "tasks": rendered_tasks,
    })
}

/// Plain mrkdwn fallback when a Slack workspace rejects native `plan` blocks (`invalid_blocks`).
pub fn render_plan_fallback_mrkdwn(title: &str, tasks: &[PlanTask]) -> String {
    let clean_title = clip(&sanitize_outbound(title), 140);
    let mut lines = vec![format!("*{clean_title}*")];
    for t in tasks.iter().take(10) {
        let marker = match t.status {
            PlanTaskStatus::Pending => "○",
            PlanTaskStatus::InProgress => "◐",
            PlanTaskStatus::Complete => "●",
            PlanTaskStatus::Error => "✕",
        };
        let label = clip(&sanitize_outbound(&t.title), 140);
        if let Some(detail) = t
            .details
            .as_deref()
            .map(sanitize_outbound)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
        {
            lines.push(format!("{marker} {label} — {}", clip(&detail, 120)));
        } else {
            lines.push(format!("{marker} {label}"));
        }
    }
    lines.join("\n")
}

// ---------------------------------------------------------------- `%learn` 1-Tap Evolution Cards (T8.12)

/// Parsed click on a Slack `%learn` Evolution Proposal button.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvolveInteraction {
    pub proposal_id: String,
    pub expected_sha256: String,
    pub decision: crate::moss::evolution::EvolveDecision,
    pub user_id: String,
    pub channel_id: String,
    pub message_ts: String,
    pub is_ext_shared_channel: bool,
}

fn evolve_conversational_body(
    proposal: &crate::moss::evolution::EvolveProposal,
    zh: bool,
) -> String {
    use crate::moss::evolution::EvolveTarget;

    let safe_summary = clip(&clean_human_text(&proposal.summary), 600);
    match &proposal.target {
        EvolveTarget::UpgradeIdea { dev_session, .. } => {
            let clean_dev = dev_session
                .as_deref()
                .map(clean_human_text)
                .filter(|s| !s.is_empty());
            if zh {
                match clean_dev {
                    Some(dev) => format!(
                        "💡 刚才发现一个可以给系统补齐的改进：{safe_summary}，要不要我记下来并转给「{dev}」跟进？"
                    ),
                    None => format!(
                        "💡 刚才发现一个可以给系统补齐的改进：{safe_summary}，要不要我记下来并转给开发会话跟进？"
                    ),
                }
            } else {
                match clean_dev {
                    Some(dev) => format!(
                        "💡 Spotted an improvement we could add: {safe_summary}. Want me to log it and pass it to \"{dev}\"?"
                    ),
                    None => format!(
                        "💡 Spotted an improvement we could add: {safe_summary}. Want me to log it for a dev session to follow up?"
                    ),
                }
            }
        }
        EvolveTarget::User
        | EvolveTarget::Soul
        | EvolveTarget::Override { .. }
        | EvolveTarget::Memory => {
            if zh {
                format!("💡 我想调整一下这方面的处理方式：{safe_summary}。确认没问题我就改掉。")
            } else {
                format!(
                    "💡 I'd like to adjust how I handle this: {safe_summary}. Let me know if that looks good."
                )
            }
        }
    }
}

/// Fallback plain text (for Slack push notifications) paired with
/// [`render_evolve_proposal_blocks`].
pub fn evolve_proposal_fallback_text(
    proposal: &crate::moss::evolution::EvolveProposal,
    zh: bool,
) -> String {
    clip(&evolve_conversational_body(proposal, zh), 200)
}

/// Render a clean conversational Slack message (1 natural `section` + 1 minimal
/// `context` footer, zero mechanical confirm buttons) for a high-risk `%learn`
/// [`crate::moss::evolution::EvolveProposal`].
pub fn render_evolve_proposal_blocks(
    proposal: &crate::moss::evolution::EvolveProposal,
    zh: bool,
) -> Vec<Value> {
    let footer = if zh {
        PENDING_FOOTER_ZH
    } else {
        PENDING_FOOTER_EN
    };
    conversational_blocks(&evolve_conversational_body(proposal, zh), footer)
}

/// Render a clean settled conversational receipt (ZERO interactive elements)
/// replacing an evolution proposal message via `chat.update`.
pub fn render_evolve_resolved_blocks(
    proposal: &crate::moss::evolution::EvolveProposal,
    zh: bool,
) -> Vec<Value> {
    use crate::moss::evolution::EvolveStatus;

    let footer = match proposal.status {
        EvolveStatus::SavedMemory => {
            if zh {
                "已保存为长期记忆"
            } else {
                "Saved to long-term memory"
            }
        }
        EvolveStatus::Applied
        | EvolveStatus::SavedUpgradeIdea
        | EvolveStatus::DispatchedUpgrade => {
            if zh {
                "已确认"
            } else {
                "Confirmed"
            }
        }
        EvolveStatus::Discarded => {
            if zh {
                "已取消"
            } else {
                "Cancelled"
            }
        }
        EvolveStatus::Pending => {
            if zh {
                "等待确认"
            } else {
                "Pending"
            }
        }
    };
    conversational_blocks(&evolve_conversational_body(proposal, zh), footer)
}

/// Standalone fail-closed parser for Slack `%learn` Evolution Proposal button
/// interactions (`moss_evolve_*:*`).
///
/// Returns `None` for unrelated interactions or any malformed/tampered payload.
pub fn parse_evolve_interaction(payload: &Value) -> Option<EvolveInteraction> {
    use crate::moss::evolution::{EvolveDecision, SHA256_PREFIX_MIN_LEN};

    if payload.get("type").and_then(Value::as_str) != Some("block_actions") {
        return None;
    }
    let action = payload
        .get("actions")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())?;
    let action_id = action.get("action_id").and_then(Value::as_str)?;

    let (decision, suffix) = if let Some(rest) = action_id.strip_prefix(ACTION_EVOLVE_APPLY_PREFIX)
    {
        (EvolveDecision::Apply, rest.trim())
    } else if let Some(rest) = action_id.strip_prefix(ACTION_EVOLVE_MEMORY_PREFIX) {
        (EvolveDecision::SaveMemory, rest.trim())
    } else if let Some(rest) = action_id.strip_prefix(ACTION_EVOLVE_UPGRADE_SAVE_PREFIX) {
        (EvolveDecision::SaveUpgradeIdea, rest.trim())
    } else if let Some(rest) = action_id.strip_prefix(ACTION_EVOLVE_UPGRADE_DISPATCH_PREFIX) {
        (EvolveDecision::DispatchUpgrade, rest.trim())
    } else {
        let rest = action_id.strip_prefix(ACTION_EVOLVE_DISCARD_PREFIX)?;
        (EvolveDecision::Discard, rest.trim())
    };

    let user_id = payload
        .get("user")
        .and_then(|u| u.get("id"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())?
        .to_string();

    let channel_id = payload
        .get("channel")
        .and_then(|c| c.get("id"))
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default()
        .to_string();

    let message_ts = payload
        .get("message")
        .and_then(|m| m.get("ts"))
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default()
        .to_string();

    let raw_value = action.get("value").and_then(Value::as_str)?.trim();
    let (val_id_raw, val_sha_raw) = raw_value.split_once(':')?;
    let val_id = val_id_raw.trim();
    let val_sha = val_sha_raw.trim();

    if val_id.is_empty()
        || val_id.len() > 64
        || !val_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return None;
    }
    if val_sha.len() < SHA256_PREFIX_MIN_LEN
        || val_sha.len() > 64
        || !val_sha.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return None;
    }
    let expected_sha256 = val_sha.to_ascii_lowercase();

    // Fail-closed consistency check between action_id suffix (`<id>` or `<id>:<sha>`) and value.
    if !suffix.is_empty() {
        if let Some((suf_id, suf_sha)) = suffix.split_once(':') {
            if suf_id.trim() != val_id || !suf_sha.trim().eq_ignore_ascii_case(&expected_sha256) {
                return None;
            }
        } else if suffix != val_id {
            return None;
        }
    }

    let is_ext_shared_channel = payload
        .get("is_ext_shared_channel")
        .and_then(Value::as_bool)
        .unwrap_or(false)
        || payload
            .get("channel")
            .and_then(|c| c.get("is_ext_shared"))
            .and_then(Value::as_bool)
            .unwrap_or(false);

    Some(EvolveInteraction {
        proposal_id: val_id.to_string(),
        expected_sha256,
        decision,
        user_id,
        channel_id,
        message_ts,
        is_ext_shared_channel,
    })
}

// ---------------------------------------------------------------- Cron Proposal 1-Tap Approval

/// Parsed Slack interactive action on a 1-Tap Cron approval card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CronInteraction {
    pub proposal_id: String,
    pub approve: bool,
    pub user_id: String,
    pub channel_id: String,
    pub message_ts: String,
    pub is_ext_shared_channel: bool,
}

fn format_cron_fire_local(unix_ms: i64, now_dt: crate::proactive::CronDateTime) -> String {
    let dt = crate::proactive::CronDateTime::from_local_unix_ms(unix_ms);
    if dt.month == now_dt.month && dt.dom == now_dt.dom {
        format!("{:02}:{:02}", dt.hour, dt.minute)
    } else {
        format!(
            "{:02}-{:02} {:02}:{:02}",
            dt.month, dt.dom, dt.hour, dt.minute
        )
    }
}

fn humanize_cron_schedule(
    trigger: &crate::proactive::CronTrigger,
    now_dt: crate::proactive::CronDateTime,
    zh: bool,
) -> String {
    use crate::proactive::CronTrigger;
    match trigger {
        CronTrigger::Once { run_at_ms, .. } => {
            let when = format_cron_fire_local(*run_at_ms, now_dt);
            if zh {
                format!("仅一次，{when}")
            } else {
                format!("once at {when}")
            }
        }
        CronTrigger::Recurring { schedule } => {
            let clean = sanitize_outbound(schedule.trim());
            let parts: Vec<&str> = clean.split_whitespace().collect();
            if parts.len() == 5 {
                if let (Ok(min), Ok(hour)) = (parts[0].parse::<u32>(), parts[1].parse::<u32>()) {
                    if min < 60 && hour < 24 && parts[2] == "*" && parts[3] == "*" {
                        let hhmm = format!("{hour:02}:{min:02}");
                        match parts[4] {
                            "*" => {
                                return if zh {
                                    format!("每天 {hhmm}")
                                } else {
                                    format!("daily at {hhmm}")
                                };
                            }
                            "1-5" => {
                                return if zh {
                                    format!("工作日 {hhmm}")
                                } else {
                                    format!("weekdays at {hhmm}")
                                };
                            }
                            _ => {}
                        }
                    }
                }
            }
            clean
        }
    }
}

fn cron_conversational_body(proposal: &crate::proactive::CronProposal, zh: bool) -> String {
    let now_dt = crate::proactive::CronDateTime::from_local_unix_ms(crate::slot::now_ms());
    let safe_name = clip(&clean_human_text(&proposal.name), 160);
    let safe_prompt = clip(&clean_human_text(&proposal.prompt), 400);
    let sched = humanize_cron_schedule(&proposal.trigger, now_dt, zh);
    let has_extra_prompt = !safe_prompt.is_empty() && safe_prompt != safe_name;

    if zh {
        if has_extra_prompt {
            format!(
                "⏰ 我想加一个定时安排：{safe_name}（{sched}）——{safe_prompt}。可以的话我就帮你建好。"
            )
        } else {
            format!("⏰ 我想加一个定时安排：{safe_name}（{sched}）。可以的话我就帮你建好。")
        }
    } else if has_extra_prompt {
        format!(
            "⏰ I'd like to set up a scheduled reminder: {safe_name} ({sched}) — {safe_prompt}. Let me know if you want me to create it."
        )
    } else {
        format!(
            "⏰ I'd like to set up a scheduled reminder: {safe_name} ({sched}). Let me know if you want me to create it."
        )
    }
}

/// Fallback plain text for notifications / screen readers when posting a Cron proposal.
pub fn cron_proposal_fallback_text(proposal: &crate::proactive::CronProposal, zh: bool) -> String {
    clip(&cron_conversational_body(proposal, zh), 200)
}

/// Render a clean conversational Slack message (1 natural `section` + 1 minimal
/// `context` footer, zero mechanical confirm buttons) for a pending
/// [`crate::proactive::CronProposal`].
pub fn render_cron_proposal_blocks(
    proposal: &crate::proactive::CronProposal,
    zh: bool,
) -> Vec<Value> {
    let footer = if zh {
        PENDING_FOOTER_ZH
    } else {
        PENDING_FOOTER_EN
    };
    conversational_blocks(&cron_conversational_body(proposal, zh), footer)
}

/// Render a clean settled conversational receipt (ZERO interactive elements)
/// replacing a Cron proposal message via `chat.update`.
pub fn render_cron_resolved_blocks(
    proposal: &crate::proactive::CronProposal,
    zh: bool,
) -> Vec<Value> {
    use crate::proactive::CronProposalStatus;

    let footer = match proposal.status {
        CronProposalStatus::Approved => {
            if zh {
                "已确认"
            } else {
                "Confirmed"
            }
        }
        CronProposalStatus::Rejected => {
            if zh {
                "已取消"
            } else {
                "Cancelled"
            }
        }
        CronProposalStatus::Pending => {
            if zh {
                "等待确认"
            } else {
                "Pending"
            }
        }
    };
    conversational_blocks(&cron_conversational_body(proposal, zh), footer)
}

/// Standalone fail-closed parser for Slack Cron 1-Tap approval button interactions
/// (`moss_cron_approve:<id>` / `moss_cron_reject:<id>`).
///
/// Returns `None` for unrelated interactions or any malformed/tampered payload.
pub fn parse_cron_interaction(payload: &Value) -> Option<CronInteraction> {
    if payload.get("type").and_then(Value::as_str) != Some("block_actions") {
        return None;
    }
    let action = payload
        .get("actions")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())?;
    let action_id = action.get("action_id").and_then(Value::as_str)?;

    let (approve, suffix) = if let Some(rest) = action_id.strip_prefix(ACTION_CRON_APPROVE_PREFIX) {
        (true, rest.trim())
    } else {
        let rest = action_id.strip_prefix(ACTION_CRON_REJECT_PREFIX)?;
        (false, rest.trim())
    };

    let user_id = payload
        .get("user")
        .and_then(|u| u.get("id"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())?
        .to_string();

    let channel_id = payload
        .get("channel")
        .and_then(|c| c.get("id"))
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default()
        .to_string();

    let message_ts = payload
        .get("message")
        .and_then(|m| m.get("ts"))
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default()
        .to_string();

    let raw_value = action
        .get("value")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let proposal_id = match (suffix.is_empty(), raw_value) {
        (false, Some(val)) if val == suffix => suffix,
        (false, None) => suffix,
        (true, Some(val)) => val,
        _ => return None,
    };

    if proposal_id.is_empty()
        || proposal_id.len() > 64
        || !proposal_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return None;
    }

    let is_ext_shared_channel = payload
        .get("is_ext_shared_channel")
        .and_then(Value::as_bool)
        .unwrap_or(false)
        || payload
            .get("channel")
            .and_then(|c| c.get("is_ext_shared"))
            .and_then(Value::as_bool)
            .unwrap_or(false);

    Some(CronInteraction {
        proposal_id: proposal_id.to_string(),
        approve,
        user_id,
        channel_id,
        message_ts,
        is_ext_shared_channel,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ask::NewAsk;

    const NOW: i64 = 1_760_000_000_000;

    fn mk_new<'a>(id: &str) -> NewAsk<'a> {
        NewAsk {
            id: id.into(),
            session_id: "sess-001",
            prompt_id: "p1",
            tool_use_id: Some("toolu_1"),
            session_name: Some("api".into()),
            cwd: "/work/demo",
            now_ms: NOW,
            wait_secs: 300,
        }
    }

    #[test]
    fn presence_hint_decodes_both_snake_and_camel_case() {
        let snake = r#"{"schema":1,"state":"idle_away","route_to_slack":true,"idle_seconds":700,"away_after_minutes":10,"updated_at":"2026-12-01T10:00:00Z"}"#;
        let h1: PresenceHint = serde_json::from_str(snake).unwrap();
        assert_eq!(h1.state, PresenceState::IdleAway);
        assert!(h1.is_away_or_locked());
        assert_eq!(h1.updated_at.as_deref(), Some("2026-12-01T10:00:00Z"));

        let camel = r#"{"state":"activeAtMac","updatedAt":"2026-12-01T10:00:00Z"}"#;
        let h2: PresenceHint = serde_json::from_str(camel).unwrap();
        assert_eq!(h2.state, PresenceState::ActiveAtMac);
        assert!(!h2.is_away_or_locked());

        let locked = r#"{"state":"screenLocked"}"#;
        let h3: PresenceHint = serde_json::from_str(locked).unwrap();
        assert_eq!(h3.state, PresenceState::ScreenLocked);
        assert!(h3.is_away_or_locked());
    }

    #[test]
    fn read_presence_hint_validates_mtime_and_updated_at_freshness_and_skew() {
        use std::time::{Duration, SystemTime, UNIX_EPOCH};

        let dir = tempfile::tempdir().unwrap();
        let state = dir.path();
        let path = presence_path(state);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();

        let now_sys = SystemTime::now();
        let now_ms =
            i64::try_from(now_sys.duration_since(UNIX_EPOCH).unwrap().as_millis()).unwrap();

        // 1. Fresh valid presence -> Some.
        let fresh_ts = crate::slot::rfc3339(now_ms - 10_000);
        std::fs::write(
            &path,
            json!({
                "schema": 1,
                "state": "active_at_mac",
                "updated_at": fresh_ts
            })
            .to_string(),
        )
        .unwrap();
        let got = read_presence_hint(state).expect("fresh presence should be accepted");
        assert_eq!(got.state, PresenceState::ActiveAtMac);

        // 2. Stale `updated_at` (> 5 min old) even with fresh file mtime -> None.
        let stale_ts = crate::slot::rfc3339(now_ms - ((PRESENCE_MAX_AGE_SECS as i64) + 30) * 1_000);
        std::fs::write(
            &path,
            json!({
                "schema": 1,
                "state": "active_at_mac",
                "updated_at": stale_ts
            })
            .to_string(),
        )
        .unwrap();
        assert!(
            read_presence_hint(state).is_none(),
            "stale updated_at must be rejected even if file mtime is fresh"
        );

        // 3. Future `updated_at` beyond skew tolerance (> 60s ahead) -> None.
        let future_ts =
            crate::slot::rfc3339(now_ms + ((PRESENCE_MAX_FUTURE_SKEW_SECS as i64) + 60) * 1_000);
        std::fs::write(
            &path,
            json!({
                "schema": 1,
                "state": "idle_away",
                "updated_at": future_ts
            })
            .to_string(),
        )
        .unwrap();
        assert!(
            read_presence_hint(state).is_none(),
            "future updated_at beyond skew tolerance must be rejected"
        );

        // 4. Unparseable `updated_at` -> None.
        std::fs::write(
            &path,
            json!({
                "schema": 1,
                "state": "active_at_mac",
                "updated_at": "not-a-timestamp"
            })
            .to_string(),
        )
        .unwrap();
        assert!(read_presence_hint(state).is_none());

        // 5. Future file `mtime` beyond skew tolerance -> None, even with fresh `updated_at`.
        std::fs::write(
            &path,
            json!({
                "schema": 1,
                "state": "active_at_mac",
                "updated_at": fresh_ts
            })
            .to_string(),
        )
        .unwrap();
        std::fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(now_sys + Duration::from_secs(PRESENCE_MAX_FUTURE_SKEW_SECS + 60))
            .unwrap();
        assert!(
            read_presence_hint(state).is_none(),
            "future file mtime beyond skew tolerance must be rejected"
        );

        // 6. Stale file `mtime` (> 5 min old) -> None, even with fresh `updated_at`.
        std::fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(now_sys - Duration::from_secs(PRESENCE_MAX_AGE_SECS + 30))
            .unwrap();
        assert!(
            read_presence_hint(state).is_none(),
            "stale file mtime must be rejected"
        );
    }

    #[test]
    fn slack_blockkit_renders_all_question_types_and_resolves_with_chat_update() {
        // 1. Forwarding rules: BOTH Host & Steward respect forward_ask and presence_route;
        //    Host additionally forwards when headless (presence = None).
        let mut cfg = SlackConfig {
            enabled: true,
            owner_user_id: Some("U0123456789".into()),
            presence_route: true,
            forward_ask: false,
            ..SlackConfig::default()
        };
        let active = PresenceHint {
            schema: 1,
            state: PresenceState::ActiveAtMac,
            route_to_slack: Some(false),
            idle_seconds: Some(5),
            away_after_minutes: Some(10),
            updated_at: Some("2026-12-01T10:00:00Z".into()),
        };
        let away = PresenceHint {
            state: PresenceState::IdleAway,
            ..active.clone()
        };

        // forward_ask = false blocks both Host and Steward.
        assert!(!should_forward_ask(&cfg, MossMode::Host, true, Some(&away)));
        assert!(!should_forward_ask(&cfg, MossMode::Host, true, None));
        assert!(!should_forward_ask(
            &cfg,
            MossMode::Steward,
            true,
            Some(&away)
        ));

        // forward_ask = true + presence_route = true:
        // activeAtMac stays local (no Slack spam), away forwards, headless forwards in Host only.
        cfg.forward_ask = true;
        assert!(!should_forward_ask(
            &cfg,
            MossMode::Host,
            true,
            Some(&active)
        ));
        assert!(should_forward_ask(&cfg, MossMode::Host, true, Some(&away)));
        assert!(should_forward_ask(&cfg, MossMode::Host, true, None));
        assert!(!should_forward_ask(
            &cfg,
            MossMode::Host,
            false,
            Some(&away)
        ));
        assert!(!should_forward_ask(
            &cfg,
            MossMode::Steward,
            true,
            Some(&active)
        ));
        assert!(!should_forward_ask(&cfg, MossMode::Steward, true, None));
        assert!(should_forward_ask(
            &cfg,
            MossMode::Steward,
            true,
            Some(&away)
        ));

        // presence_route = false: always forwards when forward_ask = true.
        cfg.presence_route = false;
        assert!(should_forward_ask(
            &cfg,
            MossMode::Host,
            true,
            Some(&active)
        ));
        assert!(should_forward_ask(
            &cfg,
            MossMode::Steward,
            true,
            Some(&active)
        ));

        fn assert_conversational_zero_leak(blocks: &[Value]) {
            assert_eq!(
                blocks.len(),
                2,
                "conversational confirmation must be exactly [section, context]: {blocks:?}"
            );
            assert_eq!(blocks[0]["type"], "section");
            assert_eq!(blocks[1]["type"], "context");
            assert!(
                blocks.iter().all(|b| b["type"] != "actions"
                    && b["type"] != "header"
                    && b.get("accessory").is_none()),
                "must have zero buttons, headers, or interactive accessories: {blocks:?}"
            );
            let serialized = serde_json::to_string(blocks).unwrap();
            for forbidden in [
                "USER.md",
                "SOUL.md",
                "IDENTITY.md",
                "MEMORY.md",
                "SECURITY.md",
                ".snapshots/",
                "/Users/",
                "此提案卡片已锁定",
                "此审批卡片已锁定",
                "此交互卡片已锁定",
                "此卡片已锁定",
                "进化提案",
            ] {
                assert!(
                    !serialized.contains(forbidden),
                    "internal leak `{forbidden}` found in blocks: {serialized}"
                );
            }
        }

        // 2. Permission confirmation: conversational, redacts secrets, zero buttons.
        let perm = mk_new("askperm01").permission(
            "Bash",
            &json!({"command": concat!("curl -H 'Authorization: ", "Bearer secret_token_12345' https://example.com")}),
        );
        let perm_blocks = render_ask_blocks(&perm);
        assert_conversational_zero_leak(&perm_blocks);
        let perm_str = serde_json::to_string(&perm_blocks).unwrap();
        assert!(!perm_str.contains("secret_token_12345"), "secret leaked");
        assert!(perm_str.contains("api"), "{perm_str}");
        assert!(perm_str.contains(PENDING_FOOTER_ZH), "{perm_str}");

        // 3. Single-select (2-4 options): numbered natural text + options footer.
        let single_small = mk_new("asksmall1")
            .question(&json!({
                "questions": [{
                    "header": "Database",
                    "question": "Which DB should we use?",
                    "multiSelect": false,
                    "options": [
                        {"label": "SQLite", "description": "Embedded file"},
                        {"label": "Postgres (Recommended)", "description": "Production grade"},
                        {"label": "DuckDB", "description": "Analytics"}
                    ]
                }]
            }))
            .unwrap();
        let small_blocks = render_ask_blocks(&single_small);
        assert_conversational_zero_leak(&small_blocks);
        let small_str = serde_json::to_string(&small_blocks).unwrap();
        assert!(small_str.contains("Which DB should we use?"), "{small_str}");
        assert!(small_str.contains("1. SQLite"), "{small_str}");
        assert!(
            small_str.contains("2. Postgres (Recommended)"),
            "{small_str}"
        );
        assert!(small_str.contains(PENDING_OPTIONS_FOOTER_ZH), "{small_str}");

        // 4. Single-select (5+ options): numbered natural text, zero radio_buttons.
        let single_big = mk_new("askbig001")
            .question(&json!({
                "questions": [{
                    "header": "Region",
                    "question": "Pick deployment region",
                    "multiSelect": false,
                    "options": [
                        {"label": "us-east-1", "description": "Virginia"},
                        {"label": "us-west-2", "description": "Oregon"},
                        {"label": "eu-west-1", "description": "Ireland"},
                        {"label": "ap-northeast-1", "description": "Tokyo"},
                        {"label": "ap-southeast-1", "description": "Singapore"}
                    ]
                }]
            }))
            .unwrap();
        let big_blocks = render_ask_blocks(&single_big);
        assert_conversational_zero_leak(&big_blocks);
        let big_str = serde_json::to_string(&big_blocks).unwrap();
        assert!(big_str.contains("5. ap-southeast-1"), "{big_str}");
        assert!(big_str.contains(PENDING_OPTIONS_FOOTER_ZH), "{big_str}");

        // 5. Multi-select: mentions multi-select cleanly, zero checkboxes.
        let multi = mk_new("askmulti1")
            .question(&json!({
                "questions": [{
                    "header": "Features",
                    "question": "Enable which features?",
                    "multiSelect": true,
                    "options": [
                        {"label": "Auth", "description": "OAuth2 login"},
                        {"label": "Billing", "description": "Stripe"},
                        {"label": "Metrics", "description": "Prometheus"}
                    ]
                }]
            }))
            .unwrap();
        let multi_blocks = render_ask_blocks(&multi);
        assert_conversational_zero_leak(&multi_blocks);
        let multi_str = serde_json::to_string(&multi_blocks).unwrap();
        assert!(multi_str.contains("可多选"), "{multi_str}");
        assert!(multi_str.contains("1. Auth"), "{multi_str}");

        // 6. Multi-question batch: clean natural summary in 1 section + 1 context footer.
        let batch = mk_new("askbatch1")
            .question(&json!({
                "questions": [
                    {
                        "header": "Lang",
                        "question": "Language?",
                        "multiSelect": false,
                        "options": [{"label": "Rust", "description": ""}, {"label": "Go", "description": ""}]
                    },
                    {
                        "header": "Checks",
                        "question": "Linters?",
                        "multiSelect": true,
                        "options": [{"label": "clippy", "description": ""}, {"label": "fmt", "description": ""}]
                    }
                ]
            }))
            .unwrap();
        let batch_blocks = render_ask_blocks(&batch);
        assert_conversational_zero_leak(&batch_blocks);
        let batch_str = serde_json::to_string(&batch_blocks).unwrap();
        assert!(batch_str.contains("Language?") && batch_str.contains("Linters?"));

        // Historical batch form submission parser stays intact.
        let form_payload = json!({
            "type": "block_actions",
            "user": { "id": "U0123456789" },
            "channel": { "id": "D0123456789" },
            "message": { "ts": "1700000000.000500" },
            "actions": [{ "action_id": ACTION_SUBMIT_FORM, "value": "askbatch1" }],
            "state": {
                "values": {
                    "ask_q:askbatch1:0": {
                        "moss_ask_radio:0": { "selected_option": { "value": "0" } }
                    },
                    "ask_q:askbatch1:1": {
                        "moss_ask_check:1": {
                            "selected_options": [{ "value": "0" }, { "value": "1" }]
                        }
                    }
                }
            }
        });
        let action = parse_interaction(&form_payload).unwrap();
        let (answer, summary, status) = build_ask_answer(&batch, &action).unwrap();
        assert_eq!(answer.by, By::Slack);
        assert_eq!(status, ResolvedStatus::AnsweredInSlack);
        let ans_map = answer.answers.as_ref().unwrap();
        assert_eq!(ans_map["Language?"], "Rust");
        assert_eq!(ans_map["Linters?"], "clippy, fmt");
        assert!(summary.contains("Rust") && summary.contains("clippy, fmt"));
        assert!(crate::ask::hook_output(&batch, &answer).is_some());

        // 7. Custom Reply Modal + view_submission parsing.
        let modal = render_custom_reply_modal(
            "asksmall1",
            0,
            "Which DB?",
            "D0123456789",
            "1700000000.000100",
        );
        assert_eq!(modal["type"], "modal");
        assert_eq!(modal["callback_id"], MODAL_CUSTOM_CALLBACK_ID);

        let submit_modal = json!({
            "type": "view_submission",
            "user": { "id": "U0123456789" },
            "view": {
                "callback_id": MODAL_CUSTOM_CALLBACK_ID,
                "private_metadata": modal["private_metadata"],
                "state": {
                    "values": {
                        "custom_reply_block": {
                            "custom_reply_input": { "value": "Use LibSQL instead" }
                        }
                    }
                }
            }
        });
        let modal_action = parse_interaction(&submit_modal).unwrap();
        let (modal_ans, modal_summary, _) = build_ask_answer(&single_small, &modal_action).unwrap();
        assert_eq!(
            modal_ans.answers.as_ref().unwrap()["Which DB should we use?"],
            "Use LibSQL instead"
        );
        assert!(modal_summary.contains("Use LibSQL instead"));

        // 8. Settled receipt is conversational with minimal quiet footer and zero leaks.
        for (resolved_status, expected_footer) in [
            (ResolvedStatus::AnsweredInSlack, "已确认"),
            (ResolvedStatus::AnsweredLocally, "已确认"),
            (ResolvedStatus::Expired, "已过期"),
            (ResolvedStatus::Denied, "已取消"),
            (ResolvedStatus::NotWaiting, "已过期"),
        ] {
            let receipt = render_resolved_blocks(
                &ask_card_header(&single_small),
                "已选：Postgres",
                resolved_status,
            );
            assert_conversational_zero_leak(&receipt);
            assert_eq!(receipt[1]["elements"][0]["text"], expected_footer);
        }
    }

    #[test]
    fn reply_markers_translate_sessions_buttons_and_confirms() {
        let line = chat::Line {
            sessions: vec!["SLOTAPI1".into(), "SLOTWEB1".into()],
            session_states: [
                ("SLOTAPI1".to_string(), "working".to_string()),
                ("SLOTWEB1".to_string(), "dropped".to_string()),
            ]
            .into(),
            buttons: vec!["先不用".into(), "找回 api".into(), "删除 old-db".into()],
            proposals: vec![
                chat::Proposal {
                    action: "restore".into(),
                    slot_id: "SLOTAPI1".into(),
                    yes: vec!["找回 api".into()],
                },
                chat::Proposal {
                    action: "purge".into(),
                    slot_id: "SLOTOLD1".into(),
                    yes: vec!["删除 old-db".into()],
                },
            ],
            ..chat::Line::message("m-42", "2026-12-06T00:00:00Z", chat::FROM_MOSS, "ok")
        };

        let mut blocks = vec![json!({ "type": "markdown", "text": "ok" })];
        let empty_names = std::collections::HashMap::new();
        append_reply_marker_blocks(
            &mut blocks,
            &line,
            "slack:T0123456789:D0123456789:1700000000.000100",
            &empty_names,
        );

        assert_eq!(blocks.len(), 3);
        assert_eq!(blocks[1]["type"], "context");
        let ctx_text = blocks[1]["elements"][0]["text"].as_str().unwrap();
        assert!(ctx_text.contains("`SLOTAPI1` (working)"), "{ctx_text}");
        assert!(ctx_text.contains("`SLOTWEB1` (dropped)"), "{ctx_text}");

        assert_eq!(blocks[2]["type"], "actions");
        let elems = blocks[2]["elements"].as_array().unwrap();
        assert_eq!(elems.len(), 3);

        // Regular button: neutral style, moss_reply_btn: prefix.
        assert_eq!(elems[0]["action_id"], format!("{ACTION_REPLY_BTN_PREFIX}0"));
        assert!(elems[0].get("style").is_none());

        // Non-destructive confirm (restore): primary style, moss_reply_confirm: prefix.
        assert_eq!(
            elems[1]["action_id"],
            format!("{ACTION_REPLY_CONFIRM_PREFIX}1")
        );
        assert_eq!(elems[1]["style"], "primary");

        // Destructive confirm (purge): danger style, moss_reply_confirm: prefix.
        assert_eq!(
            elems[2]["action_id"],
            format!("{ACTION_REPLY_CONFIRM_PREFIX}2")
        );
        assert_eq!(elems[2]["style"], "danger");

        // Roundtrip parse both regular and confirm button payloads.
        let confirm_payload = json!({
            "type": "block_actions",
            "user": { "id": "U0123456789" },
            "channel": { "id": "D0123456789" },
            "message": { "ts": "1700000000.000200", "thread_ts": "1700000000.000100" },
            "actions": [{
                "action_id": elems[2]["action_id"],
                "value": elems[2]["value"],
            }]
        });
        let parsed = parse_reply_button_interaction(&confirm_payload)
            .unwrap()
            .expect("should parse confirm button");
        assert_eq!(parsed.user_id, "U0123456789");
        assert_eq!(parsed.channel_id, "D0123456789");
        assert_eq!(parsed.message_ts, "1700000000.000200");
        assert_eq!(parsed.thread_ts.as_deref(), Some("1700000000.000100"));
        assert_eq!(parsed.label, "删除 old-db");
        assert_eq!(
            parsed.chat_key,
            "slack:T0123456789:D0123456789:1700000000.000100"
        );
        assert!(parsed.is_confirm);
        assert_eq!(parsed.proposal_id.as_deref(), Some("m-42"));

        let regular_payload = json!({
            "type": "block_actions",
            "user": { "id": "U0222222222" },
            "channel": { "id": "C0123456789" },
            "message": { "ts": "1700000000.000300" },
            "actions": [{
                "action_id": elems[0]["action_id"],
                "value": elems[0]["value"],
            }]
        });
        let parsed_reg = parse_reply_button_interaction(&regular_payload)
            .unwrap()
            .expect("should parse regular button");
        assert!(!parsed_reg.is_confirm);
        assert_eq!(parsed_reg.label, "先不用");
        assert_eq!(parsed_reg.thread_ts, None);
        assert_eq!(parsed_reg.proposal_id, None);

        // Non-reply Ask card action returns Ok(None) so parse_interaction handles it.
        let ask_payload = json!({
            "type": "block_actions",
            "user": { "id": "U0123456789" },
            "actions": [{ "action_id": ACTION_PERM_ALLOW, "value": "ask1" }]
        });
        assert_eq!(parse_reply_button_interaction(&ask_payload).unwrap(), None);
    }

    #[test]
    fn reply_markers_respect_button_truncation_five_per_row_and_50_block_cap() {
        let long_label = format!(
            concat!("{} xox", "b-1234567890-secret12345"),
            "a".repeat(90)
        );
        let line = chat::Line {
            buttons: vec![
                long_label,
                "btn-2".into(),
                "btn-3".into(),
                "btn-4".into(),
                "btn-5".into(),
                "btn-6".into(),
                "btn-7".into(),
            ],
            ..chat::Line::message("m-99", "t", chat::FROM_MOSS, "hi")
        };

        let mut blocks = Vec::new();
        let empty_names = std::collections::HashMap::new();
        append_reply_marker_blocks(
            &mut blocks,
            &line,
            "slack:T0123456789:C0123456789",
            &empty_names,
        );
        assert_eq!(blocks.len(), 2, "7 buttons split into 5 + 2 actions blocks");
        assert_eq!(blocks[0]["elements"].as_array().unwrap().len(), 5);
        assert_eq!(blocks[1]["elements"].as_array().unwrap().len(), 2);

        let first_text = blocks[0]["elements"][0]["text"]["text"].as_str().unwrap();
        assert!(
            first_text.chars().count() <= BUTTON_TEXT_MAX,
            "display label must be <= 75 chars: len={}",
            first_text.chars().count()
        );
        let serialized = serde_json::to_string(&blocks).unwrap();
        assert!(!serialized.contains("xoxb-"), "secret leaked in button");

        // Never exceeds 50 blocks total.
        let mut near_full: Vec<Value> = (0..49)
            .map(|i| json!({ "type": "markdown", "text": format!("b{i}") }))
            .collect();
        append_reply_marker_blocks(
            &mut near_full,
            &line,
            "slack:T0123456789:C0123456789",
            &empty_names,
        );
        assert_eq!(near_full.len(), SLACK_MAX_BLOCKS_PER_MSG);

        // Tampered confirm action_id with `"confirm": false` stays fail-closed `is_confirm == true`.
        let tampered = json!({
            "type": "block_actions",
            "user": { "id": "U0123456789" },
            "channel": { "id": "D0123456789" },
            "message": { "ts": "1700000000.000500" },
            "actions": [{
                "action_id": format!("{ACTION_REPLY_CONFIRM_PREFIX}0"),
                "value": json!({ "label": "删除 api", "chat_key": "slack:T0123456789:D0123456789", "confirm": false }).to_string(),
            }]
        });
        let parsed = parse_reply_button_interaction(&tampered).unwrap().unwrap();
        assert!(parsed.is_confirm);
        assert!(!parsed.is_ext_shared_channel);
    }

    #[test]
    fn reply_button_bounds_heavy_escape_value_json_and_extracts_ext_shared() {
        // 1. Heavy JSON escaping (`"`, `\`, control chars, multi-byte UTF-8) stays <= 2000 bytes.
        let quote_label = "\"".repeat(1500);
        let slash_label = "\\".repeat(1500);
        let ctrl_label = format!("go{}", "\u{0001}".repeat(1500));
        let cjk_label = "部署".repeat(1200);
        let line = chat::Line {
            buttons: vec![quote_label, slash_label, ctrl_label, cjk_label],
            ..chat::Line::message("m-heavy", "t", chat::FROM_MOSS, "hi")
        };

        let mut blocks = Vec::new();
        let empty_names = std::collections::HashMap::new();
        append_reply_marker_blocks(
            &mut blocks,
            &line,
            "slack:T0123456789:C0123456789:1700000000.000100",
            &empty_names,
        );
        assert_eq!(blocks.len(), 1);
        let elems = blocks[0]["elements"].as_array().unwrap();
        assert_eq!(elems.len(), 4);
        for (i, elem) in elems.iter().enumerate() {
            let val_str = elem["value"].as_str().expect("button value string");
            assert!(
                val_str.len() <= BUTTON_VALUE_MAX_BYTES,
                "button {i} value exceeded 2000 bytes: len={}",
                val_str.len()
            );
            // Must remain valid JSON round-trippable by `parse_reply_button_interaction`.
            let payload = json!({
                "type": "block_actions",
                "user": { "id": "U0123456789" },
                "channel": { "id": "C0123456789" },
                "message": { "ts": "1700000000.000200" },
                "actions": [{
                    "action_id": elem["action_id"],
                    "value": val_str
                }]
            });
            let parsed = parse_reply_button_interaction(&payload)
                .expect("valid JSON value")
                .expect("recognized reply button");
            assert!(
                !parsed.label.is_empty(),
                "button {i} label must not be empty"
            );
        }

        // 2. Externally shared Slack Connect channel flags extracted from either field.
        let top_level_ext = json!({
            "type": "block_actions",
            "is_ext_shared_channel": true,
            "user": { "id": "U0123456789" },
            "channel": { "id": "C0123456789" },
            "message": { "ts": "1700000000.000200" },
            "actions": [{
                "action_id": format!("{ACTION_REPLY_BTN_PREFIX}0"),
                "value": json!({ "label": "ok", "chat_key": "slack:T0123456789:C0123456789", "confirm": false }).to_string()
            }]
        });
        assert!(
            parse_reply_button_interaction(&top_level_ext)
                .unwrap()
                .unwrap()
                .is_ext_shared_channel
        );

        let channel_nested_ext = json!({
            "type": "block_actions",
            "user": { "id": "U0123456789" },
            "channel": { "id": "C0123456789", "is_ext_shared": true },
            "message": { "ts": "1700000000.000200" },
            "actions": [{
                "action_id": format!("{ACTION_REPLY_BTN_PREFIX}0"),
                "value": json!({ "label": "ok", "chat_key": "slack:T0123456789:C0123456789", "confirm": false }).to_string()
            }]
        });
        assert!(
            parse_reply_button_interaction(&channel_nested_ext)
                .unwrap()
                .unwrap()
                .is_ext_shared_channel
        );
    }

    #[test]
    fn skill_approval_renders_diff_card_redacts_secrets_and_resolved_receipt() {
        use crate::skills_user::{
            GuardFinding, GuardReport, GuardVerdict, LintCode, LintWarning, ProposalStatus,
            SkillProposal, PROPOSAL_SCHEMA,
        };

        let sha = "a".repeat(64);
        let proposal = SkillProposal {
            schema: PROPOSAL_SCHEMA,
            id: "01JABCDEF1234567890ABCDEFG".into(),
            skill_name: "deploy-check".into(),
            summary: "Add canary verification <!here>".into(),
            content: "---\nname: deploy-check\n---\nCheck canary.\n".into(),
            content_sha256: sha.clone(),
            diff_preview: concat!("--- /dev/null\n+++ skills-user/deploy-check/SKILL.md\n+@@ -0,0 +1,2 @@\n+Authorization: Bearer super_secret_token_99999\n+token=xox", "b-1234567890-abcdef123456\n+```evil```\n").into(),
            guard: GuardReport {
                verdict: GuardVerdict::Caution,
                findings: vec![GuardFinding {
                    rule: "caution-chmod".into(),
                    severity: GuardVerdict::Caution,
                    detail: "line 4: permission change command (`chmod`)".into(),
                }],
            },
            lint_warnings: vec![LintWarning {
                code: LintCode::OversizedBody,
                message: "skill is slightly long".into(),
            }],
            status: ProposalStatus::Pending,
            created_at: "2026-12-06T00:00:00Z".into(),
            decided_at: None,
            decided_by: None,
        };

        let blocks = render_skill_proposal_blocks(&proposal);
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0]["type"], "section");
        assert_eq!(blocks[1]["type"], "context");
        assert!(blocks.iter().all(|b| b["type"] != "actions"
            && b["type"] != "header"
            && b.get("accessory").is_none()));

        let serialized = serde_json::to_string(&blocks).unwrap();
        assert!(
            !serialized.contains("super_secret_token_99999"),
            "Bearer secret leaked in skill message: {serialized}"
        );
        assert!(
            !serialized.contains(concat!("xox", "b-1234567890")),
            "Slack token leaked in skill message: {serialized}"
        );
        assert!(
            !serialized.contains("<!here>"),
            "broadcast mention must be neutralized: {serialized}"
        );
        assert!(
            !serialized.contains(&proposal.id),
            "ULID leaked: {serialized}"
        );
        assert!(
            !serialized.contains("skills-user/"),
            "path leaked: {serialized}"
        );
        assert!(serialized.contains("deploy-check"), "{serialized}");
        assert!(serialized.contains(PENDING_FOOTER_ZH), "{serialized}");

        // Historical button click payload still roundtrips cleanly through `parse_skill_approval_interaction`.
        let expected_val = format!("{}:{sha}", proposal.id);
        let legacy_click = json!({
            "type": "block_actions",
            "user": { "id": "U0OWNER123" },
            "channel": { "id": "D0OWNER123" },
            "message": { "ts": "1700000000.000100" },
            "actions": [{
                "action_id": format!("{ACTION_SKILL_APPROVE_PREFIX}{}", proposal.id),
                "value": expected_val,
            }]
        });
        let roundtrip = parse_skill_approval_interaction(&legacy_click)
            .unwrap()
            .expect("should roundtrip legacy skill button");
        assert_eq!(roundtrip.proposal_id, proposal.id);
        assert_eq!(
            roundtrip.expected_content_sha256.as_deref(),
            Some(sha.as_str())
        );
        assert!(roundtrip.approve);

        // Fallback text is bounded and sanitized.
        let fallback = skill_proposal_fallback_text(&proposal);
        assert!(!fallback.contains("<!here>"));
        assert!(fallback.contains("deploy-check"));

        // Settled receipts contain zero interactive elements and quiet minimal footer.
        for (approved, expected_footer) in [(true, "已确认"), (false, "已取消")] {
            let receipt = render_skill_resolved_blocks("deploy-check", approved, "U0OWNER123");
            assert_eq!(receipt.len(), 2);
            assert!(
                receipt.iter().all(|b| b["type"] != "actions"
                    && b["type"] != "header"
                    && b.get("accessory").is_none()),
                "resolved receipt must have zero interactive elements: {receipt:?}"
            );
            let txt = serde_json::to_string(&receipt).unwrap();
            assert!(!txt.contains("skills-user/"), "{txt}");
            assert!(!txt.contains("已锁定"), "{txt}");
            assert_eq!(receipt[1]["elements"][0]["text"], expected_footer);
        }
    }

    #[test]
    fn skill_approval_parses_approve_reject_and_ignores_unrelated_actions() {
        let approve_payload = json!({
            "type": "block_actions",
            "user": { "id": "U0123456789" },
            "channel": { "id": "D0123456789" },
            "message": { "ts": "1700000000.000100" },
            "actions": [{
                "action_id": format!("{ACTION_SKILL_APPROVE_PREFIX}01JPROP001"),
                "value": "01JPROP001"
            }]
        });
        let parsed = parse_skill_approval_interaction(&approve_payload)
            .unwrap()
            .expect("should parse approve");
        assert_eq!(parsed.proposal_id, "01JPROP001");
        assert_eq!(parsed.expected_content_sha256, None);
        assert!(parsed.approve);
        assert_eq!(parsed.user_id, "U0123456789");
        assert_eq!(parsed.channel_id, "D0123456789");
        assert_eq!(parsed.message_ts, "1700000000.000100");
        assert!(!parsed.is_ext_shared_channel);

        // Digest-bound button value (`<proposal_id>:<sha256>`) parses cleanly.
        let digest = "0123456789abcdef".repeat(4);
        let digest_payload = json!({
            "type": "block_actions",
            "user": { "id": "U0123456789" },
            "channel": { "id": "D0123456789" },
            "message": { "ts": "1700000000.000150" },
            "actions": [{
                "action_id": format!("{ACTION_SKILL_APPROVE_PREFIX}01JPROP001"),
                "value": format!("01JPROP001:{digest}")
            }]
        });
        let parsed_digest = parse_skill_approval_interaction(&digest_payload)
            .unwrap()
            .expect("should parse digest-bound approve");
        assert_eq!(parsed_digest.proposal_id, "01JPROP001");
        assert_eq!(
            parsed_digest.expected_content_sha256.as_deref(),
            Some(digest.as_str())
        );

        // Malformed SHA-256 digest in value fails closed.
        let bad_digest = json!({
            "type": "block_actions",
            "user": { "id": "U0123456789" },
            "actions": [{
                "action_id": format!("{ACTION_SKILL_APPROVE_PREFIX}01JPROP001"),
                "value": "01JPROP001:not-a-valid-sha"
            }]
        });
        assert!(parse_skill_approval_interaction(&bad_digest).is_err());

        let reject_payload = json!({
            "type": "block_actions",
            "is_ext_shared_channel": true,
            "user": { "id": "U0999999999" },
            "channel": { "id": "C0123456789" },
            "message": { "ts": "1700000000.000200" },
            "actions": [{
                "action_id": format!("{ACTION_SKILL_REJECT_PREFIX}01JPROP002"),
                "value": "01JPROP002"
            }]
        });
        let parsed_rej = parse_skill_approval_interaction(&reject_payload)
            .unwrap()
            .expect("should parse reject");
        assert_eq!(parsed_rej.proposal_id, "01JPROP002");
        assert!(!parsed_rej.approve);
        assert!(parsed_rej.is_ext_shared_channel);

        // Mismatched action_id suffix and value fail closed.
        let mismatched = json!({
            "type": "block_actions",
            "user": { "id": "U0123456789" },
            "actions": [{
                "action_id": format!("{ACTION_SKILL_APPROVE_PREFIX}01JPROP001"),
                "value": "01JPROP999"
            }]
        });
        assert!(parse_skill_approval_interaction(&mismatched).is_err());

        // Path traversal proposal ID fails closed.
        let traversal = json!({
            "type": "block_actions",
            "user": { "id": "U0123456789" },
            "actions": [{
                "action_id": format!("{ACTION_SKILL_APPROVE_PREFIX}../evil"),
                "value": "../evil"
            }]
        });
        assert!(parse_skill_approval_interaction(&traversal).is_err());

        // Unrelated Ask card and reply button actions return Ok(None).
        let ask_payload = json!({
            "type": "block_actions",
            "user": { "id": "U0123456789" },
            "actions": [{ "action_id": ACTION_PERM_ALLOW, "value": "ask1" }]
        });
        assert_eq!(
            parse_skill_approval_interaction(&ask_payload).unwrap(),
            None
        );

        let reply_payload = json!({
            "type": "block_actions",
            "user": { "id": "U0123456789" },
            "actions": [{ "action_id": format!("{ACTION_REPLY_BTN_PREFIX}0"), "value": "{}" }]
        });
        assert_eq!(
            parse_skill_approval_interaction(&reply_payload).unwrap(),
            None
        );

        let modal_payload = json!({
            "type": "view_submission",
            "user": { "id": "U0123456789" }
        });
        assert_eq!(
            parse_skill_approval_interaction(&modal_payload).unwrap(),
            None
        );
    }

    #[test]
    fn step_up_card_redacts_secrets_roundtrips_and_renders_readonly_receipt() {
        use crate::slack::step_up::{
            StepUpActionKind, StepUpRequest, StepUpStatus, STEP_UP_TIMEOUT_MS,
        };

        let digest = "0123456789abcdef".repeat(4);
        let req = StepUpRequest {
            id: "01JSTEPUP0000000000000001".into(),
            turn_id: "turn-042".into(),
            action_kind: StepUpActionKind::PrivilegedShell,
            action_summary: concat!(
                "Deploy with xox",
                "b-1234567890-abcdef123456 Bearer secret_tok_999 <!here> ```evil```"
            )
            .into(),
            action_digest: digest.clone(),
            taint_sources: vec![
                "slack:channel:C0123456789 user:U0999999999".into(),
                concat!("leak xox", "p-1234567890-abcdef123456").into(),
            ],
            origin_channel: Some("C0123456789".into()),
            origin_thread_ts: Some("1760000000.000100".into()),
            created_at_ms: NOW,
            expires_at_ms: NOW + STEP_UP_TIMEOUT_MS,
            status: StepUpStatus::Pending,
            decided_by: None,
            decided_at_ms: None,
            decision_reason: None,
            pushed_message_ts: None,
            pushed_channel_id: None,
            pushed_thread_ts: None,
        };

        let blocks = build_step_up_approval_blocks(&req);
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0]["type"], "section");
        assert_eq!(blocks[1]["type"], "context");
        assert!(blocks.iter().all(|b| b["type"] != "actions"
            && b["type"] != "header"
            && b.get("accessory").is_none()));

        let serialized = serde_json::to_string(&blocks).unwrap();
        assert!(
            !serialized.contains(concat!("xox", "b-1234567890")),
            "bot token leaked: {serialized}"
        );
        assert!(
            !serialized.contains(concat!("xox", "p-1234567890")),
            "user token leaked: {serialized}"
        );
        assert!(
            !serialized.contains("secret_tok_999"),
            "Bearer token leaked: {serialized}"
        );
        assert!(
            !serialized.contains("<!here>"),
            "broadcast mention leaked: {serialized}"
        );
        assert!(!serialized.contains(&req.id), "ULID leaked: {serialized}");
        assert!(serialized.contains(PENDING_FOOTER_ZH), "{serialized}");

        let fallback = step_up_fallback_text(&req);
        assert!(!fallback.contains(concat!("xox", "b-1234567890")));
        assert!(!fallback.contains("<!here>"));

        let expected_prefix = &digest[..16];
        let expected_val = format!("{}:{expected_prefix}", req.id);

        // Historical Approve button click still parses cleanly.
        let approve_payload = json!({
            "type": "block_actions",
            "user": { "id": "U0123456789" },
            "channel": { "id": "D0123456789" },
            "message": { "ts": "1760000000.000200" },
            "actions": [{
                "action_id": format!("{ACTION_STEP_UP_APPROVE_PREFIX}{expected_val}"),
                "value": expected_val,
            }]
        });
        let parsed = parse_step_up_interaction(&approve_payload).expect("should parse approve");
        assert_eq!(parsed.request_id, req.id);
        assert_eq!(parsed.digest_prefix, expected_prefix);
        assert!(parsed.approve);
        assert_eq!(parsed.user_id, "U0123456789");
        assert_eq!(parsed.channel_id.as_deref(), Some("D0123456789"));
        assert_eq!(parsed.message_ts.as_deref(), Some("1760000000.000200"));
        assert!(!parsed.is_ext_shared_channel);

        // Historical Deny click on an externally shared channel still parses cleanly.
        let deny_payload = json!({
            "type": "block_actions",
            "user": { "id": "U0999999999" },
            "channel": { "id": "C0123456789", "is_ext_shared": true },
            "message": { "ts": "1760000000.000300" },
            "actions": [{
                "action_id": format!("{ACTION_STEP_UP_DENY_PREFIX}{expected_val}"),
                "value": expected_val,
            }]
        });
        let parsed_deny = parse_step_up_interaction(&deny_payload).expect("should parse deny");
        assert_eq!(parsed_deny.request_id, req.id);
        assert!(!parsed_deny.approve);
        assert!(parsed_deny.is_ext_shared_channel);

        // Also accepts `<id>`-only action_id suffix when `value` carries `<id>:<sha16>`.
        let id_only_suffix = json!({
            "type": "block_actions",
            "user": { "id": "U0123456789" },
            "actions": [{
                "action_id": format!("{ACTION_STEP_UP_APPROVE_PREFIX}{}", req.id),
                "value": expected_val,
            }]
        });
        let parsed_short = parse_step_up_interaction(&id_only_suffix).expect("id-only suffix ok");
        assert_eq!(parsed_short.request_id, req.id);
        assert_eq!(parsed_short.channel_id, None);
        assert_eq!(parsed_short.message_ts, None);

        // Fail-closed on tampered digest, mismatched ID, short digest, traversal, or unrelated action.
        let tampered_sha = json!({
            "type": "block_actions",
            "user": { "id": "U0123456789" },
            "actions": [{
                "action_id": format!("{ACTION_STEP_UP_APPROVE_PREFIX}{}:{expected_prefix}", req.id),
                "value": format!("{}:ffffffffffffffff", req.id),
            }]
        });
        assert_eq!(parse_step_up_interaction(&tampered_sha), None);

        let short_sha = json!({
            "type": "block_actions",
            "user": { "id": "U0123456789" },
            "actions": [{
                "action_id": format!("{ACTION_STEP_UP_APPROVE_PREFIX}{}", req.id),
                "value": format!("{}:01234567", req.id),
            }]
        });
        assert_eq!(parse_step_up_interaction(&short_sha), None);

        let traversal = json!({
            "type": "block_actions",
            "user": { "id": "U0123456789" },
            "actions": [{
                "action_id": format!("{ACTION_STEP_UP_APPROVE_PREFIX}../evil"),
                "value": format!("../evil:{expected_prefix}"),
            }]
        });
        assert_eq!(parse_step_up_interaction(&traversal), None);

        let unrelated = json!({
            "type": "block_actions",
            "user": { "id": "U0123456789" },
            "actions": [{
                "action_id": ACTION_PERM_ALLOW,
                "value": expected_val,
            }]
        });
        assert_eq!(parse_step_up_interaction(&unrelated), None);

        // Settled receipt has ZERO interactive elements, zero internal leaks, and quiet minimal footer.
        for (approved, expected_footer) in [(true, "已确认"), (false, "已取消")] {
            let receipt = build_step_up_receipt_blocks(&req, approved, "U0123456789");
            assert_eq!(receipt.len(), 2);
            assert!(
                receipt.iter().all(|b| b["type"] != "actions"
                    && b["type"] != "header"
                    && b.get("accessory").is_none()),
                "step-up receipt must have zero interactive elements: {receipt:?}"
            );
            let txt = serde_json::to_string(&receipt).unwrap();
            assert!(!txt.contains(concat!("xox", "b-1234567890")), "{txt}");
            assert!(!txt.contains("secret_tok_999"), "{txt}");
            assert!(!txt.contains("<!here>"), "{txt}");
            assert!(!txt.contains(&req.id), "{txt}");
            assert_eq!(receipt[1]["elements"][0]["text"], expected_footer);
        }

        // Expired Step-Up receipt renders dedicated expired footer with zero buttons.
        let mut expired_req = req.clone();
        expired_req.status = crate::slack::step_up::StepUpStatus::Expired;
        let expired_receipt = build_step_up_receipt_blocks(&expired_req, false, "expired");
        assert_eq!(expired_receipt.len(), 2);
        assert!(
            expired_receipt.iter().all(|b| b["type"] != "actions"
                && b["type"] != "header"
                && b.get("accessory").is_none()),
            "expired receipt must have zero interactive elements: {expired_receipt:?}"
        );
        assert_eq!(expired_receipt[1]["elements"][0]["text"], "已过期");
    }

    #[test]
    fn reply_marker_sessions_resolve_ulids_to_display_names_and_short_prefix() {
        let ulid_named = "01M9R0NQZ3WX96BDHAB8YR7Q9F";
        let ulid_unnamed = "01M9R0NQZ3WX96BDHAB8YR7Q9Z";
        let mut states = std::collections::BTreeMap::new();
        states.insert(ulid_named.to_string(), "running".to_string());
        states.insert(ulid_unnamed.to_string(), "idle".to_string());
        let line = chat::Line {
            sessions: vec![ulid_named.into(), ulid_unnamed.into()],
            session_states: states,
            ..chat::Line::message("m-ulid", "2026-12-15T00:00:00Z", chat::FROM_MOSS, "done")
        };

        let mut names = std::collections::HashMap::new();
        names.insert(ulid_named.to_string(), "leader-beta".to_string());

        let mut blocks = Vec::new();
        append_reply_marker_blocks(
            &mut blocks,
            &line,
            "slack:T0123456789:D0123456789:1700000000.000100",
            &names,
        );
        assert_eq!(blocks.len(), 1);
        let ctx_text = blocks[0]["elements"][0]["text"].as_str().unwrap();
        assert!(ctx_text.contains("`leader-beta` (running)"), "{ctx_text}");
        assert!(ctx_text.contains("`01M9R0NQ` (idle)"), "{ctx_text}");
        assert!(
            !ctx_text.contains(ulid_named) && !ctx_text.contains(ulid_unnamed),
            "raw 26-char ULID must never appear in Slack sessions footer: {ctx_text}"
        );
    }

    #[test]
    fn stall_card_renders_keep_and_abort_buttons_and_parses_fail_closed() {
        let blocks =
            render_stall_card_blocks("1796695000000-abc123", "No progress for 3 min", true);
        assert_eq!(blocks.len(), 2);
        let elems = blocks[1]["elements"].as_array().unwrap();
        assert_eq!(elems.len(), 2);
        assert_eq!(
            elems[0]["action_id"],
            format!("{ACTION_TURN_KEEP_PREFIX}1796695000000-abc123")
        );
        assert_eq!(
            elems[1]["action_id"],
            format!("{ACTION_TURN_ABORT_PREFIX}1796695000000-abc123")
        );
        assert_eq!(elems[1]["style"], "danger");

        let keep_payload = json!({
            "type": "block_actions",
            "user": { "id": "U0123456789" },
            "channel": { "id": "D0123456789" },
            "message": { "ts": "1733000001.000100" },
            "actions": [{
                "action_id": format!("{ACTION_TURN_KEEP_PREFIX}1796695000000-abc123"),
                "value": "1796695000000-abc123"
            }]
        });
        let keep = parse_turn_control_interaction(&keep_payload).unwrap();
        assert!(!keep.abort);
        assert_eq!(keep.msg_id, "1796695000000-abc123");

        let abort_payload = json!({
            "type": "block_actions",
            "user": { "id": "U0123456789" },
            "channel": { "id": "D0123456789" },
            "message": { "ts": "1733000001.000100" },
            "actions": [{
                "action_id": format!("{ACTION_TURN_ABORT_PREFIX}1796695000000-abc123"),
                "value": "1796695000000-abc123"
            }]
        });
        let abort = parse_turn_control_interaction(&abort_payload).unwrap();
        assert!(abort.abort);

        // Tampered suffix/value mismatch and empty suffix both fail closed.
        let tampered = json!({
            "type": "block_actions",
            "user": { "id": "U0123456789" },
            "actions": [{
                "action_id": format!("{ACTION_TURN_ABORT_PREFIX}other-id"),
                "value": "1796695000000-abc123"
            }]
        });
        assert_eq!(parse_turn_control_interaction(&tampered), None);

        let empty_suffix = json!({
            "type": "block_actions",
            "user": { "id": "U0123456789" },
            "actions": [{
                "action_id": ACTION_TURN_ABORT_PREFIX,
                "value": "1796695000000-abc123"
            }]
        });
        assert_eq!(parse_turn_control_interaction(&empty_suffix), None);
    }

    #[test]
    fn feedback_buttons_render_and_parse_fail_closed() {
        let mut blocks = Vec::new();
        append_feedback_buttons_block(&mut blocks, "1796695000000-fb1", true);
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0]["type"], "context_actions");
        assert_eq!(blocks[0]["elements"][0]["type"], "feedback_buttons");
        assert_eq!(
            blocks[0]["elements"][0]["action_id"],
            format!("{ACTION_FEEDBACK_PREFIX}1796695000000-fb1")
        );

        let pos_payload = json!({
            "type": "block_actions",
            "user": { "id": "U0123456789" },
            "channel": { "id": "D0123456789" },
            "message": {
                "ts": "1733000002.000100",
                "text": "Fallback summary",
                "blocks": [
                    { "type": "section", "text": { "type": "mrkdwn", "text": "Build green across all targets." } },
                    { "type": "context_actions", "elements": [{ "type": "feedback_buttons", "action_id": format!("{ACTION_FEEDBACK_PREFIX}1796695000000-fb1") }] }
                ]
            },
            "actions": [{
                "action_id": format!("{ACTION_FEEDBACK_PREFIX}1796695000000-fb1"),
                "value": "positive:1796695000000-fb1"
            }]
        });
        let parsed = parse_feedback_interaction(&pos_payload).unwrap();
        assert_eq!(parsed.msg_id, "1796695000000-fb1");
        assert!(parsed.positive);
        assert_eq!(
            parsed.message_text.as_deref(),
            Some("Build green across all targets.")
        );

        let text_fallback_payload = json!({
            "type": "block_actions",
            "user": { "id": "U0123456789" },
            "channel": { "id": "D0123456789" },
            "message": {
                "ts": "1733000003.000100",
                "text": "Proactive digest finished.\n有帮助 · 需改进",
                "blocks": [
                    { "type": "context_actions", "elements": [{ "type": "feedback_buttons", "action_id": format!("{ACTION_FEEDBACK_PREFIX}1796695000000-fb2") }] }
                ]
            },
            "actions": [{
                "action_id": format!("{ACTION_FEEDBACK_PREFIX}1796695000000-fb2"),
                "value": "negative:1796695000000-fb2"
            }]
        });
        let parsed_fb = parse_feedback_interaction(&text_fallback_payload).unwrap();
        assert_eq!(
            parsed_fb.message_text.as_deref(),
            Some("Proactive digest finished.")
        );

        let mismatched = json!({
            "type": "block_actions",
            "user": { "id": "U0123456789" },
            "actions": [{
                "action_id": format!("{ACTION_FEEDBACK_PREFIX}id-a"),
                "value": "negative:id-b"
            }]
        });
        assert_eq!(parse_feedback_interaction(&mismatched), None);
    }

    #[test]
    fn plan_and_task_card_blocks_render_and_fallback_cleanly() {
        let tasks = vec![
            PlanTask {
                task_id: "s1".into(),
                title: "核查日志".into(),
                status: PlanTaskStatus::Complete,
                details: Some("确认连接正常".into()),
                output: None,
            },
            PlanTask {
                task_id: "s2".into(),
                title: "跑回归测试".into(),
                status: PlanTaskStatus::InProgress,
                details: None,
                output: None,
            },
        ];
        let plan = render_plan_block("排查同步延迟", &tasks);
        assert_eq!(plan["type"], "plan");
        assert_eq!(plan["tasks"].as_array().unwrap().len(), 2);
        assert_eq!(plan["tasks"][0]["type"], "task_card");
        assert_eq!(plan["tasks"][0]["status"], "complete");
        assert_eq!(plan["tasks"][1]["status"], "in_progress");

        let fallback = render_plan_fallback_mrkdwn("排查同步延迟", &tasks);
        assert!(fallback.contains("*排查同步延迟*"));
        assert!(fallback.contains("● 核查日志"));
        assert!(fallback.contains("◐ 跑回归测试"));
    }

    #[test]
    fn evolve_proposal_cards_render_all_targets_parse_actions_and_render_receipts() {
        use crate::moss::evolution::{
            compute_proposal_sha256, EvolveDecision, EvolveProposal, EvolveStatus, EvolveTarget,
        };

        let make_prop = |target: EvolveTarget, draft: &str| -> EvolveProposal {
            let sha = compute_proposal_sha256(&target, draft);
            EvolveProposal {
                schema: 1,
                id: "01JEVOLVE0001".into(),
                target,
                summary: "Prefer conclusion-first concise replies".into(),
                draft_content: draft.into(),
                content_sha256: sha,
                diff_preview: "--- a/USER.md\n+++ b/USER.md\n+Always lead with conclusion.\n"
                    .into(),
                memory_fallback_note: Some("Lead with conclusion".into()),
                origin_channel: Some("D0123456789".into()),
                origin_thread_ts: None,
                created_at_ms: NOW,
                status: EvolveStatus::Pending,
                decided_by: None,
                decided_at_ms: None,
                snapshot_path: None,
                upgrade_idea_path: None,
                rolled_back_at_ms: None,
            }
        };

        // 1. User proposal renders conversational section + minimal footer with ZERO USER.md / buttons / ULIDs.
        let user_prop = make_prop(EvolveTarget::User, "# User\nAlways lead with conclusion.\n");
        let blocks = render_evolve_proposal_blocks(&user_prop, true);
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0]["type"], "section");
        assert_eq!(blocks[1]["type"], "context");
        assert!(blocks.iter().all(|b| b["type"] != "actions"
            && b["type"] != "header"
            && b.get("accessory").is_none()));
        let rendered_zh = serde_json::to_string(&blocks).unwrap();
        assert!(!rendered_zh.contains("USER.md"), "{rendered_zh}");
        assert!(!rendered_zh.contains("进化提案"), "{rendered_zh}");
        assert!(!rendered_zh.contains(&user_prop.id), "{rendered_zh}");
        assert!(rendered_zh.contains("Prefer conclusion-first concise replies"));
        assert_eq!(blocks[1]["elements"][0]["text"], PENDING_FOOTER_ZH);

        let blocks_en = render_evolve_proposal_blocks(&user_prop, false);
        assert_eq!(blocks_en[1]["elements"][0]["text"], PENDING_FOOTER_EN);

        // Historical button click still parses cleanly for Apply.
        let sha16 = &user_prop.content_sha256[..16];
        let click_payload = json!({
            "type": "block_actions",
            "user": { "id": "U0123456789" },
            "channel": { "id": "D0123456789" },
            "message": { "ts": "1733000100.000200" },
            "actions": [{
                "action_id": format!("{ACTION_EVOLVE_APPLY_PREFIX}01JEVOLVE0001"),
                "value": format!("01JEVOLVE0001:{sha16}"),
            }]
        });
        let parsed = parse_evolve_interaction(&click_payload).expect("valid apply click");
        assert_eq!(parsed.proposal_id, "01JEVOLVE0001");
        assert_eq!(parsed.decision, EvolveDecision::Apply);
        assert_eq!(parsed.expected_sha256.len(), 16);
        assert!(user_prop
            .content_sha256
            .starts_with(&parsed.expected_sha256));

        // 2. UpgradeIdea renders natural upgrade suggestion with ZERO buttons / paths.
        let upg_prop = make_prop(
            EvolveTarget::UpgradeIdea {
                dev_session: Some("cc-moss-dev".into()),
                overlay_builtin: Some("moss-slack-chat".into()),
                overlay_draft: Some("# Temp workaround\n".into()),
            },
            "# Upgrade Idea\nAdd retry.\n",
        );
        let upg_blocks = render_evolve_proposal_blocks(&upg_prop, true);
        assert_eq!(upg_blocks.len(), 2);
        assert!(upg_blocks.iter().all(|b| b["type"] != "actions"
            && b["type"] != "header"
            && b.get("accessory").is_none()));
        let upg_json = serde_json::to_string(&upg_blocks).unwrap();
        assert!(upg_json.contains("cc-moss-dev"), "{upg_json}");
        assert!(!upg_json.contains("upgrade-ideas/"), "{upg_json}");

        let upg_sha16 = &upg_prop.content_sha256[..16];
        let dispatch_click = json!({
            "type": "block_actions",
            "user": { "id": "U0123456789" },
            "channel": { "id": "D0123456789" },
            "message": { "ts": "1733000100.000300" },
            "actions": [{
                "action_id": format!("{ACTION_EVOLVE_UPGRADE_DISPATCH_PREFIX}01JEVOLVE0001"),
                "value": format!("01JEVOLVE0001:{upg_sha16}"),
            }]
        });
        let parsed_dispatch = parse_evolve_interaction(&dispatch_click).unwrap();
        assert_eq!(parsed_dispatch.decision, EvolveDecision::DispatchUpgrade);

        // 3. Tampered/short digest or mismatched ID fails closed.
        let bad_sha = json!({
            "type": "block_actions",
            "user": { "id": "U0123456789" },
            "actions": [{
                "action_id": format!("{ACTION_EVOLVE_APPLY_PREFIX}01JEVOLVE0001"),
                "value": "01JEVOLVE0001:deadbeef"
            }]
        });
        assert!(parse_evolve_interaction(&bad_sha).is_none());

        // 4. Settled receipt has ZERO interactive elements and NEVER leaks snapshot/idea paths or ULIDs.
        let mut resolved = upg_prop;
        resolved.status = EvolveStatus::DispatchedUpgrade;
        resolved.decided_by = Some("U0123456789".into());
        resolved.snapshot_path = Some("/tmp/moss/.snapshots/OVERRIDE-MOSS-SLACK-CHAT.md".into());
        resolved.upgrade_idea_path = Some("/tmp/moss/upgrade-ideas/01JEVOLVE0001.md".into());
        let receipt = render_evolve_resolved_blocks(&resolved, true);
        assert_eq!(receipt.len(), 2);
        assert!(receipt.iter().all(|b| b["type"] != "actions"
            && b["type"] != "header"
            && b.get("accessory").is_none()));
        let receipt_json = serde_json::to_string(&receipt).unwrap();
        assert!(!receipt_json.contains(".snapshots/"), "{receipt_json}");
        assert!(!receipt_json.contains("upgrade-ideas/"), "{receipt_json}");
        assert!(!receipt_json.contains(&resolved.id), "{receipt_json}");
        assert!(!receipt_json.contains("此提案卡片已锁定"), "{receipt_json}");
        assert_eq!(receipt[1]["elements"][0]["text"], "已确认");

        let mut mem_resolved = resolved;
        mem_resolved.status = EvolveStatus::SavedMemory;
        let mem_receipt_zh = render_evolve_resolved_blocks(&mem_resolved, true);
        assert_eq!(mem_receipt_zh[1]["elements"][0]["text"], "已保存为长期记忆");
        let mem_receipt_en = render_evolve_resolved_blocks(&mem_resolved, false);
        assert_eq!(
            mem_receipt_en[1]["elements"][0]["text"],
            "Saved to long-term memory"
        );
    }

    #[test]
    fn cron_proposal_render_parse_and_resolved_receipt() {
        use crate::proactive::{
            CronProposal, CronProposalStatus, CronTarget, CronTrigger, CRON_PROPOSAL_SCHEMA,
        };

        let proposal = CronProposal {
            schema: CRON_PROPOSAL_SCHEMA,
            id: "01JCRONPROP001".to_string(),
            name: "Daily Standup Check".to_string(),
            trigger: CronTrigger::Recurring {
                schedule: "0 9 * * 1-5".to_string(),
            },
            target: CronTarget::Session {
                slot_id: "moss".to_string(),
            },
            prompt: "Summarize open PRs and CI status".to_string(),
            proposed_by: "moss".to_string(),
            origin_channel: Some("D0123456789".to_string()),
            origin_thread_ts: Some("1733000100.000100".to_string()),
            next_fires: vec![1_733_040_000_000, 1_733_126_400_000, 1_733_212_800_000],
            created_at_ms: 1_733_000_000_000,
            status: CronProposalStatus::Pending,
            decided_by: None,
            decided_at_ms: None,
            created_job_id: None,
        };

        let blocks = render_cron_proposal_blocks(&proposal, true);
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0]["type"], "section");
        assert_eq!(blocks[1]["type"], "context");
        assert!(blocks.iter().all(|b| b["type"] != "actions"
            && b["type"] != "header"
            && b.get("accessory").is_none()));
        let rendered = serde_json::to_string(&blocks).unwrap();
        assert!(!rendered.contains("定时任务提案"), "{rendered}");
        assert!(!rendered.contains(&proposal.id), "{rendered}");
        assert!(rendered.contains("Daily Standup Check"), "{rendered}");
        assert!(rendered.contains("工作日 09:00"), "{rendered}");
        assert!(
            rendered.contains("Summarize open PRs and CI status"),
            "{rendered}"
        );
        assert_eq!(blocks[1]["elements"][0]["text"], PENDING_FOOTER_ZH);

        let blocks_en = render_cron_proposal_blocks(&proposal, false);
        assert_eq!(blocks_en[1]["elements"][0]["text"], PENDING_FOOTER_EN);

        // Historical Cron button clicks still parse cleanly.
        let approve_payload = json!({
            "type": "block_actions",
            "user": { "id": "U0123456789" },
            "channel": { "id": "D0123456789" },
            "message": { "ts": "1733000100.000400" },
            "actions": [{
                "action_id": format!("{ACTION_CRON_APPROVE_PREFIX}01JCRONPROP001"),
                "value": "01JCRONPROP001",
            }]
        });
        let parsed = parse_cron_interaction(&approve_payload).expect("valid approve click");
        assert_eq!(parsed.proposal_id, "01JCRONPROP001");
        assert!(parsed.approve);
        assert_eq!(parsed.user_id, "U0123456789");
        assert!(!parsed.is_ext_shared_channel);

        let reject_payload = json!({
            "type": "block_actions",
            "user": { "id": "U0123456789" },
            "channel": { "id": "C0SHARED001", "is_ext_shared": true },
            "message": { "ts": "1733000100.000400" },
            "actions": [{
                "action_id": format!("{ACTION_CRON_REJECT_PREFIX}01JCRONPROP001"),
                "value": "01JCRONPROP001",
            }]
        });
        let parsed_reject = parse_cron_interaction(&reject_payload).expect("valid reject click");
        assert!(!parsed_reject.approve);
        assert!(parsed_reject.is_ext_shared_channel);

        // Tampered ID mismatch fails closed.
        let tampered = json!({
            "type": "block_actions",
            "user": { "id": "U0123456789" },
            "actions": [{
                "action_id": format!("{ACTION_CRON_APPROVE_PREFIX}01JCRONPROP001"),
                "value": "01JCRONOTHER",
            }]
        });
        assert!(parse_cron_interaction(&tampered).is_none());

        // Settled receipt has zero interactive elements and never leaks internal job IDs or locked boilerplate.
        let mut resolved = proposal;
        resolved.status = CronProposalStatus::Approved;
        resolved.decided_by = Some("U0123456789".to_string());
        resolved.created_job_id = Some("cron-01jcreated".to_string());
        let receipt = render_cron_resolved_blocks(&resolved, true);
        assert_eq!(receipt.len(), 2);
        assert!(receipt.iter().all(|b| b["type"] != "actions"
            && b["type"] != "header"
            && b.get("accessory").is_none()));
        let receipt_json = serde_json::to_string(&receipt).unwrap();
        assert!(!receipt_json.contains("cron-01jcreated"), "{receipt_json}");
        assert!(!receipt_json.contains("此卡片已锁定"), "{receipt_json}");
        assert_eq!(receipt[1]["elements"][0]["text"], "已确认");
    }

    #[test]
    fn blockkit_english_variants_emit_no_hardcoded_chinese() {
        let perm = mk_new("ask-en-1").permission("Bash", &json!({"command": "cargo test"}));
        let perm_en = render_ask_blocks_lang(&perm, false);
        let perm_str = serde_json::to_string(&perm_en).unwrap();
        assert!(perm_str.contains(PENDING_FOOTER_EN), "{perm_str}");
        assert!(!perm_str.contains("会话"), "{perm_str}");
        assert!(!perm_str.contains("同意"), "{perm_str}");

        let q = mk_new("ask-en-2")
            .question(&json!({
                "questions": [{
                    "question": "Pick one",
                    "options": [{"label": "A", "description": "fast"}]
                }]
            }))
            .unwrap();
        let q_en = render_ask_blocks_lang(&q, false);
        assert_eq!(q_en[1]["elements"][0]["text"], PENDING_OPTIONS_FOOTER_EN);

        let modal_en =
            render_custom_reply_modal_lang("ask-en-2", 0, "Pick one", "D1", "1.0", false);
        assert_eq!(modal_en["title"]["text"], "Custom Reply");
        assert_eq!(modal_en["submit"]["text"], "Submit");

        let resolved_en = render_resolved_blocks_lang(
            &ask_card_header_lang(&perm, false),
            "Selected: A",
            ResolvedStatus::AnsweredInSlack,
            false,
        );
        assert_eq!(resolved_en[1]["elements"][0]["text"], "Confirmed");

        let skill_resolved_en = render_skill_resolved_blocks_lang("deploy", true, "U1", false);
        assert_eq!(skill_resolved_en[1]["elements"][0]["text"], "Confirmed");
        assert!(!serde_json::to_string(&skill_resolved_en)
            .unwrap()
            .contains("可复用技能"));

        let mut line = chat::Line::message("m1", "2026-12-17T00:00:00Z", chat::FROM_MOSS, "hi");
        line.sessions = vec!["slot-1".into()];
        let mut names = std::collections::HashMap::new();
        names.insert("slot-1".into(), "worker-a".into());
        let mut blocks = Vec::new();
        append_reply_marker_blocks_lang(&mut blocks, &line, "slack:T:D:1", &names, false);
        assert!(serde_json::to_string(&blocks)
            .unwrap()
            .contains("*Sessions*:"));
    }

    #[test]
    fn step_up_humanizes_sensitive_write_targets_and_taint_sources_fail_closed() {
        use crate::slack::step_up::{
            StepUpActionKind, StepUpRequest, StepUpStatus, STEP_UP_TIMEOUT_MS,
        };

        let cases = [
            (
                "Write /Users/demo/.local/state/cc-moss/moss/journal/2026-12-17.md",
                "更新今日工作备忘",
                "update today's working notes",
            ),
            (
                "Edit memory/release-notes.md",
                "更新工作笔记",
                "update working notes",
            ),
            (
                "Write /Users/demo/.local/state/cc-moss/moss/threads/topic-a/log.md",
                "更新当前话题记录",
                "update thread notes",
            ),
            (
                "Write /Users/demo/.local/state/cc-moss/moss/todos/sprint.md",
                "更新待办清单",
                "update to-do items",
            ),
            (
                "Write /Users/demo/.local/state/cc-moss/moss/contacts/alice.md",
                "更新同事档案",
                "update colleague notes",
            ),
            (
                "write_file /Users/demo/.local/state/cc-moss/moss/drafts/brief.html",
                "整理待交付文档草稿",
                "update a deliverable draft",
            ),
            (
                "Write /Users/demo/.local/state/cc-moss/moss/MEMORY.md",
                "更新长期记忆或沟通偏好",
                "update long-term memory or preferences",
            ),
            (
                "Edit /Users/demo/.local/state/cc-moss/moss/SOUL.md",
                "更新长期记忆或沟通偏好",
                "update long-term memory or preferences",
            ),
            (
                "Write /Users/demo/.local/state/cc-moss/moss/skills-user/deploy-check/SKILL.md",
                "修改常用技能 `deploy-check`",
                "update reusable skill `deploy-check`",
            ),
            (
                "Edit /Users/demo/Documents/projects/my-app/src/auth.ts",
                "修改项目文件 `my-app/src/auth.ts`",
                "edit project file `my-app/src/auth.ts`",
            ),
            (
                "Write /home/demo/workspace/org-demo/my-app/src/auth.ts",
                "修改项目文件 `my-app/src/auth.ts`",
                "edit project file `my-app/src/auth.ts`",
            ),
            (
                "Edit /Users/demo/Documents/my-app/src/memory/pool.rs",
                "修改项目文件 `src/memory/pool.rs`",
                "edit project file `src/memory/pool.rs`",
            ),
        ];

        for (raw, want_zh, want_en) in cases {
            let (zh, detail_zh) =
                humanize_step_up_summary(StepUpActionKind::SensitiveWrite, raw, true);
            let (en, detail_en) =
                humanize_step_up_summary(StepUpActionKind::SensitiveWrite, raw, false);
            assert_eq!(zh, want_zh, "ZH mismatch for `{raw}`");
            assert_eq!(en, want_en, "EN mismatch for `{raw}`");
            assert!(detail_zh.is_none() && detail_en.is_none());
            assert!(!zh.contains("/Users/") && !zh.contains("/home/"), "{zh}");
            assert!(!en.contains("/Users/") && !en.contains("/home/"), "{en}");
        }

        // Taint source humanization + fail-closed fallback for unknown internal tags/ULIDs.
        let taint_cases = [
            (
                "enrolled_delegation:01J00000000000000000000001:01J00000000000000000000002",
                "来自团队协作会话的进展汇报",
                "from a teammate session update",
            ),
            (
                "enrolled_session:01J00000000000000000000002",
                "来自本机协作会话",
                "from a local teammate session",
            ),
            (
                "delegation:01J00000000000000000000003",
                "来自派发任务的会话汇报",
                "from a delegated task update",
            ),
            (
                "cron:daily-brief",
                "来自后台巡检任务",
                "from a background task",
            ),
            (
                "proactive:patrol",
                "来自后台巡检任务",
                "from a background task",
            ),
            (
                "unknown_protocol:01J00000000000000000000009",
                "包含外部或跨会话上下文",
                "includes external or cross-session context",
            ),
            (
                "internal_snake_tag",
                "包含外部或跨会话上下文",
                "includes external or cross-session context",
            ),
            (
                "01J00000000000000000000008",
                "包含外部或跨会话上下文",
                "includes external or cross-session context",
            ),
        ];
        for (raw, want_zh, want_en) in taint_cases {
            let zh = humanize_taint_source(raw, true);
            let en = humanize_taint_source(raw, false);
            assert_eq!(zh, want_zh, "ZH taint mismatch for `{raw}`");
            assert_eq!(en, want_en, "EN taint mismatch for `{raw}`");
        }

        // Full Step-Up card renders cleanly with zero ULID or internal tag leaks.
        let req = StepUpRequest {
            id: "01J00000000000000000000099".into(),
            turn_id: "turn-demo".into(),
            action_kind: StepUpActionKind::SensitiveWrite,
            action_summary: "Edit /Users/demo/Documents/projects/my-app/src/auth.ts".into(),
            action_digest: "a".repeat(64),
            taint_sources: vec![
                "enrolled_delegation:01J00000000000000000000001:01J00000000000000000000002".into(),
                "mystery_tag:01J00000000000000000000003".into(),
            ],
            origin_channel: Some("D0123456789".into()),
            origin_thread_ts: None,
            created_at_ms: NOW,
            expires_at_ms: NOW + STEP_UP_TIMEOUT_MS,
            status: StepUpStatus::Pending,
            decided_by: None,
            decided_at_ms: None,
            decision_reason: None,
            pushed_message_ts: None,
            pushed_channel_id: None,
            pushed_thread_ts: None,
        };
        let blocks = build_step_up_approval_blocks(&req);
        let serialized = serde_json::to_string(&blocks).unwrap();
        assert!(
            serialized.contains("修改项目文件 `my-app/src/auth.ts`"),
            "{serialized}"
        );
        assert!(
            serialized.contains("来自团队协作会话的进展汇报"),
            "{serialized}"
        );
        assert!(
            serialized.contains("包含外部或跨会话上下文"),
            "{serialized}"
        );
        assert!(serialized.contains(PENDING_FOOTER_ZH), "{serialized}");
        for forbidden in [
            "enrolled_delegation",
            "mystery_tag",
            "01J00000000000000000000001",
            "01J00000000000000000000002",
            "01J00000000000000000000003",
            "/Users/demo",
        ] {
            assert!(
                !serialized.contains(forbidden),
                "Step-Up block leaked `{forbidden}`: {serialized}"
            );
        }
    }
}
