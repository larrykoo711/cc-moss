#[allow(unused_imports)]
use super::*;

pub(super) const ACTION_FEEDBACK_REASON_PREFIX: &str = "moss_fb_reason:";
pub(super) const FEEDBACK_PREVIEW_MAX_CHARS: usize = 120;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SlackFeedbackReasonInteraction {
    pub(super) msg_id: String,
    pub(super) reason_tag: String,
    pub(super) user_id: String,
    pub(super) channel_id: Option<String>,
    pub(super) message_ts: Option<String>,
    pub(super) is_ext_shared_channel: bool,
}

pub(super) fn sanitize_feedback_msg_id(msg_id: &str) -> Option<String> {
    let safe: String = msg_id
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(64)
        .collect();
    (!safe.is_empty()).then_some(safe)
}

pub(super) fn is_valid_feedback_reason_tag(tag: &str) -> bool {
    matches!(
        tag,
        "too_long" | "echoing" | "inaccurate" | "too_ai" | "skip"
    )
}

pub(super) fn build_feedback_reason_blocks(msg_id: &str, zh: bool) -> Option<Vec<Value>> {
    let safe_id = sanitize_feedback_msg_id(msg_id)?;
    let prompt = if zh {
        "方便点一下原因吗？（可选，点完我会马上调整）"
    } else {
        "Quick reason? (optional — helps me adjust right away)"
    };
    let buttons: [(&str, &str); 5] = if zh {
        [
            ("too_long", "太啰嗦"),
            ("echoing", "复述我原话"),
            ("too_ai", "语气太 AI"),
            ("inaccurate", "不够准"),
            ("skip", "跳过"),
        ]
    } else {
        [
            ("too_long", "Too wordy"),
            ("echoing", "Echoing me"),
            ("too_ai", "Too AI-like"),
            ("inaccurate", "Inaccurate"),
            ("skip", "Skip"),
        ]
    };
    let elements: Vec<Value> = buttons
        .into_iter()
        .map(|(tag, label)| {
            json!({
                "type": "button",
                "action_id": format!("{ACTION_FEEDBACK_REASON_PREFIX}{safe_id}:{tag}"),
                "text": {
                    "type": "plain_text",
                    "text": label,
                    "emoji": true
                },
                "value": format!("{safe_id}:{tag}")
            })
        })
        .collect();
    Some(vec![
        json!({
            "type": "context",
            "elements": [{ "type": "mrkdwn", "text": prompt }]
        }),
        json!({
            "type": "actions",
            "elements": elements
        }),
    ])
}

/// Fail-closed parser for 1-tap negative feedback reason buttons
/// (`moss_fb_reason:<msg_id>:too_long|inaccurate|too_ai|skip`).
pub(super) fn parse_feedback_reason_interaction(
    payload: &Value,
) -> Option<SlackFeedbackReasonInteraction> {
    if payload.get("type").and_then(Value::as_str) != Some("block_actions") {
        return None;
    }
    let action = payload
        .get("actions")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())?;
    let action_id = action.get("action_id").and_then(Value::as_str)?;
    let suffix = action_id
        .strip_prefix(ACTION_FEEDBACK_REASON_PREFIX)?
        .trim();
    let (raw_msg_id, raw_tag) = suffix.rsplit_once(':')?;
    let msg_id = raw_msg_id.trim();
    let reason_tag = raw_tag.trim();
    if msg_id.is_empty()
        || msg_id.len() > 64
        || !msg_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        || !is_valid_feedback_reason_tag(reason_tag)
    {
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
    Some(SlackFeedbackReasonInteraction {
        msg_id: msg_id.to_string(),
        reason_tag: reason_tag.to_string(),
        user_id,
        channel_id,
        message_ts,
        is_ext_shared_channel,
    })
}

pub(super) fn collapse_redacted_preview(raw: &str, max_chars: usize) -> String {
    let redacted = redact_text(raw);
    let collapsed: String = redacted.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() <= max_chars {
        return collapsed;
    }
    let mut out: String = collapsed
        .chars()
        .take(max_chars.saturating_sub(1))
        .collect();
    out.push('…');
    out
}

pub(super) fn summarize_reply_text(raw: &str) -> Option<(usize, String)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let chars = trimmed.chars().count();
    let preview = collapse_redacted_preview(trimmed, FEEDBACK_PREVIEW_MAX_CHARS);
    Some((chars, preview))
}

pub(super) fn lookup_moss_reply_summary(
    home: &Path,
    msg_id: &str,
) -> (Option<usize>, Option<String>) {
    let lines = chat::lines(home);
    let found = lines.iter().rev().find(|l| {
        l.state.is_none()
            && l.from.as_deref() == Some(chat::FROM_MOSS)
            && (l.reply_to.as_deref() == Some(msg_id) || l.id == msg_id)
    });
    let Some(line) = found else {
        return (None, None);
    };
    let raw = line.text.as_deref().unwrap_or_default();
    let chars = raw.chars().count();
    let preview = collapse_redacted_preview(raw, FEEDBACK_PREVIEW_MAX_CHARS);
    (Some(chars), Some(preview))
}

/// Fallback lookup in `<moss_home>/feedback-log.jsonl` so follow-up reason-tag clicks
/// on proactive DMs (absent from `chat.jsonl`) inherit the `reply_chars` / `reply_preview`
/// already captured from Slack's `payload["message"]` during the initial thumbs-down click.
pub(super) fn lookup_feedback_log_reply_summary(
    home: &Path,
    msg_id: &str,
) -> (Option<usize>, Option<String>) {
    let log_path = home.join("feedback-log.jsonl");
    if !std::fs::symlink_metadata(&log_path).is_ok_and(|m| m.file_type().is_file()) {
        return (None, None);
    }
    let Ok(raw) = std::fs::read_to_string(&log_path) else {
        return (None, None);
    };
    for line in raw.lines().rev() {
        let Ok(val) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if val.get("msg_id").and_then(Value::as_str) != Some(msg_id) {
            continue;
        }
        let chars = val
            .get("reply_chars")
            .and_then(Value::as_u64)
            .map(|n| n as usize);
        let preview = val
            .get("reply_preview")
            .and_then(Value::as_str)
            .map(str::to_string);
        if chars.is_some() || preview.is_some() {
            return (chars, preview);
        }
    }
    (None, None)
}

pub(super) fn append_feedback_log_record(home: &Path, record: &Value) {
    if store_dir::ensure_private_dir(home).is_err() {
        return;
    }
    let log_path = home.join("feedback-log.jsonl");
    if std::fs::symlink_metadata(&log_path).is_ok_and(|m| m.file_type().is_symlink()) {
        return;
    }
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&log_path)
    {
        use std::io::Write as _;
        let _ = writeln!(f, "{record}");
    }
}

/// Handle Slack `feedback_buttons` thumbs-up / thumbs-down callbacks: always record
/// to `audit.jsonl`, and for Owner DM replies record an enriched style-calibration
/// signal under `<moss_home>/feedback-log.jsonl` (never silently mutating `USER.md`).
#[cfg(test)]
pub(super) fn handle_feedback_interaction(
    state: &Path,
    paths: &Paths,
    cfg: &Config,
    fb: &SlackFeedbackInteraction,
) {
    handle_feedback_interaction_with_api(state, paths, None, None, cfg, fb);
}

pub(super) fn handle_feedback_interaction_with_api(
    state: &Path,
    paths: &Paths,
    api: Option<&dyn SlackApi>,
    bot_token: Option<&str>,
    cfg: &Config,
    fb: &SlackFeedbackInteraction,
) {
    if fb.is_ext_shared_channel {
        log_daemon(
            paths,
            "ignored feedback button from external shared channel",
        );
        return;
    }
    let rating = if fb.positive { "positive" } else { "negative" };
    let is_owner = cfg
        .slack
        .owner_user_id
        .as_deref()
        .map(str::trim)
        .is_some_and(|o| !o.is_empty() && o == fb.user_id);
    let now = now_ms();
    let audit_line = json!({
        "at": rfc3339(now),
        "action": "slack_feedback",
        "msg_id": fb.msg_id,
        "rating": rating,
        "user_id": fb.user_id,
        "owner": is_owner,
        "channel_id": fb.channel_id,
    });
    let _ = append_audit(&audit_path(state), &audit_line.to_string());

    // Only Owner DM (Plane A) feedback writes to Moss's private preference signal log.
    let is_owner_dm = is_owner
        && fb
            .channel_id
            .as_deref()
            .is_some_and(|ch| ch.starts_with('D'));
    if is_owner_dm {
        let home = moss::home_dir(state);
        let (reply_chars, reply_preview) = match lookup_moss_reply_summary(&home, &fb.msg_id) {
            (Some(c), Some(p)) => (Some(c), Some(p)),
            _ => match fb.message_text.as_deref().and_then(summarize_reply_text) {
                Some((c, p)) => (Some(c), Some(p)),
                None => (None, None),
            },
        };
        let line = json!({
            "at": rfc3339(now),
            "msg_id": fb.msg_id,
            "rating": rating,
            "reply_chars": reply_chars,
            "reply_preview": reply_preview,
            "surface": "dm",
            "reason_tag": Value::Null,
        });
        append_feedback_log_record(&home, &line);

        // On thumbs-down in Owner DM, attach a compact 1-row quick-reason button bar.
        if !fb.positive {
            if let (Some(api), Some(token), Some(ch)) = (api, bot_token, fb.channel_id.as_deref()) {
                let zh = crate::i18n::lang() == crate::i18n::Lang::Zh;
                if let Some(blocks) = build_feedback_reason_blocks(&fb.msg_id, zh) {
                    let req = PostMessageRequest {
                        channel: ch.to_string(),
                        text: tr!("Quick reason? (optional)", "方便点一下原因吗？（可选）")
                            .to_string(),
                        thread_ts: None,
                        blocks: Some(blocks),
                    };
                    if let Err(e) = api.chat_post_message(token, &req) {
                        log_daemon(paths, &format!("failed to post feedback reason bar: {e}"));
                    }
                }
            }
        }
    }
}

pub(super) fn handle_feedback_reason_interaction(
    state: &Path,
    paths: &Paths,
    api: &dyn SlackApi,
    bot_token: &str,
    cfg: &Config,
    action: &SlackFeedbackReasonInteraction,
) {
    if action.is_ext_shared_channel {
        log_daemon(
            paths,
            "ignored feedback reason button from external shared channel",
        );
        return;
    }
    let is_owner = cfg
        .slack
        .owner_user_id
        .as_deref()
        .map(str::trim)
        .is_some_and(|o| !o.is_empty() && o == action.user_id);
    let is_owner_dm = is_owner
        && action
            .channel_id
            .as_deref()
            .is_some_and(|ch| ch.starts_with('D'));
    if !is_owner_dm {
        log_daemon(paths, "denied feedback reason button outside Owner DM");
        return;
    }

    let now = now_ms();
    let audit_line = json!({
        "at": rfc3339(now),
        "action": "slack_feedback_reason",
        "msg_id": action.msg_id,
        "reason_tag": action.reason_tag,
        "user_id": action.user_id,
        "channel_id": action.channel_id,
    });
    let _ = append_audit(&audit_path(state), &audit_line.to_string());

    let home = moss::home_dir(state);
    let (reply_chars, reply_preview) = match lookup_moss_reply_summary(&home, &action.msg_id) {
        (Some(c), Some(p)) => (Some(c), Some(p)),
        _ => lookup_feedback_log_reply_summary(&home, &action.msg_id),
    };
    let line = json!({
        "at": rfc3339(now),
        "msg_id": action.msg_id,
        "rating": "negative",
        "reply_chars": reply_chars,
        "reply_preview": reply_preview,
        "surface": "dm",
        "reason_tag": action.reason_tag,
    });
    append_feedback_log_record(&home, &line);

    if let (Some(ch), Some(ts)) = (action.channel_id.as_deref(), action.message_ts.as_deref()) {
        let ack = match action.reason_tag.as_str() {
            "too_long" => tr!(
                "Got it — I'll keep it tighter and straight to the point next turn.",
                "记下了，下轮说短点、直奔重点。"
            ),
            "echoing" => tr!(
                "Got it — I'll skip repeating what you just said and only give the result.",
                "记下了，下轮不复述你刚说过的话，直接给结果。"
            ),
            "too_ai" => tr!(
                "Got it — I'll talk more plainly and naturally next turn.",
                "记下了，下轮说大白话、少点套话。"
            ),
            "inaccurate" => tr!(
                "Got it — I'll double-check facts before replying next turn.",
                "记下了，下轮先核实准了再答。"
            ),
            _ => tr!("Noted, thanks for the feedback.", "记下了，谢谢反馈。"),
        };
        let req = UpdateMessageRequest {
            channel: ch.to_string(),
            ts: ts.to_string(),
            text: ack.to_string(),
            blocks: Some(vec![json!({
                "type": "context",
                "elements": [{ "type": "mrkdwn", "text": ack }]
            })]),
        };
        if let Err(e) = api.chat_update(bot_token, &req) {
            log_daemon(paths, &format!("failed to update feedback reason ack: {e}"));
        }
    }
}

/// Maximum age (30 minutes) for matching an unambiguous single pending confirmation
/// from a top-level Owner DM text reply (when `thread_ts` is absent).
pub(super) const APPROVAL_DM_AMBIGUITY_WINDOW_MS: i64 = 30 * 60 * 1_000;

#[derive(Debug, Clone)]
enum PendingApprovalCandidate {
    Evolve {
        id: String,
        channel: String,
        ts: String,
        thread_ts: Option<String>,
        pushed_at_ms: i64,
    },
    StepUp {
        id: String,
        channel: String,
        ts: String,
        thread_ts: Option<String>,
        pushed_at_ms: i64,
    },
    Cron {
        id: String,
        channel: String,
        ts: String,
        thread_ts: Option<String>,
        pushed_at_ms: i64,
    },
    Skill {
        id: String,
        channel: String,
        ts: String,
        thread_ts: Option<String>,
        pushed_at_ms: i64,
    },
    Ask {
        id: String,
        channel: String,
        ts: String,
        thread_ts: Option<String>,
        pushed_at_ms: i64,
    },
}

impl PendingApprovalCandidate {
    fn channel(&self) -> &str {
        match self {
            Self::Evolve { channel, .. }
            | Self::StepUp { channel, .. }
            | Self::Cron { channel, .. }
            | Self::Skill { channel, .. }
            | Self::Ask { channel, .. } => channel,
        }
    }

    fn ts(&self) -> &str {
        match self {
            Self::Evolve { ts, .. }
            | Self::StepUp { ts, .. }
            | Self::Cron { ts, .. }
            | Self::Skill { ts, .. }
            | Self::Ask { ts, .. } => ts,
        }
    }

    fn thread_ts(&self) -> Option<&str> {
        match self {
            Self::Evolve { thread_ts, .. }
            | Self::StepUp { thread_ts, .. }
            | Self::Cron { thread_ts, .. }
            | Self::Skill { thread_ts, .. }
            | Self::Ask { thread_ts, .. } => thread_ts.as_deref(),
        }
    }

    fn pushed_at_ms(&self) -> i64 {
        match self {
            Self::Evolve { pushed_at_ms, .. }
            | Self::StepUp { pushed_at_ms, .. }
            | Self::Cron { pushed_at_ms, .. }
            | Self::Skill { pushed_at_ms, .. }
            | Self::Ask { pushed_at_ms, .. } => *pushed_at_ms,
        }
    }

    fn id(&self) -> &str {
        match self {
            Self::Evolve { id, .. }
            | Self::StepUp { id, .. }
            | Self::Cron { id, .. }
            | Self::Skill { id, .. }
            | Self::Ask { id, .. } => id,
        }
    }

    fn kind_label(&self) -> &'static str {
        match self {
            Self::Evolve { .. } => "evolve",
            Self::StepUp { .. } => "step_up",
            Self::Cron { .. } => "cron",
            Self::Skill { .. } => "skill",
            Self::Ask { .. } => "ask",
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn collect_live_pending_approvals(
    state: &Path,
    now_epoch: i64,
    pushed_asks: &HashMap<String, PushedAsk>,
    pushed_skills: &HashMap<String, PushedSkillCard>,
    pushed_evolves: &HashMap<String, PushedEvolveCard>,
    pushed_crons: &HashMap<String, PushedCronCard>,
) -> Vec<PendingApprovalCandidate> {
    let mut out = Vec::new();
    let home = moss::home_dir(state);
    let ask_store = ask::Store::new(state);

    for (id, card) in pushed_evolves {
        if card.channel.is_empty() || card.ts.is_empty() {
            continue;
        }
        if evolution::load(state, id).is_ok_and(|p| p.status == EvolveStatus::Pending) {
            out.push(PendingApprovalCandidate::Evolve {
                id: id.clone(),
                channel: card.channel.clone(),
                ts: card.ts.clone(),
                thread_ts: card.thread_ts.clone(),
                pushed_at_ms: card.pushed_at_ms,
            });
        }
    }

    if let Ok(pending_step_ups) = StepUpStore::list_pending(state, now_epoch) {
        for req in pending_step_ups {
            let (Some(ch), Some(ts)) = (
                req.pushed_channel_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty()),
                req.pushed_message_ts
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty()),
            ) else {
                continue;
            };
            out.push(PendingApprovalCandidate::StepUp {
                id: req.id,
                channel: ch.to_string(),
                ts: ts.to_string(),
                thread_ts: req
                    .pushed_thread_ts
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string),
                pushed_at_ms: req.created_at_ms,
            });
        }
    }

    for (id, card) in pushed_crons {
        if card.channel.is_empty() || card.ts.is_empty() {
            continue;
        }
        if proactive::get_cron_proposal(state, id)
            .ok()
            .flatten()
            .is_some_and(|p| p.status == proactive::CronProposalStatus::Pending)
        {
            out.push(PendingApprovalCandidate::Cron {
                id: id.clone(),
                channel: card.channel.clone(),
                ts: card.ts.clone(),
                thread_ts: card.thread_ts.clone(),
                pushed_at_ms: card.pushed_at_ms,
            });
        }
    }

    for (id, card) in pushed_skills {
        if card.channel.is_empty() || card.ts.is_empty() {
            continue;
        }
        if skills_user::get_proposal(&home, id)
            .ok()
            .flatten()
            .is_some_and(|p| p.status == ProposalStatus::Pending)
        {
            out.push(PendingApprovalCandidate::Skill {
                id: id.clone(),
                channel: card.channel.clone(),
                ts: card.ts.clone(),
                thread_ts: card.thread_ts.clone(),
                pushed_at_ms: card.pushed_at_ms,
            });
        }
    }

    for (id, card) in pushed_asks {
        if card.pending_confirm.is_some() || card.channel.is_empty() || card.ts.is_empty() {
            continue;
        }
        if ask_store
            .get(id)
            .is_some_and(|a| ask_store.is_open(&a, now_epoch) && a.kind == ask::Kind::Permission)
        {
            out.push(PendingApprovalCandidate::Ask {
                id: id.clone(),
                channel: card.channel.clone(),
                ts: card.ts.clone(),
                thread_ts: card.thread_ts.clone(),
                pushed_at_ms: card.pushed_at_ms,
            });
        }
    }

    out
}

fn record_conversational_approval_audit(
    state: &Path,
    actor_user_id: &str,
    candidate: &PendingApprovalCandidate,
    intent: ApprovalIntent,
    source_label: &str,
    now_epoch: i64,
) {
    let decision = match intent {
        ApprovalIntent::Approve => "approve",
        ApprovalIntent::Deny => "deny",
    };
    let audit_line = json!({
        "schema": 1,
        "at": rfc3339(now_epoch),
        "by": actor_user_id,
        "action": "slack.approval_resolved",
        "kind": candidate.kind_label(),
        "target_id": candidate.id(),
        "decision": decision,
        "source": source_label,
        "channel_id": candidate.channel(),
        "message_ts": candidate.ts(),
    });
    let _ = append_audit(&audit_path(state), &audit_line.to_string());

    moss_core::debug::DebugEvent::builder(
        moss_core::debug::DebugLevel::Info,
        "guard",
        "approval_resolved",
    )
    .decision(decision)
    .reason(source_label.to_string())
    .data(json!({
        "kind": candidate.kind_label(),
        "channel_id": candidate.channel(),
    }))
    .emit();
}

#[allow(clippy::too_many_arguments)]
fn execute_pending_approval_resolution(
    state: &Path,
    paths: &Paths,
    api: &dyn SlackApi,
    bot_token: &str,
    cfg: &Config,
    candidate: PendingApprovalCandidate,
    actor_user_id: &str,
    intent: ApprovalIntent,
    source_label: &str,
    reply_channel: &str,
    reply_thread_ts: Option<&str>,
    now_epoch: i64,
    pushed_asks: &mut HashMap<String, PushedAsk>,
    pushed_skills: &mut HashMap<String, PushedSkillCard>,
    pushed_evolves: &mut HashMap<String, PushedEvolveCard>,
    pushed_crons: &mut HashMap<String, PushedCronCard>,
) -> bool {
    let approve = matches!(intent, ApprovalIntent::Approve);
    let via_reaction = source_label.starts_with("slack_reaction:");
    let zh = crate::i18n::lang() == crate::i18n::Lang::Zh;
    let home = moss::home_dir(state);
    let owner_id = cfg.slack.owner_user_id.as_deref().unwrap_or("");
    let orig_channel = candidate.channel().to_string();
    let orig_ts = candidate.ts().to_string();

    let human_reply: Option<String> = match &candidate {
        PendingApprovalCandidate::Evolve { id, .. } => {
            let Ok(existing) = evolution::load(state, id) else {
                return false;
            };
            if existing.status != EvolveStatus::Pending {
                pushed_evolves.remove(id);
                return false;
            }
            let decision = if approve {
                match &existing.target {
                    EvolveTarget::UpgradeIdea {
                        dev_session: Some(_),
                        ..
                    } => EvolveDecision::DispatchUpgrade,
                    EvolveTarget::UpgradeIdea { .. } => EvolveDecision::SaveUpgradeIdea,
                    EvolveTarget::Memory => EvolveDecision::SaveMemory,
                    EvolveTarget::User | EvolveTarget::Soul | EvolveTarget::Override { .. } => {
                        EvolveDecision::Apply
                    }
                }
            } else {
                EvolveDecision::Discard
            };
            let decided =
                match evolution::apply_verified(state, &home, id, None, decision, actor_user_id) {
                    Ok(d) => d,
                    Err(e) => {
                        log_daemon(
                            paths,
                            &format!(
                            "conversational evolve approval ({source_label}) failed for {id}: {}",
                            redact_text(&e.to_string())
                        ),
                        );
                        return false;
                    }
                };
            let dispatch_note = finalize_evolve_side_effects(state, paths, &home, &decided, zh);
            pushed_evolves.remove(id);

            let mut blocks = blockkit::render_evolve_resolved_blocks(&decided, zh);
            if let Some(ref note) = dispatch_note {
                blocks.push(json!({
                    "type": "context",
                    "elements": [{
                        "type": "mrkdwn",
                        "text": note
                    }]
                }));
            }
            let _ = api.chat_update(
                bot_token,
                &UpdateMessageRequest {
                    channel: orig_channel.clone(),
                    ts: orig_ts.clone(),
                    text: blockkit::evolve_proposal_fallback_text(&decided, zh),
                    blocks: Some(blocks),
                },
            );

            Some(if approve {
                if let Some(note) = dispatch_note {
                    note
                } else if matches!(decided.target, EvolveTarget::UpgradeIdea { .. }) {
                    if zh {
                        "收到，这个升级建议已经记下来推进了。".to_string()
                    } else {
                        "Got it — saved and queued that upgrade idea.".to_string()
                    }
                } else if zh {
                    "好，已经生效了，之后按这个来。".to_string()
                } else {
                    "Got it — applied and active now.".to_string()
                }
            } else if zh {
                "好，那先不改了。".to_string()
            } else {
                "Okay, cancelled — left as is.".to_string()
            })
        }
        PendingApprovalCandidate::StepUp { id, .. } => {
            let outcome = if approve {
                StepUpStore::approve_verified(state, id, None, actor_user_id, owner_id, now_epoch)
            } else {
                StepUpStore::deny_request(
                    state,
                    id,
                    actor_user_id,
                    owner_id,
                    &format!("denied by owner via {source_label}"),
                    now_epoch,
                )
            };
            let updated = match outcome {
                Ok(u) => u,
                Err(e) => {
                    log_daemon(
                        paths,
                        &format!(
                            "conversational step-up approval ({source_label}) failed for {id}: {}",
                            redact_text(&e.to_string())
                        ),
                    );
                    return false;
                }
            };
            update_step_up_card_receipt(
                paths,
                api,
                bot_token,
                &updated,
                Some(&orig_channel),
                Some(&orig_ts),
                approve,
                actor_user_id,
            );
            if approve {
                maybe_wake_moss_after_step_up_approval(state, paths, cfg, &updated, now_epoch);
                if via_reaction {
                    None
                } else if zh {
                    Some("收到，已确认，我继续执行刚才那步。".to_string())
                } else {
                    Some("Confirmed — continuing with that step now.".to_string())
                }
            } else if zh {
                Some("明白，已取消这项操作。".to_string())
            } else {
                Some("Understood — cancelled that action.".to_string())
            }
        }
        PendingApprovalCandidate::Cron { id, .. } => {
            let decided =
                match proactive::decide_cron_proposal(state, &home, id, approve, actor_user_id) {
                    Ok((d, _)) => d,
                    Err(e) => {
                        log_daemon(
                            paths,
                            &format!(
                                "conversational cron approval ({source_label}) failed for {id}: {}",
                                redact_text(&e.to_string())
                            ),
                        );
                        return false;
                    }
                };
            pushed_crons.remove(id);
            let blocks = blockkit::render_cron_resolved_blocks(&decided, zh);
            let _ = api.chat_update(
                bot_token,
                &UpdateMessageRequest {
                    channel: orig_channel.clone(),
                    ts: orig_ts.clone(),
                    text: blockkit::cron_proposal_fallback_text(&decided, zh),
                    blocks: Some(blocks),
                },
            );
            Some(if approve {
                if zh {
                    "好，这个定时安排已经建好了。".to_string()
                } else {
                    "Done — scheduled reminder is now set.".to_string()
                }
            } else if zh {
                "好，这个定时先不建了。".to_string()
            } else {
                "Okay, skipped that scheduled reminder.".to_string()
            })
        }
        PendingApprovalCandidate::Skill { id, .. } => {
            let outcome = if approve {
                skills_user::approve_proposal_verified(&home, id, actor_user_id, None)
            } else {
                skills_user::reject_proposal(&home, id, actor_user_id)
            };
            let decided = match outcome {
                Ok(d) => d,
                Err(e) => {
                    log_daemon(
                        paths,
                        &format!(
                            "conversational skill approval ({source_label}) failed for {id}: {}",
                            redact_text(&e.to_string())
                        ),
                    );
                    return false;
                }
            };
            pushed_skills.remove(id);
            let blocks = blockkit::render_skill_resolved_blocks_lang(
                &decided.skill_name,
                approve,
                actor_user_id,
                zh,
            );
            let _ = api.chat_update(
                bot_token,
                &UpdateMessageRequest {
                    channel: orig_channel.clone(),
                    ts: orig_ts.clone(),
                    text: blockkit::skill_proposal_fallback_text_lang(&decided, zh),
                    blocks: Some(blocks),
                },
            );
            Some(if approve {
                if zh {
                    "收到，已经收进常用技能库了。".to_string()
                } else {
                    "Got it — saved to your reusable skills.".to_string()
                }
            } else if zh {
                "好，先不保存这个技能。".to_string()
            } else {
                "Okay, skipped saving that skill.".to_string()
            })
        }
        PendingApprovalCandidate::Ask { id, .. } => {
            let ask_store = ask::Store::new(state);
            let Some(ask_obj) = ask_store
                .get(id)
                .filter(|a| ask_store.is_open(a, now_epoch))
            else {
                pushed_asks.remove(id);
                return false;
            };
            if ask_obj.kind != ask::Kind::Permission {
                return false;
            }
            let action = SlackAskAction::Permission {
                user_id: actor_user_id.to_string(),
                ask_id: id.clone(),
                allow: approve,
                channel_id: orig_channel.clone(),
                message_ts: orig_ts.clone(),
            };
            let Ok((answer, summary, resolved_status)) =
                blockkit::build_ask_answer_lang(&ask_obj, &action, zh)
            else {
                return false;
            };
            if ask_store.answer(id, &answer).is_err() {
                return false;
            }
            let header = pushed_asks
                .get(id)
                .map(|c| c.header.clone())
                .unwrap_or_else(|| blockkit::ask_card_header_lang(&ask_obj, zh));
            let blocks =
                blockkit::render_resolved_blocks_lang(&header, &summary, resolved_status, zh);
            let _ = api.chat_update(
                bot_token,
                &UpdateMessageRequest {
                    channel: orig_channel.clone(),
                    ts: orig_ts.clone(),
                    text: header.clone(),
                    blocks: Some(blocks),
                },
            );
            if ask_store.closed(id).is_some() {
                pushed_asks.remove(id);
            } else if let Some(card) = pushed_asks.get_mut(id) {
                card.pending_confirm = Some(PendingAskConfirm {
                    summary,
                    intended_status: resolved_status,
                    reply_target: None,
                    deadline: Instant::now() + ASK_CONFIRM_TIMEOUT,
                });
            }
            if approve {
                if via_reaction {
                    None
                } else if zh {
                    Some("收到，已经帮会话确认放行了。".to_string())
                } else {
                    Some("Got it — confirmed and unblocked the session.".to_string())
                }
            } else if zh {
                Some("明白，已经帮会话拒绝了。".to_string())
            } else {
                Some("Understood — declined that request for the session.".to_string())
            }
        }
    };

    // Never stack a redundant bot emoji reaction onto the updated confirmation card
    // (the card footer already shows the settled status, and reaction-triggered
    // approvals already carry the Owner's own reaction).
    if let Some(reply_text) = human_reply {
        let req = PostMessageRequest {
            channel: reply_channel.to_string(),
            text: reply_text,
            thread_ts: reply_thread_ts
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
            blocks: None,
        };
        if let Err(e) = api.chat_post_message(bot_token, &req) {
            log_daemon(
                paths,
                &format!("failed to post conversational approval reply: {e}"),
            );
        }
    }

    record_conversational_approval_audit(
        state,
        actor_user_id,
        &candidate,
        intent,
        source_label,
        now_epoch,
    );
    log_daemon(
        paths,
        &format!(
            "resolved pending {} approval ({}) via {source_label} by Owner",
            candidate.kind_label(),
            if approve { "approve" } else { "deny" }
        ),
    );
    true
}

/// True if `(channel_id, thread_ts)` holds at least one live pushed confirmation
/// across the 5 pending approval stores, allowing the Owner to reply in-thread
/// without repeating `@Moss`.
#[allow(clippy::too_many_arguments)]
pub(super) fn has_pending_approval_in_thread(
    state: &Path,
    channel_id: &str,
    thread_ts: &str,
    pushed_asks: &HashMap<String, PushedAsk>,
    pushed_skills: &HashMap<String, PushedSkillCard>,
    pushed_evolves: &HashMap<String, PushedEvolveCard>,
    pushed_crons: &HashMap<String, PushedCronCard>,
) -> bool {
    collect_live_pending_approvals(
        state,
        now_ms(),
        pushed_asks,
        pushed_skills,
        pushed_evolves,
        pushed_crons,
    )
    .iter()
    .any(|c| c.channel() == channel_id && (c.ts() == thread_ts || c.thread_ts() == Some(thread_ts)))
}

/// Resolve a pending confirmation across all 5 approval stores by exact Slack message
/// coordinates (`channel_id` + `message_ts`), triggered by an Owner emoji reaction.
///
/// Strictly Owner-only: any non-Owner `actor_user_id` returns `false` without mutating state.
#[allow(clippy::too_many_arguments)]
pub(super) fn resolve_pending_approval_by_message(
    state: &Path,
    paths: &Paths,
    api: &dyn SlackApi,
    bot_token: &str,
    cfg: &Config,
    channel_id: &str,
    message_ts: &str,
    actor_user_id: &str,
    intent: ApprovalIntent,
    source_label: &str,
    now_epoch: i64,
    pushed_asks: &mut HashMap<String, PushedAsk>,
    pushed_skills: &mut HashMap<String, PushedSkillCard>,
    pushed_evolves: &mut HashMap<String, PushedEvolveCard>,
    pushed_crons: &mut HashMap<String, PushedCronCard>,
) -> bool {
    if !policy::authorize_ask_interaction(&cfg.slack, actor_user_id) {
        return false;
    }
    let candidates = collect_live_pending_approvals(
        state,
        now_epoch,
        pushed_asks,
        pushed_skills,
        pushed_evolves,
        pushed_crons,
    );
    let Some(matched) = candidates
        .into_iter()
        .find(|c| c.channel() == channel_id && c.ts() == message_ts)
    else {
        return false;
    };
    let reply_thread = if channel_id.starts_with('D') {
        matched.thread_ts().map(str::to_string)
    } else {
        Some(
            matched
                .thread_ts()
                .unwrap_or_else(|| matched.ts())
                .to_string(),
        )
    };
    execute_pending_approval_resolution(
        state,
        paths,
        api,
        bot_token,
        cfg,
        matched,
        actor_user_id,
        intent,
        source_label,
        channel_id,
        reply_thread.as_deref(),
        now_epoch,
        pushed_asks,
        pushed_skills,
        pushed_evolves,
        pushed_crons,
    )
}

/// Resolve a pending confirmation across all 5 approval stores from a short Owner natural
/// language reply (`"好"`, `"行"`, `"取消"`, `"算了"`, etc.).
///
/// Safety invariants:
/// - Strictly Owner-only; non-Owner replies always return `false`.
/// - In-thread replies match ONLY live pending confirmations in that exact `(channel, thread_ts)`
///   and require an unambiguous single match (`len == 1`).
/// - Top-level Owner DM replies (`thread_ts == None`) match ONLY if there is **EXACTLY 1**
///   live pending confirmation pushed into Owner DM within the last 30 minutes. If 0 or >= 2
///   are open, returns `false` without guessing.
#[allow(clippy::too_many_arguments)]
pub(super) fn resolve_pending_approval_by_text(
    state: &Path,
    paths: &Paths,
    api: &dyn SlackApi,
    bot_token: &str,
    cfg: &Config,
    channel_id: &str,
    channel_kind: ChannelKind,
    reply_thread_ts: Option<&str>,
    actor_user_id: &str,
    intent: ApprovalIntent,
    now_epoch: i64,
    pushed_asks: &mut HashMap<String, PushedAsk>,
    pushed_skills: &mut HashMap<String, PushedSkillCard>,
    pushed_evolves: &mut HashMap<String, PushedEvolveCard>,
    pushed_crons: &mut HashMap<String, PushedCronCard>,
) -> bool {
    if !policy::authorize_ask_interaction(&cfg.slack, actor_user_id) {
        return false;
    }
    let candidates = collect_live_pending_approvals(
        state,
        now_epoch,
        pushed_asks,
        pushed_skills,
        pushed_evolves,
        pushed_crons,
    );
    let clean_thread = reply_thread_ts.map(str::trim).filter(|s| !s.is_empty());
    let matched: Vec<PendingApprovalCandidate> = if let Some(thread_ts) = clean_thread {
        candidates
            .into_iter()
            .filter(|c| {
                c.channel() == channel_id
                    && (c.ts() == thread_ts || c.thread_ts() == Some(thread_ts))
            })
            .collect()
    } else if channel_kind == ChannelKind::Dm {
        candidates
            .into_iter()
            .filter(|c| {
                c.channel() == channel_id
                    && now_epoch.saturating_sub(c.pushed_at_ms()) <= APPROVAL_DM_AMBIGUITY_WINDOW_MS
            })
            .collect()
    } else {
        return false;
    };

    if matched.len() != 1 {
        return false;
    }
    let only = matched.into_iter().next().unwrap();
    execute_pending_approval_resolution(
        state,
        paths,
        api,
        bot_token,
        cfg,
        only,
        actor_user_id,
        intent,
        "slack_text",
        channel_id,
        clean_thread,
        now_epoch,
        pushed_asks,
        pushed_skills,
        pushed_evolves,
        pushed_crons,
    )
}

/// Maximum Unicode characters included from a reacted bot message excerpt
/// when forwarding an Owner DM conversational emoji reaction to Moss.
const REACTION_EXCERPT_MAX_CHARS: usize = 220;
/// Maximum timestamp skew (ms) when matching a reacted Slack message `ts`
/// against local `chat.jsonl` as a best-effort fallback when history API returns none.
const REACTION_CHAT_FALLBACK_WINDOW_MS: i64 = 30_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ConversationalReactionIntent {
    Approve,
    Hold,
    Question,
}

impl ConversationalReactionIntent {
    fn as_str(self) -> &'static str {
        match self {
            Self::Approve => "approve",
            Self::Hold => "hold",
            Self::Question => "question",
        }
    }

    fn hint(self) -> &'static str {
        match self {
            Self::Approve => "approve / go-ahead",
            Self::Hold => "hold / reject / stop",
            Self::Question => "question / clarify / wait",
        }
    }
}

/// Normalize a Slack reaction shortcode (stripping colons, skin-tone modifiers like
/// `::skin-tone-2`, and ASCII-lowercasing).
fn normalize_reaction_shortcode(raw: &str) -> String {
    raw.trim()
        .trim_matches(':')
        .split("::")
        .next()
        .unwrap_or("")
        .trim_matches(':')
        .to_ascii_lowercase()
}

/// Classify a normalized Owner DM emoji reaction into an actionable conversational intent.
fn classify_conversational_reaction(base_reaction: &str) -> Option<ConversationalReactionIntent> {
    match base_reaction {
        "white_check_mark" | "heavy_check_mark" | "ok_hand" | "+1" | "thumbsup" | "rocket"
        | "100" | "raised_hands" | "clap" | "shipit" | "check" => {
            Some(ConversationalReactionIntent::Approve)
        }
        "x" | "no_entry_sign" | "no_entry" | "hand" | "raised_hand" | "octagonal_sign" | "-1"
        | "thumbsdown" | "stop_sign" => Some(ConversationalReactionIntent::Hold),
        "question" | "grey_question" | "thinking_face" | "eyes" => {
            Some(ConversationalReactionIntent::Question)
        }
        _ => None,
    }
}

fn parse_slack_ts_ms(ts: &str) -> Option<i64> {
    let mut parts = ts.trim().split('.');
    let secs = parts.next()?.parse::<i64>().ok()?;
    let frac_ms = parts
        .next()
        .map(|frac| {
            let digits: String = frac.chars().take(3).collect();
            let padded = format!("{digits:0<3}");
            padded.parse::<i64>().unwrap_or(0)
        })
        .unwrap_or(0);
    secs.checked_mul(1000)?.checked_add(frac_ms)
}

/// Redact secrets, scrub control characters, collapse to a single line, and truncate cleanly
/// to at most `max_chars` Unicode scalar values.
fn sanitize_reaction_excerpt(raw: &str, max_chars: usize) -> Option<String> {
    let redacted = redact_text(raw);
    let cleaned: String = redacted
        .chars()
        .map(|c| {
            if c.is_control() {
                ' '
            } else if c == '"' {
                '\''
            } else {
                c
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if cleaned.is_empty() {
        return None;
    }
    let char_count = cleaned.chars().count();
    if char_count <= max_chars {
        Some(cleaned)
    } else if max_chars <= 1 {
        Some("…".to_string())
    } else {
        let mut out: String = cleaned.chars().take(max_chars - 1).collect();
        out.push('…');
        Some(out)
    }
}

/// Best-effort fallback lookup of a recent bot message excerpt in local `chat.jsonl`
/// matching the reacted Slack `item_ts` within [`REACTION_CHAT_FALLBACK_WINDOW_MS`].
fn lookup_recent_moss_excerpt_in_chat(
    home: &Path,
    item_ts: &str,
    max_chars: usize,
) -> Option<String> {
    let target_ms = parse_slack_ts_ms(item_ts)?;
    let mut best: Option<(i64, String)> = None;
    for line in chat::lines(home).into_iter().rev() {
        if line.state.is_some() || line.silent || line.from.as_deref() != Some(chat::FROM_MOSS) {
            continue;
        }
        let Some(text) = line
            .text
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let Some(line_ms) = moss_core::slot::parse_rfc3339_ms(&line.at) else {
            continue;
        };
        let delta = (line_ms - target_ms).abs();
        if delta <= REACTION_CHAT_FALLBACK_WINDOW_MS
            && best
                .as_ref()
                .is_none_or(|(best_delta, _)| delta < *best_delta)
        {
            if let Some(excerpt) = sanitize_reaction_excerpt(text, max_chars) {
                best = Some((delta, excerpt));
            }
        }
    }
    best.map(|(_, excerpt)| excerpt)
}

/// Handle inbound Slack `reaction_added` events with fail-closed security gating:
/// - Ignores external shared channels, bot self-reactions, non-Owner reactors,
///   and reactions on messages not authored by the bot.
/// - Step 1: Checks whether the reacted message is a live pending Owner confirmation
///   across all 5 approval stores (Evolve, Step-Up, Cron, Skill, Ask) and resolves it
///   immediately without polluting `feedback-log.jsonl` or conversational inbox.
/// - Step 2 (Owner DM): Routes actionable conversational emoji reactions on normal Moss
///   DM messages (approve/go-ahead, hold/reject/stop, question/clarify/wait) into Moss's
///   OwnerMain inbox with best-effort message excerpt and `PendingReply` tracking.
/// - Step 3 (Shared channels / legacy unit helper): Maps Owner `thumbsup`/`+1` and
///   `thumbsdown`/`-1` into `feedback-log.jsonl` + `audit.jsonl`, and logs actionable
///   signals to `audit.jsonl` without forwarding to Moss inbox.
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(super) fn handle_reaction_added_event(
    state: &Path,
    paths: &Paths,
    cfg: &Config,
    bot_user_id: &str,
    event: &Value,
    is_ext_shared: bool,
    now: Instant,
    dedup: &mut EventDedup,
    context_cache: &WorkspaceContextCache,
) {
    handle_reaction_added_event_inner(
        state,
        paths,
        None,
        cfg,
        bot_user_id,
        event,
        is_ext_shared,
        now,
        dedup,
        context_cache,
    );
}

pub(super) struct ReactionApprovalCtx<'a> {
    pub(super) api: &'a dyn SlackApi,
    pub(super) bot_token: &'a str,
    pub(super) team_id: &'a str,
    pub(super) pushed_asks: &'a mut HashMap<String, PushedAsk>,
    pub(super) pushed_skills: &'a mut HashMap<String, PushedSkillCard>,
    pub(super) pushed_evolves: &'a mut HashMap<String, PushedEvolveCard>,
    pub(super) pushed_crons: &'a mut HashMap<String, PushedCronCard>,
    pub(super) pending_replies: &'a mut HashMap<String, PendingReply>,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn handle_reaction_added_event_with_approvals(
    state: &Path,
    paths: &Paths,
    api: &dyn SlackApi,
    bot_token: &str,
    cfg: &Config,
    bot_user_id: &str,
    team_id: &str,
    event: &Value,
    is_ext_shared: bool,
    now: Instant,
    dedup: &mut EventDedup,
    context_cache: &WorkspaceContextCache,
    pushed_asks: &mut HashMap<String, PushedAsk>,
    pushed_skills: &mut HashMap<String, PushedSkillCard>,
    pushed_evolves: &mut HashMap<String, PushedEvolveCard>,
    pushed_crons: &mut HashMap<String, PushedCronCard>,
    pending_replies: &mut HashMap<String, PendingReply>,
) {
    let mut ctx = ReactionApprovalCtx {
        api,
        bot_token,
        team_id,
        pushed_asks,
        pushed_skills,
        pushed_evolves,
        pushed_crons,
        pending_replies,
    };
    handle_reaction_added_event_inner(
        state,
        paths,
        Some(&mut ctx),
        cfg,
        bot_user_id,
        event,
        is_ext_shared,
        now,
        dedup,
        context_cache,
    );
}

#[allow(clippy::too_many_arguments)]
fn handle_reaction_added_event_inner(
    state: &Path,
    paths: &Paths,
    mut approval_ctx: Option<&mut ReactionApprovalCtx<'_>>,
    cfg: &Config,
    bot_user_id: &str,
    event: &Value,
    is_ext_shared: bool,
    now: Instant,
    dedup: &mut EventDedup,
    context_cache: &WorkspaceContextCache,
) {
    if is_ext_shared {
        return;
    }
    let bot_uid = bot_user_id.trim();
    if bot_uid.is_empty() {
        return;
    }
    let actor = event
        .get("user")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default();
    if actor.is_empty() || actor == bot_uid {
        return;
    }
    let Some(owner) = cfg
        .slack
        .owner_user_id
        .as_deref()
        .map(str::trim)
        .filter(|id| is_valid_slack_user_id(id))
    else {
        return;
    };
    if actor != owner {
        return;
    }

    let Some(item) = event.get("item") else {
        return;
    };
    if item.get("type").and_then(Value::as_str) != Some("message") {
        return;
    }
    let channel_id = item
        .get("channel")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default();
    let item_ts = item
        .get("ts")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default();
    let raw_reaction = event
        .get("reaction")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default()
        .to_ascii_lowercase();
    if channel_id.is_empty() || item_ts.is_empty() || raw_reaction.is_empty() {
        return;
    }

    let channel_kind = ChannelKind::from_event(None, channel_id);
    let surface = match channel_kind {
        ChannelKind::Dm => {
            if !cfg.slack.allow_dm {
                return;
            }
            "dm"
        }
        ChannelKind::Channel | ChannelKind::Group => {
            let active_in_cache = context_cache.cached_channel(channel_id).is_some_and(|m| {
                m.is_member == Some(true) && m.member_ids.iter().any(|u| u == owner)
            });
            if !active_in_cache && !is_channel_active_for_bot_and_owner(state, cfg, channel_id) {
                return;
            }
            "channel"
        }
        ChannelKind::Mpim | ChannelKind::Unknown => return,
    };

    let base_reaction = normalize_reaction_shortcode(&raw_reaction);
    if base_reaction.is_empty() {
        return;
    }

    // Verify bot authorship fail-closed:
    // - If `item_user` is present, it MUST equal `bot_uid` (never Owner or another user).
    // - If `item_user` is absent, verify via `conversations.history` exact-ts lookup that the
    //   reacted message was authored by the bot (and NOT by the Owner).
    let item_user = event
        .get("item_user")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default();
    let mut prefetched_msg: Option<moss_core::slack::api::SlackReplyMessage> = None;
    if !item_user.is_empty() {
        if item_user != bot_uid {
            return;
        }
    } else if let Some(ctx) = approval_ctx.as_deref() {
        let fetched = ctx
            .api
            .conversations_fetch_message(ctx.bot_token, channel_id, item_ts)
            .ok()
            .flatten();
        let confirmed_bot = fetched.as_ref().is_some_and(|m| {
            let authored_by_owner = m.user_id.as_deref().map(str::trim) == Some(owner);
            let authored_by_bot = m.user_id.as_deref().map(str::trim) == Some(bot_uid)
                || m.bot_id.as_deref().is_some_and(|b| !b.trim().is_empty());
            authored_by_bot && !authored_by_owner
        });
        if !confirmed_bot {
            return;
        }
        prefetched_msg = fetched;
    } else {
        return;
    }

    // Deduplicate identical `(channel_id, message_ts, actor, normalized_emoji)` within TTL
    // so Slack Socket Mode retries or rapid toggles never double-trigger actions.
    let dedup_key = format!("reaction_added:{item_ts}:{actor}:{base_reaction}");
    if !dedup.check_and_insert(channel_id, &dedup_key, now) {
        return;
    }

    let now_epoch = now_ms();
    // Step 1: Resolve daemon-tracked approval cards (Ask / Skill / Evolve / Cron / Step-Up).
    if let (Some(intent), Some(ctx)) = (
        classify_reaction_intent(&raw_reaction),
        approval_ctx.as_deref_mut(),
    ) {
        let source_label = format!("slack_reaction:{base_reaction}");
        if resolve_pending_approval_by_message(
            state,
            paths,
            ctx.api,
            ctx.bot_token,
            cfg,
            channel_id,
            item_ts,
            actor,
            intent,
            &source_label,
            now_epoch,
            ctx.pushed_asks,
            ctx.pushed_skills,
            ctx.pushed_evolves,
            ctx.pushed_crons,
        ) {
            return;
        }
    }

    // Step 2: Owner DM conversational emoji intent loop on normal Moss messages.
    if channel_kind == ChannelKind::Dm {
        if let (Some(conv_intent), Some(ctx)) = (
            classify_conversational_reaction(&base_reaction),
            approval_ctx,
        ) {
            if cfg.moss.mode == MossMode::Host
                && !policy::can_run_host_command(&cfg.slack, cfg.moss.mode, owner)
            {
                log_daemon(
                    paths,
                    "ignored Owner DM reaction intent under Host-mode command gate",
                );
                return;
            }

            let fetched_msg = prefetched_msg.or_else(|| {
                ctx.api
                    .conversations_fetch_message(ctx.bot_token, channel_id, item_ts)
                    .ok()
                    .flatten()
            });
            let dm_thread_ts = fetched_msg
                .as_ref()
                .and_then(|m| m.thread_ts.as_deref())
                .map(str::trim)
                .filter(|t| {
                    !t.is_empty() && *t != item_ts && routing::validate_thread_ts(t).is_ok()
                })
                .map(str::to_string);
            let worker_home = moss::home_dir(state);
            let excerpt = fetched_msg
                .as_ref()
                .and_then(|m| {
                    let raw = if !m.text.trim().is_empty() {
                        m.text.clone()
                    } else if !m.attachments_summary.is_empty() {
                        m.attachments_summary.join(" · ")
                    } else {
                        String::new()
                    };
                    sanitize_reaction_excerpt(&raw, REACTION_EXCERPT_MAX_CHARS)
                })
                .or_else(|| {
                    lookup_recent_moss_excerpt_in_chat(
                        &worker_home,
                        item_ts,
                        REACTION_EXCERPT_MAX_CHARS,
                    )
                });

            let reaction_header = match excerpt.as_deref() {
                Some(ex) => format!(
                    "[Slack DM emoji reaction: :{base_reaction}: ({}) on your message: \"{ex}\"]",
                    conv_intent.hint()
                ),
                None => format!(
                    "[Slack DM emoji reaction: :{base_reaction}: ({}) on your message (ts:{item_ts})]",
                    conv_intent.hint()
                ),
            };
            let prompt_body = format!(
                "{reaction_header}\n\
                 If your message was awaiting Owner confirmation or a go/no-go decision, treat approve/go-ahead as confirmed and execute/reply concisely (or hold/abort on hold/reject, or clarify on question); if it was merely a casual status update and requires no action, reply [[silent]]."
            );

            let is_top_level_dm = dm_thread_ts.is_none();
            let reply_thread = dm_thread_ts.clone().unwrap_or_else(|| item_ts.to_string());
            if !is_top_level_dm {
                record_owner_dm_thread(paths, channel_id, &reply_thread);
            }

            let inbound = InboundMessage {
                channel_id: channel_id.to_string(),
                channel_kind: ChannelKind::Dm,
                user_id: Some(owner.to_string()),
                bot_id: None,
                subtype: None,
                ts: item_ts.to_string(),
                thread_ts: dm_thread_ts.clone(),
                text: prompt_body.clone(),
                is_ext_shared_channel: false,
                is_app_mention: false,
            };
            let cached_speaker = context_cache.get_user(owner).cloned();
            let prompt_ctx = PromptContext {
                speaker: cached_speaker,
                channel: None,
                channel_role: None,
                speaker_role: None,
                thread_history: Vec::new(),
                channel_history: Vec::new(),
                attachments: Vec::new(),
                message_ts: Some(item_ts.to_string()),
                channel_members: Vec::new(),
            };
            let (mut framed, taint_sources) = context::build_enriched_slack_prompt_with_taint(
                &inbound,
                true,
                &prompt_body,
                &prompt_ctx,
            );
            if let Ok(Some(card)) = moss_core::brain::contacts::get_contact(
                &worker_home,
                owner,
                &moss_core::brain::CallerScope::OwnerPrivate,
            ) {
                if let Some(cue) = format_speaker_profile_cue(&card, now_epoch / 1000) {
                    inject_speaker_profile_cue(&mut framed, &cue);
                }
            }
            let feedback_cue =
                moss_core::moss::feedback::active_feedback_calibration_cue(&worker_home, now_epoch);
            maybe_inject_owner_dm_voice_cue(
                &mut framed,
                ChannelKind::Dm,
                true,
                &ExecutionPlane::OwnerMain,
                cfg.moss.persona,
                feedback_cue.as_deref(),
            );

            crate::cmd::brain::clear_active_scope(state);
            let zh = crate::i18n::lang() == crate::i18n::Lang::Zh;
            let loading = progress::initial_loading_messages(zh);
            let status_active = ctx
                .api
                .assistant_threads_set_status_with_loading(
                    ctx.bot_token,
                    channel_id,
                    &reply_thread,
                    tr!("Thinking…", "思考中…"),
                    &loading,
                )
                .is_ok();
            let _ = ctx.api.agents_sessions_set_status(
                ctx.bot_token,
                channel_id,
                Some(&reply_thread),
                "processing",
            );

            let effective_team = if !ctx.team_id.trim().is_empty() {
                ctx.team_id.trim()
            } else {
                "T0000000000"
            };
            let chat_key = ChatKey::new(effective_team, channel_id, Some(reply_thread.clone()))
                .unwrap_or_else(|_| ChatKey {
                    team_id: effective_team.to_string(),
                    channel_id: channel_id.to_string(),
                    thread_ts: Some(reply_thread.clone()),
                });
            let msg_id = inbox::new_id(now_epoch);
            let slack_target_thread = (!is_top_level_dm).then_some(reply_thread.as_str());

            if enqueue_to_home_with_id(
                &worker_home,
                &msg_id,
                now_epoch,
                chat::FROM_SLACK_OWNER,
                &framed,
                &reaction_header,
                taint_sources,
                Some(channel_id),
                slack_target_thread,
            )
            .is_ok()
            {
                ctx.pending_replies.insert(
                    msg_id.clone(),
                    PendingReply {
                        worker_home,
                        chat_key,
                        origin: TurnOrigin::User,
                        channel: channel_id.to_string(),
                        thread_ts: reply_thread,
                        top_level_dm: is_top_level_dm,
                        source_ts: None,
                        eyes_attached: false,
                        status_active,
                        queued_at: now,
                        queued_at_ms: now_epoch,
                        sla: SlaTracker::new(now_epoch),
                    },
                );
                persist_pending_replies(state, ctx.pending_replies);
                let audit_line = json!({
                    "at": rfc3339(now_epoch),
                    "action": "reaction_intent_forwarded",
                    "msg_id": msg_id,
                    "intent": conv_intent.as_str(),
                    "reaction": base_reaction,
                    "user_id": actor,
                    "channel_id": channel_id,
                    "message_ts": item_ts,
                    "surface": surface,
                    "has_excerpt": excerpt.is_some(),
                });
                let _ = append_audit(&audit_path(state), &audit_line.to_string());
                log_daemon(
                    paths,
                    &format!(
                        "forwarded owner DM reaction :{base_reaction}: ({}) on {channel_id}@{item_ts} as {msg_id}",
                        conv_intent.as_str()
                    ),
                );
            } else {
                log_daemon(
                    paths,
                    "failed to enqueue Owner DM emoji reaction intent into Moss inbox",
                );
                if status_active {
                    let _ = ctx.api.assistant_threads_set_status(
                        ctx.bot_token,
                        channel_id,
                        &reply_thread,
                        "",
                    );
                    let _ = ctx.api.agents_sessions_set_status(
                        ctx.bot_token,
                        channel_id,
                        Some(&reply_thread),
                        "active",
                    );
                }
            }
            return;
        }
    }

    match base_reaction.as_str() {
        "+1" | "thumbsup" | "-1" | "thumbsdown" => {
            let rating = if matches!(base_reaction.as_str(), "+1" | "thumbsup") {
                "positive"
            } else {
                "negative"
            };
            let msg_ref = format!("slack_ts:{item_ts}");
            let audit_line = json!({
                "at": rfc3339(now_epoch),
                "action": "slack_reaction_feedback",
                "msg_id": msg_ref,
                "rating": rating,
                "reaction": base_reaction,
                "user_id": actor,
                "channel_id": channel_id,
                "message_ts": item_ts,
                "surface": surface,
            });
            let _ = append_audit(&audit_path(state), &audit_line.to_string());
            let home = moss::home_dir(state);
            let record = json!({
                "at": rfc3339(now_epoch),
                "msg_id": msg_ref,
                "rating": rating,
                "reply_chars": Value::Null,
                "reply_preview": Value::Null,
                "surface": surface,
                "source": "reaction",
                "reaction": base_reaction,
                "channel_id": channel_id,
                "message_ts": item_ts,
                "reason_tag": Value::Null,
            });
            append_feedback_log_record(&home, &record);
        }
        "eyes" | "white_check_mark" | "heavy_check_mark" | "x" | "question" => {
            let audit_line = json!({
                "at": rfc3339(now_epoch),
                "action": "slack_reaction_signal",
                "reaction": base_reaction,
                "user_id": actor,
                "channel_id": channel_id,
                "message_ts": item_ts,
                "surface": surface,
            });
            let _ = append_audit(&audit_path(state), &audit_line.to_string());
            log_daemon(
                paths,
                &format!("owner reaction :{base_reaction}: on bot message {channel_id}@{item_ts}"),
            );
        }
        _ => {}
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn handle_reply_button_interaction(
    state: &Path,
    paths: &Paths,
    api: &dyn SlackApi,
    bot_token: &str,
    cfg: &Config,
    team_id: &str,
    btn: SlackReplyButtonAction,
    active_threads: &mut ActiveThreadTracker,
    context_cache: &mut WorkspaceContextCache,
    pending_replies: &mut HashMap<String, PendingReply>,
) {
    // 1. Fail-Closed identity, Slack Connect, & authorization checks.
    if btn.is_ext_shared_channel {
        log_daemon(
            paths,
            "denied reply button action from externally shared channel",
        );
        return;
    }
    if !is_valid_slack_user_id(&btn.user_id) {
        log_daemon(paths, "denied reply button action: invalid user_id");
        return;
    }
    let Some(owner) = cfg
        .slack
        .owner_user_id
        .as_deref()
        .map(str::trim)
        .filter(|id| is_valid_slack_user_id(id))
    else {
        log_daemon(
            paths,
            "denied reply button action: no valid owner configured",
        );
        return;
    };
    let from_owner = btn.user_id == owner;
    if btn.is_confirm && !policy::authorize_ask_interaction(&cfg.slack, &btn.user_id) {
        log_daemon(
            paths,
            "denied confirm reply button action from non-owner user",
        );
        return;
    }

    let parsed_ck = ChatKey::parse(&btn.chat_key).ok();
    let channel_id = if !btn.channel_id.trim().is_empty() {
        btn.channel_id.trim().to_string()
    } else if let Some(ref ck) = parsed_ck {
        ck.channel_id.clone()
    } else {
        log_daemon(paths, "ignored reply button action: missing channel_id");
        return;
    };

    let channel_kind = ChannelKind::from_event(None, &channel_id);
    let speaker_role: Option<policy::ChannelSpeakerRole> = match channel_kind {
        ChannelKind::Dm => {
            let dm_allowed = from_owner
                || cfg
                    .slack
                    .allowed_user_ids
                    .iter()
                    .any(|id| id == &btn.user_id);
            if !cfg.slack.allow_dm || !dm_allowed {
                log_daemon(paths, "denied DM reply button action: unauthorized sender");
                return;
            }
            None
        }
        ChannelKind::Channel | ChannelKind::Group => {
            let ch_meta = moss_core::brain::channels::get_channel_meta(
                &moss::home_dir(state),
                &channel_id,
                &moss_core::brain::CallerScope::OwnerPrivate,
            )
            .ok()
            .flatten();
            let bot_is_member = ch_meta.as_ref().and_then(|m| m.is_member).unwrap_or(false);
            let owner_in_channel = ch_meta
                .as_ref()
                .is_some_and(|m| m.member_ids.iter().any(|u| u == owner));
            if !bot_is_member || !owner_in_channel {
                log_daemon(
                    paths,
                    &format!("denied reply button action in inactive channel {channel_id}"),
                );
                return;
            }
            if from_owner {
                Some(policy::ChannelSpeakerRole::Owner)
            } else if ch_meta
                .as_ref()
                .is_some_and(|m| m.role_members.iter().any(|u| u == &btn.user_id))
            {
                Some(policy::ChannelSpeakerRole::Member)
            } else if ch_meta
                .as_ref()
                .is_some_and(|m| m.role_reviewers.iter().any(|u| u == &btn.user_id))
            {
                Some(policy::ChannelSpeakerRole::Reviewer)
            } else {
                log_daemon(
                    paths,
                    &format!(
                        "denied reply button action from unassigned channel user in {channel_id}"
                    ),
                );
                return;
            }
        }
        ChannelKind::Mpim | ChannelKind::Unknown => {
            log_daemon(
                paths,
                "denied reply button action: unsupported channel kind",
            );
            return;
        }
    };

    if cfg.moss.mode == MossMode::Host
        && matches!(
            routing::classify_plane(channel_kind, from_owner, &channel_id),
            ExecutionPlane::OwnerMain
        )
        && !policy::can_run_host_command(&cfg.slack, cfg.moss.mode, &btn.user_id)
    {
        log_daemon(
            paths,
            "denied reply button action under Host-mode command gate",
        );
        return;
    }

    let clean_label = sanitize_slack_inbound_text(&btn.label);
    if clean_label.is_empty() {
        return;
    }
    let reply_thread = btn
        .thread_ts
        .clone()
        .or_else(|| parsed_ck.as_ref().and_then(|ck| ck.thread_ts.clone()))
        .unwrap_or_else(|| btn.message_ts.clone());
    if reply_thread.is_empty() {
        return;
    }

    let now = Instant::now();
    if channel_kind == ChannelKind::Dm && from_owner {
        record_owner_dm_thread(paths, &channel_id, &reply_thread);
    }
    if matches!(channel_kind, ChannelKind::Channel | ChannelKind::Group) {
        active_threads.mark_active(&channel_id, &reply_thread, now);
    }

    let inbound = InboundMessage {
        channel_id: channel_id.clone(),
        channel_kind,
        user_id: Some(btn.user_id.clone()),
        bot_id: None,
        subtype: None,
        ts: if btn.message_ts.is_empty() {
            reply_thread.clone()
        } else {
            btn.message_ts.clone()
        },
        thread_ts: Some(reply_thread.clone()),
        text: clean_label.clone(),
        is_ext_shared_channel: false,
        is_app_mention: false,
    };

    let cached_speaker = context_cache.get_user(&btn.user_id).cloned();
    if cached_speaker.is_none() {
        context_cache.queue_lazy_user_lookup(&btn.user_id);
    }
    record_slack_inbound_to_brain(
        state,
        &inbound,
        &reply_thread,
        &clean_label,
        cached_speaker.as_ref(),
    );

    let plane = routing::classify_plane(channel_kind, from_owner, &channel_id);
    let (worker_home, from_tag) = match &plane {
        ExecutionPlane::OwnerMain => {
            crate::cmd::brain::clear_active_scope(state);
            (moss::home_dir(state), chat::FROM_SLACK_OWNER)
        }
        ExecutionPlane::ChannelWorker { channel_id: cid } => {
            let exe = crate::cmd::setup::hook_exe().unwrap_or_else(|_| "cc-moss".into());
            match crate::cmd::moss_worker::lay_out_channel_worker(
                state,
                cid,
                cfg.moss.backend,
                &exe,
            ) {
                Ok(home) => (home, chat::FROM_SLACK_CHANNEL),
                Err(e) => {
                    log_daemon(
                        paths,
                        &format!("failed to prepare channel worker for {cid}: {e:#}"),
                    );
                    return;
                }
            }
        }
    };

    let effective_team = (!team_id.is_empty())
        .then_some(team_id)
        .or_else(|| parsed_ck.as_ref().map(|ck| ck.team_id.as_str()))
        .filter(|t| !t.is_empty())
        .unwrap_or("T0000000000");
    let chat_key = ChatKey::new(effective_team, &channel_id, Some(reply_thread.clone()))
        .unwrap_or_else(|_| ChatKey {
            team_id: effective_team.to_string(),
            channel_id: channel_id.clone(),
            thread_ts: Some(reply_thread.clone()),
        });

    let brain = moss_core::brain::Brain::open(&moss::home_dir(state)).ok();
    let is_channel_or_group = matches!(channel_kind, ChannelKind::Channel | ChannelKind::Group);
    let channel_meta = if is_channel_or_group {
        context_cache.get_or_refresh_channel(api, bot_token, brain.as_ref(), &channel_id, now)
    } else {
        None
    };
    let channel_role = if is_channel_or_group {
        brain
            .as_ref()
            .and_then(|b| context::load_channel_role_body(b, &channel_id))
    } else {
        None
    };

    let channel_members = if is_channel_or_group {
        let member_ids: Vec<String> = channel_meta
            .as_ref()
            .map(|m| {
                if !m.member_ids.is_empty() {
                    m.member_ids.clone()
                } else {
                    let mut fallback = m.role_members.clone();
                    fallback.extend(m.role_reviewers.clone());
                    fallback
                }
            })
            .unwrap_or_default();
        context_cache.format_channel_members_roster(&member_ids, brain.as_ref(), None)
    } else {
        Vec::new()
    };

    let prompt_ctx = PromptContext {
        speaker: cached_speaker,
        channel: channel_meta,
        channel_role,
        speaker_role,
        thread_history: Vec::new(),
        channel_history: Vec::new(),
        attachments: Vec::new(),
        message_ts: (!inbound.ts.trim().is_empty()).then(|| inbound.ts.clone()),
        channel_members,
    };
    let (framed, taint_sources) = context::build_enriched_slack_prompt_with_taint(
        &inbound,
        from_owner,
        &clean_label,
        &prompt_ctx,
    );
    let status_active = if channel_kind == ChannelKind::Dm {
        let zh = crate::i18n::lang() == crate::i18n::Lang::Zh;
        let loading = progress::initial_loading_messages(zh);
        let ok = api
            .assistant_threads_set_status_with_loading(
                bot_token,
                &channel_id,
                &reply_thread,
                tr!("Thinking…", "思考中…"),
                &loading,
            )
            .is_ok();
        let _ = api.agents_sessions_set_status(
            bot_token,
            &channel_id,
            Some(&reply_thread),
            "processing",
        );
        ok
    } else {
        false
    };

    let now_epoch = now_ms();
    let msg_id = inbox::new_id(now_epoch);

    if enqueue_to_home_with_id(
        &worker_home,
        &msg_id,
        now_epoch,
        from_tag,
        &framed,
        &clean_label,
        taint_sources,
        Some(&channel_id),
        Some(&reply_thread),
    )
    .is_ok()
    {
        pending_replies.insert(
            msg_id,
            PendingReply {
                worker_home,
                chat_key,
                origin: TurnOrigin::User,
                channel: channel_id,
                thread_ts: reply_thread,
                top_level_dm: false,
                source_ts: None,
                eyes_attached: false,
                status_active,
                queued_at: now,
                queued_at_ms: now_epoch,
                sla: SlaTracker::new(now_epoch),
            },
        );
        persist_pending_replies(state, pending_replies);
    } else {
        log_daemon(
            paths,
            "failed to enqueue Slack reply button choice into Moss inbox",
        );
        if status_active {
            let _ = api.assistant_threads_set_status(bot_token, &channel_id, &reply_thread, "");
            let _ = api.agents_sessions_set_status(
                bot_token,
                &channel_id,
                Some(&reply_thread),
                "active",
            );
        }
    }
}

pub(super) fn is_channel_authorized_for_turn_control(
    state: &Path,
    cfg: &Config,
    channel_id: &str,
    user_id: &str,
    from_owner: bool,
) -> bool {
    if routing::validate_channel_id(channel_id).is_err() {
        return false;
    }
    match ChannelKind::from_event(None, channel_id) {
        ChannelKind::Dm => cfg.slack.allow_dm && from_owner,
        ChannelKind::Channel | ChannelKind::Group => {
            is_channel_speaker_authorized(state, cfg, channel_id, user_id)
        }
        ChannelKind::Mpim | ChannelKind::Unknown => false,
    }
}

/// Handle interactive `[Keep waiting]` and `[Stop task]` clicks on a stall card,
/// including out-of-band terminal abort that bypasses the blocked `inbox/` queue.
#[allow(clippy::too_many_arguments)]
pub(super) fn handle_turn_control_interaction(
    state: &Path,
    paths: &Paths,
    api: &dyn SlackApi,
    bot_token: &str,
    cfg: &Config,
    action: &blockkit::TurnControlInteraction,
    pending_replies: &mut HashMap<String, PendingReply>,
) -> Option<(String, String, String)> {
    if action.is_ext_shared_channel {
        log_daemon(
            paths,
            "denied turn control interaction from external Slack Connect channel",
        );
        return None;
    }
    let owner = cfg
        .slack
        .owner_user_id
        .as_deref()
        .map(str::trim)
        .filter(|s| moss_core::config::is_valid_slack_user_id(s))?;
    let from_owner = action.user_id == owner;
    if let Some(ch) = action.channel_id.as_deref() {
        let allowed = match ChannelKind::from_event(None, ch) {
            ChannelKind::Dm => {
                from_owner
                    || cfg
                        .slack
                        .allowed_user_ids
                        .iter()
                        .any(|id| id == &action.user_id)
            }
            ChannelKind::Channel | ChannelKind::Group => {
                is_channel_speaker_authorized(state, cfg, ch, &action.user_id)
            }
            ChannelKind::Mpim | ChannelKind::Unknown => false,
        };
        if !allowed {
            log_daemon(
                paths,
                "denied turn control interaction from unauthorized user or inactive channel",
            );
            return None;
        }
    } else if !from_owner {
        log_daemon(
            paths,
            "denied turn control interaction from unauthorized user",
        );
        return None;
    }
    if cfg.moss.mode == MossMode::Host
        && !policy::can_run_host_command(&cfg.slack, cfg.moss.mode, &action.user_id)
    {
        log_daemon(
            paths,
            "denied turn control interaction under Host-mode command gate",
        );
        return None;
    }

    let main_home = moss::home_dir(state);
    let zh = crate::i18n::lang() == crate::i18n::Lang::Zh;
    let now_epoch = now_ms();

    let Some(existing) = pending_replies.get(&action.msg_id) else {
        // Already finished before the button click: resolve the card cleanly only if
        // the target channel is authorized and coordinates are valid.
        if let (Some(ch), Some(ts)) = (action.channel_id.as_deref(), action.message_ts.as_deref()) {
            if !is_channel_authorized_for_turn_control(state, cfg, ch, &action.user_id, from_owner)
                || routing::validate_thread_ts(ts).is_err()
            {
                log_daemon(
                    paths,
                    "denied turn control card update for unauthorized channel/ts",
                );
                return None;
            }
            let done_text = if zh {
                "刚才那件事已经处理完了。"
            } else {
                "That task already wrapped up."
            };
            let _ = api.chat_update(
                bot_token,
                &UpdateMessageRequest {
                    channel: ch.to_string(),
                    ts: ts.to_string(),
                    text: done_text.to_string(),
                    blocks: Some(vec![]),
                },
            );
        }
        return None;
    };

    // Fail-closed channel binding: stall card click MUST originate from the pending turn's channel.
    if action.channel_id.as_deref() != Some(existing.channel.as_str()) {
        log_daemon(
            paths,
            "denied turn control interaction: channel_id does not match pending turn",
        );
        return None;
    }

    // Owner DM turns may ONLY be controlled by the Owner.
    let is_owner_dm = existing.worker_home == main_home && existing.channel.starts_with('D');
    if is_owner_dm && !from_owner {
        log_daemon(
            paths,
            "denied Owner DM turn control interaction from non-owner user",
        );
        return None;
    }

    if !action.abort {
        if let Some(target) = pending_replies.get_mut(&action.msg_id) {
            let delete_ts = action
                .message_ts
                .clone()
                .or_else(|| target.sla.progress_msg_ts.clone());
            // Reset level back to L1Status so subsequent real blockers can fire L2 alerts again.
            target.sla.level = SlaLevel::L1Status;
            target.sla.last_progress_seen_ms = now_epoch;
            target.sla.stall_card_sent_at_ms = None;
            target.sla.progress_msg_ts = None;
            target.sla.last_checkin_text = None;
            if let Some(ts) = delete_ts {
                let _ = api.chat_delete(bot_token, &target.channel, &ts);
            }
            if target.status_active {
                let st = if zh {
                    "继续处理中…"
                } else {
                    "Still working on it…"
                };
                let loading = progress::initial_loading_messages(zh);
                let _ = api.assistant_threads_set_status_with_loading(
                    bot_token,
                    &target.channel,
                    &target.thread_ts,
                    st,
                    &loading,
                );
                target.sla.last_status_text = Some(st.to_string());
                target.sla.last_status_sent_ms = Some(now_epoch);
            }
        }
        persist_pending_replies(state, pending_replies);
        return None;
    }

    // Out-of-band Abort: remove queued inbox item first, and signal turn-abort.json
    // only when this turn is actually in-flight (not still waiting in `inbox/`).
    if let Some(target) = pending_replies.remove(&action.msg_id) {
        let stopped_msg_ts = target
            .source_ts
            .clone()
            .unwrap_or_else(|| target.thread_ts.clone());
        let stopped_ch = target.channel.clone();
        clear_reply_indicators(
            paths,
            api,
            bot_token,
            &target.channel,
            &target.thread_ts,
            target.source_ts.as_deref(),
            target.eyes_attached,
            target.status_active,
        );
        let mut removed_from_inbox = false;
        for (path, msg) in inbox::waiting(&target.worker_home) {
            if msg.as_ref().is_some_and(|m| m.id == action.msg_id) {
                let _ = inbox::take(&target.worker_home, &path);
                removed_from_inbox = true;
            }
        }
        if !removed_from_inbox {
            progress::clear_active_target(&target.worker_home, Some(&action.msg_id));
            let _ = progress::write_abort(
                &target.worker_home,
                &progress::TurnAbort {
                    schema: progress::PROGRESS_SCHEMA,
                    msg_id: action.msg_id.clone(),
                    requested_at_ms: now_epoch,
                    reason: "slack_button_abort".into(),
                },
            );
        }
        let stopped_text = if zh {
            "好，先停掉刚才那件事了，有别的直接说。"
        } else {
            "Stopped that — go ahead with whatever's next."
        };
        let card_ts = action.message_ts.clone().or(target.sla.progress_msg_ts);
        if let Some(ts) = card_ts {
            let _ = api.chat_update(
                bot_token,
                &UpdateMessageRequest {
                    channel: target.channel.clone(),
                    ts,
                    text: stopped_text.to_string(),
                    blocks: Some(vec![]),
                },
            );
        }
        persist_pending_replies(state, pending_replies);
        return Some((stopped_ch, stopped_msg_ts, action.user_id.clone()));
    }
    None
}

pub(super) fn map_ask_confirm_outcome(
    reason: Option<Reason>,
    intended_status: ResolvedStatus,
    summary: &str,
) -> (ResolvedStatus, String) {
    let zh = crate::i18n::lang() == crate::i18n::Lang::Zh;
    match reason {
        Some(Reason::Answered) => (intended_status, summary.to_string()),
        Some(Reason::Timeout) => (
            ResolvedStatus::Expired,
            if zh {
                "已超时，请在终端确认"
            } else {
                "Timed out — please confirm in your terminal"
            }
            .into(),
        ),
        Some(Reason::AnsweredInSession | Reason::SessionEnded) => (
            ResolvedStatus::AnsweredLocally,
            if zh {
                "会话已不再等待"
            } else {
                "Session is no longer waiting"
            }
            .into(),
        ),
        Some(Reason::InvalidAnswer) => (
            ResolvedStatus::NotWaiting,
            if zh {
                "回答未能应用，请在终端确认"
            } else {
                "Couldn't apply that answer — please confirm in your terminal"
            }
            .into(),
        ),
        None => {
            let note = if summary.is_empty() {
                if zh {
                    "答案已记录，但会话当前未在等待，请在终端确认".to_string()
                } else {
                    "Answer recorded, though the session isn't waiting right now — please check your terminal".to_string()
                }
            } else if zh {
                format!("{summary}\n（答案已记录，但会话当前未在等待，请在终端确认）")
            } else {
                format!("{summary}\n(Answer recorded, though the session isn't waiting right now — please check your terminal)")
            };
            (ResolvedStatus::NotWaiting, note)
        }
    }
}

pub(super) fn format_thread_ask_confirm_reply(
    _ask_id: &str,
    allow: bool,
    reason: Option<Reason>,
) -> String {
    match reason {
        Some(Reason::Answered) => {
            if allow {
                tr!(
                    "Got it — confirmed and unblocked the session.",
                    "收到，已经帮会话确认放行了。"
                )
                .to_string()
            } else {
                tr!(
                    "Understood — declined that request for the session.",
                    "明白，已经帮会话拒绝了。"
                )
                .to_string()
            }
        }
        Some(Reason::Timeout) => tr!(
            "That confirmation already timed out.",
            "这条确认已经超时了。"
        )
        .to_string(),
        Some(Reason::AnsweredInSession | Reason::SessionEnded) => tr!(
            "Too late — the session is no longer waiting on this.",
            "晚了一步，会话已经不再等这条确认了。"
        )
        .to_string(),
        Some(Reason::InvalidAnswer) => tr!(
            "The session couldn't apply that answer.",
            "会话没能应用刚才的回复。"
        )
        .to_string(),
        None => tr!(
            "Recorded your answer, though the session isn't waiting right now.",
            "已经记下你的回复了，不过会话目前没在等待。"
        )
        .to_string(),
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn finalize_ask_confirmation(
    paths: &Paths,
    api: &dyn SlackApi,
    bot_token: &str,
    ask_id: &str,
    card: &PushedAsk,
    pending: &PendingAskConfirm,
    reason: Option<Reason>,
) -> std::result::Result<(), SlackApiError> {
    let zh = crate::i18n::lang() == crate::i18n::Lang::Zh;
    let (final_status, final_summary) =
        map_ask_confirm_outcome(reason, pending.intended_status, &pending.summary);
    let mut update_err: Option<SlackApiError> = None;
    if !card.channel.is_empty() && !card.ts.is_empty() {
        let blocks =
            blockkit::render_resolved_blocks_lang(&card.header, &final_summary, final_status, zh);
        let text = if final_summary.is_empty() {
            card.header.clone()
        } else {
            format!("{} — {final_summary}", card.header)
        };
        if let Err(e) = api.chat_update(
            bot_token,
            &UpdateMessageRequest {
                channel: card.channel.clone(),
                ts: card.ts.clone(),
                text,
                blocks: Some(blocks),
            },
        ) {
            log_daemon(paths, &format!("chat.update failed for {ask_id}: {e}"));
            update_err = Some(e);
        }
    }
    if let Some((ref channel, ref thread_ts, allow)) = pending.reply_target {
        let reply = format_thread_ask_confirm_reply(ask_id, allow, reason);
        let req = PostMessageRequest {
            channel: channel.clone(),
            text: reply,
            thread_ts: thread_ts.clone(),
            blocks: None,
        };
        if let Err(e) = api.chat_post_message(bot_token, &req) {
            log_daemon(
                paths,
                &format!("failed to post ask confirmation reply for {ask_id}: {e}"),
            );
        }
    }
    match update_err {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn handle_skill_approval_interaction(
    state: &Path,
    paths: &Paths,
    api: &dyn SlackApi,
    bot_token: &str,
    cfg: &Config,
    action: SlackSkillAction,
    pushed_skills: &mut HashMap<String, PushedSkillCard>,
) {
    if action.is_ext_shared_channel {
        log_daemon(
            paths,
            "denied skill approval action from externally shared channel",
        );
        return;
    }
    if !policy::authorize_ask_interaction(&cfg.slack, &action.user_id) {
        log_daemon(paths, "denied skill approval action from non-owner user");
        return;
    }

    let home = moss::home_dir(state);
    let outcome = if action.approve {
        skills_user::approve_proposal_verified(
            &home,
            &action.proposal_id,
            &action.user_id,
            action.expected_content_sha256.as_deref(),
        )
    } else {
        skills_user::reject_proposal(&home, &action.proposal_id, &action.user_id)
    };

    match outcome {
        Ok(decided) => {
            let saved = pushed_skills.remove(&action.proposal_id);
            let channel = if !action.channel_id.is_empty() {
                action.channel_id
            } else {
                saved
                    .as_ref()
                    .map(|c| c.channel.clone())
                    .unwrap_or_default()
            };
            let ts = if !action.message_ts.is_empty() {
                action.message_ts
            } else {
                saved.as_ref().map(|c| c.ts.clone()).unwrap_or_default()
            };
            if !channel.is_empty() && !ts.is_empty() {
                let zh = crate::i18n::lang() == crate::i18n::Lang::Zh;
                let blocks = blockkit::render_skill_resolved_blocks_lang(
                    &decided.skill_name,
                    action.approve,
                    &action.user_id,
                    zh,
                );
                let text = match (action.approve, zh) {
                    (true, true) => format!("已保存技能「{}」", decided.skill_name),
                    (true, false) => format!("Approved skill \"{}\"", decided.skill_name),
                    (false, true) => format!("已取消保存技能「{}」", decided.skill_name),
                    (false, false) => format!("Declined skill \"{}\"", decided.skill_name),
                };
                if let Err(e) = api.chat_update(
                    bot_token,
                    &UpdateMessageRequest {
                        channel,
                        ts,
                        text,
                        blocks: Some(blocks),
                    },
                ) {
                    log_daemon(paths, &format!("failed to update skill approval card: {e}"));
                }
            }
            log_daemon(
                paths,
                &format!(
                    "skill proposal {} ({}) {} by Owner",
                    decided.id,
                    decided.skill_name,
                    if action.approve {
                        "approved"
                    } else {
                        "rejected"
                    }
                ),
            );
        }
        Err(e) => {
            log_daemon(
                paths,
                &format!(
                    "skill proposal {} action failed: {}",
                    action.proposal_id,
                    redact_text(&e.to_string())
                ),
            );
            if let Ok(Some(existing)) = skills_user::get_proposal(&home, &action.proposal_id) {
                if existing.status != ProposalStatus::Pending {
                    let saved = pushed_skills.remove(&action.proposal_id);
                    let channel = if !action.channel_id.is_empty() {
                        action.channel_id
                    } else {
                        saved
                            .as_ref()
                            .map(|c| c.channel.clone())
                            .unwrap_or_default()
                    };
                    let ts = if !action.message_ts.is_empty() {
                        action.message_ts
                    } else {
                        saved.as_ref().map(|c| c.ts.clone()).unwrap_or_default()
                    };
                    if !channel.is_empty() && !ts.is_empty() {
                        let zh = crate::i18n::lang() == crate::i18n::Lang::Zh;
                        let approved = existing.status == ProposalStatus::Approved;
                        let actor = existing.decided_by.as_deref().unwrap_or("Owner");
                        let blocks = blockkit::render_skill_resolved_blocks_lang(
                            &existing.skill_name,
                            approved,
                            actor,
                            zh,
                        );
                        let text = if zh {
                            format!("技能「{}」已处理", existing.skill_name)
                        } else {
                            format!("Skill \"{}\" already decided", existing.skill_name)
                        };
                        let _ = api.chat_update(
                            bot_token,
                            &UpdateMessageRequest {
                                channel,
                                ts,
                                text,
                                blocks: Some(blocks),
                            },
                        );
                    }
                }
            }
        }
    }
}

/// Dispatch a saved `cc-moss` self-upgrade brief to a bound running dev session (D4).
pub(super) fn dispatch_upgrade_idea_to_dev_session(
    state: &Path,
    paths: &Paths,
    dev_session: &str,
    proposal: &EvolveProposal,
) -> bool {
    let target_name = dev_session.trim();
    if target_name.is_empty() {
        return false;
    }
    let Ok(reg) = Registry::open_read_only(&state.join("registry.db")) else {
        log_daemon(
            paths,
            &format!("upgrade-idea dispatch skipped: cannot open registry for `{target_name}`"),
        );
        return false;
    };
    let Ok(slots) = reg.slots() else {
        return false;
    };
    let Some(slot) = slots.into_iter().find(|s| {
        !s.is_moss() && (s.name.as_deref() == Some(target_name) || s.slot_id == target_name)
    }) else {
        log_daemon(
            paths,
            &format!(
                "upgrade-idea {} saved, but dev session `{target_name}` was not found",
                proposal.id
            ),
        );
        return false;
    };
    if crate::reconcile::slot_effective_status(&slot) != SlotStatus::Running {
        log_daemon(
            paths,
            &format!(
                "upgrade-idea {} saved, but dev session `{target_name}` is offline",
                proposal.id
            ),
        );
        return false;
    }
    let idea_path = proposal
        .upgrade_idea_path
        .as_deref()
        .unwrap_or("(saved under upgrade-ideas/)");
    let brief = format!(
        "[Moss %learn 自升级建议 · {}]\n摘要：{}\n提案文件：{idea_path}\n\n{}\n",
        proposal.id,
        proposal.summary,
        proposal.draft_content.trim()
    );
    match crate::cmd::send::send_to_slot(state, &slot, &brief) {
        Ok(()) => {
            log_daemon(
                paths,
                &format!(
                    "dispatched upgrade-idea {} to running dev session `{target_name}`",
                    proposal.id
                ),
            );
            true
        }
        Err(e) => {
            log_daemon(
                paths,
                &format!(
                    "upgrade-idea {} saved, but dispatch to `{target_name}` failed: {}",
                    proposal.id,
                    redact_text(&e.to_string())
                ),
            );
            false
        }
    }
}

fn finalize_evolve_side_effects(
    state: &Path,
    paths: &Paths,
    home: &Path,
    decided: &EvolveProposal,
    zh: bool,
) -> Option<String> {
    match decided.status {
        EvolveStatus::Applied => {
            if matches!(
                decided.target,
                EvolveTarget::User | EvolveTarget::Soul | EvolveTarget::Override { .. }
            ) {
                crate::cmd::moss::propagate_persona_changes(state, home);
                if let Ok(brain) = moss_core::brain::Brain::open(home) {
                    let _ = brain.reindex();
                }
            }
            None
        }
        EvolveStatus::SavedMemory => {
            if let Ok(brain) = moss_core::brain::Brain::open(home) {
                let _ = brain.reindex();
            }
            None
        }
        EvolveStatus::DispatchedUpgrade => {
            if let EvolveTarget::UpgradeIdea {
                ref dev_session,
                ref overlay_builtin,
                ref overlay_draft,
            } = decided.target
            {
                if overlay_builtin.is_some() && overlay_draft.is_some() {
                    crate::cmd::moss::propagate_persona_changes(state, home);
                    if let Ok(brain) = moss_core::brain::Brain::open(home) {
                        let _ = brain.reindex();
                    }
                }
                if let Some(dev_name) = dev_session.as_deref() {
                    if !dispatch_upgrade_idea_to_dev_session(state, paths, dev_name, decided) {
                        let safe_dev = policy::sanitize_outbound(dev_name);
                        return Some(if zh {
                            format!("⚠️ 开发会话 `{safe_dev}` 当前不在线，升级建议已先保存下来。")
                        } else {
                            format!(
                                "⚠️ Dev session `{safe_dev}` is currently offline — saved the upgrade idea for later."
                            )
                        });
                    }
                }
            }
            None
        }
        EvolveStatus::SavedUpgradeIdea | EvolveStatus::Discarded | EvolveStatus::Pending => None,
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn handle_evolve_interaction(
    state: &Path,
    paths: &Paths,
    api: &dyn SlackApi,
    bot_token: &str,
    cfg: &Config,
    action: EvolveInteraction,
    pushed_evolves: &mut HashMap<String, PushedEvolveCard>,
) {
    if action.is_ext_shared_channel {
        log_daemon(
            paths,
            "denied evolve proposal action from externally shared channel",
        );
        return;
    }
    if !policy::authorize_ask_interaction(&cfg.slack, &action.user_id) {
        log_daemon(paths, "denied evolve proposal action from non-owner user");
        return;
    }

    let home = moss::home_dir(state);
    let zh = crate::i18n::lang() == crate::i18n::Lang::Zh;
    let outcome = evolution::apply_verified(
        state,
        &home,
        &action.proposal_id,
        Some(&action.expected_sha256),
        action.decision,
        &action.user_id,
    );

    match outcome {
        Ok(decided) => {
            let dispatch_note = finalize_evolve_side_effects(state, paths, &home, &decided, zh);

            let saved = pushed_evolves.remove(&action.proposal_id);
            let channel = if !action.channel_id.is_empty() {
                action.channel_id
            } else {
                saved
                    .as_ref()
                    .map(|c| c.channel.clone())
                    .unwrap_or_default()
            };
            let ts = if !action.message_ts.is_empty() {
                action.message_ts
            } else {
                saved.as_ref().map(|c| c.ts.clone()).unwrap_or_default()
            };
            if !channel.is_empty() && !ts.is_empty() {
                let mut blocks = blockkit::render_evolve_resolved_blocks(&decided, zh);
                if let Some(note) = dispatch_note {
                    blocks.push(json!({
                        "type": "context",
                        "elements": [{
                            "type": "mrkdwn",
                            "text": note
                        }]
                    }));
                }
                let text = blockkit::evolve_proposal_fallback_text(&decided, zh);
                if let Err(e) = api.chat_update(
                    bot_token,
                    &UpdateMessageRequest {
                        channel,
                        ts,
                        text,
                        blocks: Some(blocks),
                    },
                ) {
                    log_daemon(
                        paths,
                        &format!("failed to update evolve proposal card: {e}"),
                    );
                }
            }
            log_daemon(
                paths,
                &format!(
                    "evolve proposal {} decided ({:?} -> {:?}) by Owner",
                    decided.id, action.decision, decided.status
                ),
            );
        }
        Err(e) => {
            log_daemon(
                paths,
                &format!(
                    "evolve proposal {} action failed: {}",
                    action.proposal_id,
                    redact_text(&e.to_string())
                ),
            );
            if let Ok(existing) = evolution::load(state, &action.proposal_id) {
                if existing.status != EvolveStatus::Pending {
                    let saved = pushed_evolves.remove(&action.proposal_id);
                    let channel = if !action.channel_id.is_empty() {
                        action.channel_id
                    } else {
                        saved
                            .as_ref()
                            .map(|c| c.channel.clone())
                            .unwrap_or_default()
                    };
                    let ts = if !action.message_ts.is_empty() {
                        action.message_ts
                    } else {
                        saved.as_ref().map(|c| c.ts.clone()).unwrap_or_default()
                    };
                    if !channel.is_empty() && !ts.is_empty() {
                        let blocks = blockkit::render_evolve_resolved_blocks(&existing, zh);
                        let _ = api.chat_update(
                            bot_token,
                            &UpdateMessageRequest {
                                channel,
                                ts,
                                text: blockkit::evolve_proposal_fallback_text(&existing, zh),
                                blocks: Some(blocks),
                            },
                        );
                    }
                }
            }
        }
    }
}

pub(super) enum StepUpMatch {
    Found(String),
    Ambiguous(Vec<String>),
    None,
}

pub(super) fn format_short_id_list(ids: &[String]) -> String {
    ids.iter()
        .take(5)
        .map(|id| {
            let short: String = id.chars().take(MIN_STEP_UP_PREFIX_LEN).collect();
            format!("`{short}`")
        })
        .collect::<Vec<_>>()
        .join(", ")
}

pub(super) fn match_pending_step_up(
    pending: &[StepUpRequest],
    opt_id: Option<&str>,
    channel_id: &str,
    reply_thread: &str,
) -> StepUpMatch {
    // Owner MUST have received the Step-Up approval card in Slack before resolving it.
    let pushed: Vec<&StepUpRequest> = pending
        .iter()
        .filter(|r| {
            r.pushed_message_ts
                .as_deref()
                .map(str::trim)
                .is_some_and(|s| !s.is_empty())
        })
        .collect();

    if let Some(raw_id) = opt_id.map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(exact) = pushed.iter().find(|r| r.id == raw_id) {
            return StepUpMatch::Found(exact.id.clone());
        }
        if raw_id.chars().count() < MIN_STEP_UP_PREFIX_LEN {
            return StepUpMatch::None;
        }
        let upper = raw_id.to_ascii_uppercase();
        let matches: Vec<&StepUpRequest> = pushed
            .iter()
            .copied()
            .filter(|r| r.id.to_ascii_uppercase().starts_with(&upper))
            .collect();
        return match matches.as_slice() {
            [only] => StepUpMatch::Found(only.id.clone()),
            [] => StepUpMatch::None,
            many => StepUpMatch::Ambiguous(many.iter().map(|r| r.id.clone()).collect()),
        };
    }

    // Bare `!approve` / `!deny` MUST reply strictly in the pushed Step-Up card's own
    // channel and thread (`pushed_thread_ts` when posted inside Owner's active Assistant DM
    // thread, else `pushed_message_ts` when posted at DM root) — NEVER match globally.
    let in_thread: Vec<&StepUpRequest> = pushed
        .iter()
        .copied()
        .filter(|r| {
            r.pushed_channel_id.as_deref() == Some(channel_id)
                && r.pushed_thread_ts
                    .as_deref()
                    .or(r.pushed_message_ts.as_deref())
                    == Some(reply_thread)
        })
        .collect();
    match in_thread.as_slice() {
        [only] => StepUpMatch::Found(only.id.clone()),
        [] => StepUpMatch::None,
        many => StepUpMatch::Ambiguous(many.iter().map(|r| r.id.clone()).collect()),
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn resolve_step_up_thread_command(
    state: &Path,
    paths: &Paths,
    api: &dyn SlackApi,
    bot_token: &str,
    cfg: &Config,
    sender_id: &str,
    req_id: &str,
    allow: bool,
    now: i64,
    post_reply: &dyn Fn(&str),
) {
    let owner_id = cfg.slack.owner_user_id.as_deref().unwrap_or("");
    let outcome = if allow {
        StepUpStore::approve_verified(state, req_id, None, sender_id, owner_id, now)
    } else {
        StepUpStore::deny_request(
            state,
            req_id,
            sender_id,
            owner_id,
            "denied by owner via Slack thread command",
            now,
        )
    };
    match outcome {
        Ok(updated) => {
            update_step_up_card_receipt(
                paths,
                api,
                bot_token,
                &updated,
                updated.pushed_channel_id.as_deref(),
                updated.pushed_message_ts.as_deref(),
                allow,
                sender_id,
            );
            let msg = if allow {
                maybe_wake_moss_after_step_up_approval(state, paths, cfg, &updated, now);
                tr!(
                    "Confirmed — continuing with that step now.",
                    "收到，已确认，我继续执行刚才那步。"
                )
            } else {
                tr!(
                    "Understood — cancelled that action.",
                    "明白，已取消这项操作。"
                )
            };
            post_reply(msg);
        }
        Err(e) => {
            log_daemon(
                paths,
                &format!(
                    "thread step-up command for {req_id} failed: {}",
                    redact_text(&e.to_string())
                ),
            );
            if let Ok(Some(existing)) = StepUpStore::load_request(state, req_id) {
                if existing.status != StepUpStatus::Pending || existing.is_expired(now) {
                    let (approved, actor_label) = step_up_terminal_receipt_meta(&existing);
                    update_step_up_card_receipt(
                        paths,
                        api,
                        bot_token,
                        &existing,
                        existing.pushed_channel_id.as_deref(),
                        existing.pushed_message_ts.as_deref(),
                        approved,
                        &actor_label,
                    );
                }
            }
            post_reply(tr!(
                "That confirmation has already expired or been handled.",
                "这条确认已经过期或处理过了。"
            ));
        }
    }
}

/// Reliably enqueue a high-priority `KIND_STEP_UP_RESUME` inbox turn into OwnerMain
/// whenever the Owner approves a Step-Up card (EVEN IF the originally blocked turn
/// is still finishing or already exited), carrying `approved_step_up_digest` and
/// origin routing so Moss immediately executes the approved action without stalling.
pub(super) fn maybe_wake_moss_after_step_up_approval(
    state: &Path,
    paths: &Paths,
    cfg: &Config,
    updated: &StepUpRequest,
    now: i64,
) {
    if !cfg.is_moss_kube_enabled() || updated.status != StepUpStatus::Approved {
        return;
    }
    let home = moss::home_dir(state);
    let summary = policy::sanitize_outbound(updated.action_summary.trim());
    let text = format!(
        "[Step-Up 已批准 · {}] Owner 已确认批准原轮次 `{}` 中被拦截的操作：{summary}\n\
         请立即执行该已批准操作（如为 `moss act`，请直接执行对应 `cc-moss {} --wait`），完成后向 Owner 简短汇报结果。",
        updated.id, updated.turn_id, summary
    );
    let msg = inbox::Message::step_up_resume(
        inbox::new_id(now),
        rfc3339(now),
        text,
        updated.origin_channel.clone(),
        updated.origin_thread_ts.clone(),
        Some(updated.action_digest.clone()),
    );
    if let Err(e) = inbox::put(&home, &msg) {
        log_daemon(
            paths,
            &format!(
                "step-up request {} approved auto-resume enqueue failed: {}",
                updated.id,
                redact_text(&e.to_string())
            ),
        );
    }
}

pub(super) fn handle_step_up_interaction(
    state: &Path,
    paths: &Paths,
    api: &dyn SlackApi,
    bot_token: &str,
    cfg: &Config,
    interaction: &StepUpInteraction,
) {
    if interaction.is_ext_shared_channel {
        log_daemon(
            paths,
            "denied step-up approval action from externally shared channel",
        );
        return;
    }
    if !policy::authorize_ask_interaction(&cfg.slack, &interaction.user_id) {
        log_daemon(paths, "denied step-up approval action from non-owner user");
        return;
    }

    let owner_id = cfg.slack.owner_user_id.as_deref().unwrap_or("");
    let now = now_ms();
    let outcome = if interaction.approve {
        StepUpStore::approve_verified(
            state,
            &interaction.request_id,
            Some(&interaction.digest_prefix),
            &interaction.user_id,
            owner_id,
            now,
        )
    } else {
        StepUpStore::deny_request(
            state,
            &interaction.request_id,
            &interaction.user_id,
            owner_id,
            "denied by owner via Slack button",
            now,
        )
    };

    match outcome {
        Ok(updated) => {
            update_step_up_card_receipt(
                paths,
                api,
                bot_token,
                &updated,
                interaction.channel_id.as_deref(),
                interaction.message_ts.as_deref(),
                interaction.approve,
                &interaction.user_id,
            );
            if interaction.approve {
                maybe_wake_moss_after_step_up_approval(state, paths, cfg, &updated, now);
            }
            log_daemon(
                paths,
                &format!(
                    "step-up request {} ({}) {} by Owner",
                    updated.id,
                    updated.action_kind.as_str(),
                    if interaction.approve {
                        "approved"
                    } else {
                        "denied"
                    }
                ),
            );
        }
        Err(e) => {
            log_daemon(
                paths,
                &format!(
                    "step-up request {} action failed: {}",
                    interaction.request_id,
                    redact_text(&e.to_string())
                ),
            );
            if let Ok(Some(existing)) = StepUpStore::load_request(state, &interaction.request_id) {
                if existing.status != StepUpStatus::Pending || existing.is_expired(now) {
                    let (approved, actor_label) = step_up_terminal_receipt_meta(&existing);
                    update_step_up_card_receipt(
                        paths,
                        api,
                        bot_token,
                        &existing,
                        interaction.channel_id.as_deref(),
                        interaction.message_ts.as_deref(),
                        approved,
                        &actor_label,
                    );
                }
            }
        }
    }
}

pub(super) fn handle_ask_interaction(
    state: &Path,
    paths: &Paths,
    api: &dyn SlackApi,
    bot_token: &str,
    action: SlackAskAction,
    pushed_asks: &mut HashMap<String, PushedAsk>,
) {
    let zh = crate::i18n::lang() == crate::i18n::Lang::Zh;
    let ask_store = ask::Store::new(state);
    match action {
        SlackAskAction::StateChangeOnly { .. } => {}
        SlackAskAction::OpenCustomModal {
            ask_id,
            question_index,
            trigger_id,
            channel_id,
            message_ts,
            ..
        } => {
            let prompt = ask_store
                .get(&ask_id)
                .and_then(|a| {
                    a.questions
                        .and_then(|qs| qs.get(question_index).cloned())
                        .and_then(|q| {
                            q.get("question")
                                .and_then(Value::as_str)
                                .map(str::to_string)
                        })
                })
                .unwrap_or_else(|| {
                    tr!("Enter your custom reply", "请输入你的自定义回答").to_string()
                });
            let modal = blockkit::render_custom_reply_modal_lang(
                &ask_id,
                question_index,
                &prompt,
                &channel_id,
                &message_ts,
                zh,
            );
            if let Err(e) = api.views_open(bot_token, &trigger_id, &modal) {
                log_daemon(paths, &format!("views.open failed: {e}"));
            }
        }
        other => {
            let (ask_id, channel_id, message_ts) = match &other {
                SlackAskAction::Permission {
                    ask_id,
                    channel_id,
                    message_ts,
                    ..
                }
                | SlackAskAction::SingleButton {
                    ask_id,
                    channel_id,
                    message_ts,
                    ..
                }
                | SlackAskAction::FormSubmit {
                    ask_id,
                    channel_id,
                    message_ts,
                    ..
                }
                | SlackAskAction::CustomReplySubmit {
                    ask_id,
                    channel_id,
                    message_ts,
                    ..
                } => (ask_id.clone(), channel_id.clone(), message_ts.clone()),
                _ => return,
            };

            // Keep `pushed_asks` intact until validation & `ask_store.answer` succeed or hit a
            // terminal state, so validation errors (e.g. incomplete multi-question form) or
            // transient I/O errors never cause `sync_asks` to re-post duplicate cards every 250ms.
            let tracked = pushed_asks.get(&ask_id).cloned();
            if tracked
                .as_ref()
                .is_some_and(|p| p.pending_confirm.is_some())
            {
                return;
            }
            let target_channel = if !channel_id.is_empty() {
                channel_id
            } else {
                tracked
                    .as_ref()
                    .map(|p| p.channel.clone())
                    .unwrap_or_default()
            };
            let target_ts = if !message_ts.is_empty() {
                message_ts
            } else {
                tracked.as_ref().map(|p| p.ts.clone()).unwrap_or_default()
            };

            let Some(ask_obj) = ask_store.get(&ask_id) else {
                pushed_asks.remove(&ask_id);
                if !target_channel.is_empty() && !target_ts.is_empty() {
                    let header = tracked
                        .map(|p| p.header)
                        .unwrap_or_else(|| tr!("Pending question", "待确认问题").to_string());
                    let blocks = blockkit::render_resolved_blocks_lang(
                        &header,
                        "",
                        ResolvedStatus::Expired,
                        zh,
                    );
                    let _ = api.chat_update(
                        bot_token,
                        &UpdateMessageRequest {
                            channel: target_channel,
                            ts: target_ts,
                            text: header,
                            blocks: Some(blocks),
                        },
                    );
                }
                return;
            };

            let header = tracked
                .as_ref()
                .map(|p| p.header.clone())
                .unwrap_or_else(|| blockkit::ask_card_header_lang(&ask_obj, zh));

            let (answer, summary, resolved_status) =
                match blockkit::build_ask_answer_lang(&ask_obj, &other, zh) {
                    Ok(v) => v,
                    Err(e) => {
                        log_daemon(paths, &format!("invalid ask selection for {ask_id}: {e}"));
                        return;
                    }
                };

            match ask_store.answer(&ask_id, &answer) {
                Ok(()) => {
                    let pending = PendingAskConfirm {
                        summary,
                        intended_status: resolved_status,
                        reply_target: None,
                        deadline: Instant::now() + ASK_CONFIRM_TIMEOUT,
                    };
                    let thread_ts = tracked.as_ref().and_then(|p| p.thread_ts.clone());
                    let pushed_at_ms = tracked.as_ref().map_or_else(now_ms, |p| p.pushed_at_ms);
                    if let Some(closed) = ask_store.closed(&ask_id) {
                        pushed_asks.remove(&ask_id);
                        let card = PushedAsk {
                            channel: target_channel,
                            ts: target_ts,
                            thread_ts,
                            header,
                            pending_confirm: None,
                            pushed_at_ms,
                        };
                        let _ = finalize_ask_confirmation(
                            paths,
                            api,
                            bot_token,
                            &ask_id,
                            &card,
                            &pending,
                            Some(closed.reason),
                        );
                    } else {
                        pushed_asks.insert(
                            ask_id,
                            PushedAsk {
                                channel: target_channel,
                                ts: target_ts,
                                thread_ts,
                                header,
                                pending_confirm: Some(pending),
                                pushed_at_ms,
                            },
                        );
                    }
                }
                Err(AnswerError::AlreadyAnswered) => {
                    pushed_asks.remove(&ask_id);
                    if !target_channel.is_empty() && !target_ts.is_empty() {
                        let blocks = blockkit::render_resolved_blocks_lang(
                            &header,
                            &summary,
                            ResolvedStatus::AnsweredLocally,
                            zh,
                        );
                        if let Err(e) = api.chat_update(
                            bot_token,
                            &UpdateMessageRequest {
                                channel: target_channel,
                                ts: target_ts,
                                text: format!("{header} — {summary}"),
                                blocks: Some(blocks),
                            },
                        ) {
                            log_daemon(paths, &format!("chat.update failed for {ask_id}: {e}"));
                        }
                    }
                }
                Err(AnswerError::Closed | AnswerError::NotFound) => {
                    pushed_asks.remove(&ask_id);
                    if !target_channel.is_empty() && !target_ts.is_empty() {
                        let blocks = blockkit::render_resolved_blocks_lang(
                            &header,
                            "",
                            ResolvedStatus::Expired,
                            zh,
                        );
                        if let Err(e) = api.chat_update(
                            bot_token,
                            &UpdateMessageRequest {
                                channel: target_channel,
                                ts: target_ts,
                                text: header,
                                blocks: Some(blocks),
                            },
                        ) {
                            log_daemon(paths, &format!("chat.update failed for {ask_id}: {e}"));
                        }
                    }
                }
                Err(e) => {
                    log_daemon(paths, &format!("failed to record ask answer {ask_id}: {e}"));
                }
            }
        }
    }
}

/// Handle a 1-Tap Cron approval/rejection button click from Slack:
/// strictly Owner-only and refuses externally shared channels (`is_ext_shared_channel`).
#[allow(clippy::too_many_arguments)]
pub(super) fn handle_cron_interaction(
    state: &Path,
    paths: &Paths,
    api: &dyn SlackApi,
    bot_token: &str,
    cfg: &Config,
    action: CronInteraction,
    pushed_crons: &mut HashMap<String, PushedCronCard>,
) {
    if action.is_ext_shared_channel {
        log_daemon(
            paths,
            "denied cron proposal action from externally shared channel",
        );
        return;
    }
    if !policy::authorize_ask_interaction(&cfg.slack, &action.user_id) {
        log_daemon(paths, "denied cron proposal action from non-owner user");
        return;
    }

    let brain_home = moss::home_dir(state);
    let zh = crate::i18n::lang() == crate::i18n::Lang::Zh;
    match proactive::decide_cron_proposal(
        state,
        &brain_home,
        &action.proposal_id,
        action.approve,
        &action.user_id,
    ) {
        Ok((decided, _created_job)) => {
            let saved = pushed_crons.remove(&action.proposal_id);
            let channel = if !action.channel_id.is_empty() {
                action.channel_id
            } else {
                saved
                    .as_ref()
                    .map(|c| c.channel.clone())
                    .unwrap_or_default()
            };
            let ts = if !action.message_ts.is_empty() {
                action.message_ts
            } else {
                saved.as_ref().map(|c| c.ts.clone()).unwrap_or_default()
            };
            if !channel.is_empty() && !ts.is_empty() {
                let blocks = blockkit::render_cron_resolved_blocks(&decided, zh);
                let text = blockkit::cron_proposal_fallback_text(&decided, zh);
                if let Err(e) = api.chat_update(
                    bot_token,
                    &UpdateMessageRequest {
                        channel,
                        ts,
                        text,
                        blocks: Some(blocks),
                    },
                ) {
                    log_daemon(paths, &format!("failed to update cron proposal card: {e}"));
                }
            }
            log_daemon(
                paths,
                &format!(
                    "cron proposal {} decided (approve={} -> {:?}) by Owner",
                    decided.id, action.approve, decided.status
                ),
            );
        }
        Err(e) => {
            log_daemon(
                paths,
                &format!(
                    "cron proposal {} action failed: {}",
                    action.proposal_id,
                    redact_text(&e.to_string())
                ),
            );
            if let Ok(Some(existing)) = proactive::get_cron_proposal(state, &action.proposal_id) {
                if existing.status != proactive::CronProposalStatus::Pending {
                    let saved = pushed_crons.remove(&action.proposal_id);
                    let channel = if !action.channel_id.is_empty() {
                        action.channel_id
                    } else {
                        saved
                            .as_ref()
                            .map(|c| c.channel.clone())
                            .unwrap_or_default()
                    };
                    let ts = if !action.message_ts.is_empty() {
                        action.message_ts
                    } else {
                        saved.as_ref().map(|c| c.ts.clone()).unwrap_or_default()
                    };
                    if !channel.is_empty() && !ts.is_empty() {
                        let blocks = blockkit::render_cron_resolved_blocks(&existing, zh);
                        let _ = api.chat_update(
                            bot_token,
                            &UpdateMessageRequest {
                                channel,
                                ts,
                                text: blockkit::cron_proposal_fallback_text(&existing, zh),
                                blocks: Some(blocks),
                            },
                        );
                    }
                }
            }
        }
    }
}
