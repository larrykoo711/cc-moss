#[allow(unused_imports)]
use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn handle_non_owner_dm_blocked(
    state: &Path,
    paths: &Paths,
    api: &dyn SlackApi,
    bot_token: &str,
    cfg: &Config,
    inbound: &InboundMessage,
    now: Instant,
    dedup: &mut EventDedup,
    owner_dm_cache: &mut Option<(String, String)>,
    non_owner_dm_guard: &mut NonOwnerDmGuard,
) {
    if !dedup.check_and_insert(&inbound.channel_id, &inbound.ts, now) {
        return;
    }
    let Some(sender_id) = inbound
        .user_id
        .as_deref()
        .map(str::trim)
        .filter(|s| is_valid_slack_user_id(s))
    else {
        return;
    };

    let action = non_owner_dm_guard.evaluate(sender_id, &inbound.channel_id, now);
    match action {
        NonOwnerDmAction::SilentDrop => {}
        NonOwnerDmAction::Deflect {
            shield_activated,
            notify_shield,
        } => {
            let reply_text = tr!(
                "Hi! My DMs are private to my owner — feel free to @mention me in a shared channel and I'll be glad to help there.",
                "你好！私信这边只对本人开放，方便的话在群里 @我 聊就行，我马上来配合。"
            );
            let req = PostMessageRequest {
                channel: inbound.channel_id.clone(),
                text: reply_text.to_string(),
                thread_ts: inbound.thread_ts.clone(),
                blocks: None,
            };
            if let Err(e) = api.chat_post_message(bot_token, &req) {
                log_daemon(
                    paths,
                    &format!("failed to post non-owner DM deflection reply: {e}"),
                );
            }
            let audit_line = json!({
                "schema": 1,
                "at": rfc3339(now_ms()),
                "by": "slack-bridge",
                "action": "slack.non_owner_dm_deflected",
                "args": [sender_id, &inbound.channel_id],
                "outcome": "done",
                "message": format!("Non-owner DM from {sender_id} deflected to shared channels"),
            });
            let _ = append_audit(&audit_path(state), &audit_line.to_string());

            if let Some(owner_dm) = resolve_owner_dm_channel(
                paths,
                api,
                bot_token,
                cfg,
                owner_dm_cache,
                "non-owner DM deflection notice",
            ) {
                let notice = tr!(
                    format!(
                        "Heads up: <@{sender_id}> just sent me a DM. I politely pointed them to a shared channel without sharing any context."
                    ),
                    format!(
                        "顺便说一声，<@{sender_id}> 刚才私信了我，我已经礼貌请对方去群里聊了，没回任何内部信息。"
                    )
                );
                if let Err(e) =
                    post_to_owner_dm(paths, api, bot_token, &owner_dm, notice, None, None)
                {
                    log_daemon(
                        paths,
                        &format!("failed to notify Owner about non-owner DM deflection: {e}"),
                    );
                }
            }

            if shield_activated {
                let shield_audit = json!({
                    "schema": 1,
                    "at": rfc3339(now_ms()),
                    "by": "slack-bridge",
                    "action": "slack.non_owner_dm_shielded",
                    "args": [sender_id, &inbound.channel_id],
                    "outcome": "done",
                    "message": format!("24h silent DM shield activated for non-owner {sender_id}"),
                });
                let _ = append_audit(&audit_path(state), &shield_audit.to_string());
                if notify_shield {
                    notify_owner_dm_shield(paths, api, bot_token, cfg, owner_dm_cache, sender_id);
                }
            }
        }
        NonOwnerDmAction::ShieldTriggered { notify_owner } => {
            let shield_audit = json!({
                "schema": 1,
                "at": rfc3339(now_ms()),
                "by": "slack-bridge",
                "action": "slack.non_owner_dm_shielded",
                "args": [sender_id, &inbound.channel_id],
                "outcome": "done",
                "message": format!("24h silent DM shield activated for non-owner {sender_id}"),
            });
            let _ = append_audit(&audit_path(state), &shield_audit.to_string());
            if notify_owner {
                notify_owner_dm_shield(paths, api, bot_token, cfg, owner_dm_cache, sender_id);
            }
        }
    }
}

pub(super) fn notify_owner_dm_shield(
    paths: &Paths,
    api: &dyn SlackApi,
    bot_token: &str,
    cfg: &Config,
    owner_dm_cache: &mut Option<(String, String)>,
    sender_id: &str,
) {
    if let Some(owner_dm) = resolve_owner_dm_channel(
        paths,
        api,
        bot_token,
        cfg,
        owner_dm_cache,
        "non-owner DM shield alert",
    ) {
        let alert = tr!(
            format!(
                "<@{sender_id}> sent repeated DMs in a short span, so I've muted them for 24 hours."
            ),
            format!("<@{sender_id}> 短时间内连续发了好几条私信，我先自动静音 24 小时了。")
        );
        if let Err(e) = post_to_owner_dm(paths, api, bot_token, &owner_dm, alert, None, None) {
            log_daemon(
                paths,
                &format!("failed to notify Owner about non-owner DM shield: {e}"),
            );
        }
    }
}

pub(super) struct EditedMessageCandidate {
    pub(super) user_id: String,
    pub(super) message_ts: String,
    pub(super) thread_ts: Option<String>,
    pub(super) edited_ts: String,
    pub(super) subtype: Option<String>,
    pub(super) text: String,
}

/// Parse a Slack `message` event with `subtype == "message_changed"` fail-closed:
/// - Rejects link unfurls / attachment-only updates (`edited.ts` MUST exist and text MUST change).
/// - Rejects bot messages, self-echoes, cross-user edits, and disallowed inner subtypes.
pub(super) fn extract_edited_message_event(
    event: &Value,
    bot_user_id: &str,
) -> Option<EditedMessageCandidate> {
    let msg = event.get("message")?.as_object()?;
    if msg.get("bot_id").and_then(Value::as_str).is_some() {
        return None;
    }
    let inner_subtype = msg
        .get("subtype")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    if let Some(ref sub) = inner_subtype {
        if !matches!(sub.as_str(), "file_share" | "thread_broadcast") {
            return None;
        }
    }
    let user_id = msg
        .get("user")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|u| !u.is_empty())?;
    if !bot_user_id.is_empty() && user_id == bot_user_id {
        return None;
    }
    let edited = msg.get("edited")?.as_object()?;
    let edited_ts = edited
        .get("ts")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    if let Some(editor) = edited
        .get("user")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if editor != user_id {
            return None;
        }
    }
    let message_ts = msg
        .get("ts")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    let new_text = msg.get("text").and_then(Value::as_str).unwrap_or_default();
    if new_text.trim().is_empty() {
        return None;
    }
    let prev_text = event
        .get("previous_message")
        .and_then(|pm| pm.get("text"))
        .and_then(Value::as_str);
    if prev_text.is_some_and(|p| p.trim() == new_text.trim()) {
        return None;
    }
    let thread_ts = msg
        .get("thread_ts")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    Some(EditedMessageCandidate {
        user_id: user_id.to_string(),
        message_ts: message_ts.to_string(),
        thread_ts,
        edited_ts: edited_ts.to_string(),
        subtype: inner_subtype,
        text: new_text.to_string(),
    })
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(super) fn handle_socket_frame(
    state: &Path,
    paths: &Paths,
    api: &dyn SlackApi,
    bot_token: &str,
    cfg: &Config,
    bot_user_id: &str,
    team_id: &str,
    frame: SocketFrame,
    dedup: &mut EventDedup,
    active_threads: &mut ActiveThreadTracker,
    context_cache: &mut WorkspaceContextCache,
    burst_state: &mut BurstState,
    pushed_asks: &mut HashMap<String, PushedAsk>,
    pending_replies: &mut HashMap<String, PendingReply>,
    known_peer_dms: &mut HashSet<String>,
) {
    let mut pushed_skills = HashMap::new();
    handle_socket_frame_with_skills(
        state,
        paths,
        api,
        bot_token,
        cfg,
        bot_user_id,
        team_id,
        frame,
        dedup,
        active_threads,
        context_cache,
        burst_state,
        pushed_asks,
        &mut pushed_skills,
        pending_replies,
        known_peer_dms,
    );
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(super) fn handle_socket_frame_with_skills(
    state: &Path,
    paths: &Paths,
    api: &dyn SlackApi,
    bot_token: &str,
    cfg: &Config,
    bot_user_id: &str,
    team_id: &str,
    frame: SocketFrame,
    dedup: &mut EventDedup,
    active_threads: &mut ActiveThreadTracker,
    context_cache: &mut WorkspaceContextCache,
    burst_state: &mut BurstState,
    pushed_asks: &mut HashMap<String, PushedAsk>,
    pushed_skills: &mut HashMap<String, PushedSkillCard>,
    pending_replies: &mut HashMap<String, PendingReply>,
    _known_peer_dms: &mut HashSet<String>,
) {
    let mut owner_dm_cache = None;
    let mut non_owner_dm_guard = NonOwnerDmGuard::default();
    handle_socket_frame_with_dm_guard(
        state,
        paths,
        api,
        bot_token,
        cfg,
        bot_user_id,
        team_id,
        frame,
        dedup,
        active_threads,
        context_cache,
        burst_state,
        pushed_asks,
        pushed_skills,
        pending_replies,
        &mut owner_dm_cache,
        &mut non_owner_dm_guard,
        Instant::now(),
    );
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(super) fn handle_socket_frame_with_dm_guard(
    state: &Path,
    paths: &Paths,
    api: &dyn SlackApi,
    bot_token: &str,
    cfg: &Config,
    bot_user_id: &str,
    team_id: &str,
    frame: SocketFrame,
    dedup: &mut EventDedup,
    active_threads: &mut ActiveThreadTracker,
    context_cache: &mut WorkspaceContextCache,
    burst_state: &mut BurstState,
    pushed_asks: &mut HashMap<String, PushedAsk>,
    pushed_skills: &mut HashMap<String, PushedSkillCard>,
    pending_replies: &mut HashMap<String, PendingReply>,
    owner_dm_cache: &mut Option<(String, String)>,
    non_owner_dm_guard: &mut NonOwnerDmGuard,
    now: Instant,
) {
    let mut pushed_evolves = HashMap::new();
    let mut pushed_crons = HashMap::new();
    let mut latest_dm_inbound_ts = HashMap::new();
    handle_socket_frame_full(
        state,
        paths,
        api,
        bot_token,
        cfg,
        bot_user_id,
        team_id,
        frame,
        dedup,
        active_threads,
        context_cache,
        burst_state,
        pushed_asks,
        pushed_skills,
        &mut pushed_evolves,
        &mut pushed_crons,
        pending_replies,
        owner_dm_cache,
        non_owner_dm_guard,
        &mut latest_dm_inbound_ts,
        now,
    );
}

pub(super) fn handle_socket_frame_with_state(
    env: &BridgeEnv<'_>,
    st: &mut BridgeState,
    frame: SocketFrame,
    now: Instant,
) {
    handle_socket_frame_full(
        env.state,
        env.paths,
        env.api,
        env.bot_token,
        env.cfg,
        env.bot_user_id,
        env.team_id,
        frame,
        &mut st.dedup,
        &mut st.active_threads,
        &mut st.context_cache,
        &mut st.burst_state,
        &mut st.pushed_asks,
        &mut st.pushed_skills,
        &mut st.pushed_evolves,
        &mut st.pushed_crons,
        &mut st.pending_replies,
        &mut st.owner_dm_cache,
        &mut st.non_owner_dm_guard,
        &mut st.latest_dm_inbound_ts,
        now,
    );
}

#[allow(clippy::too_many_arguments)]
pub(super) fn handle_socket_frame_full(
    state: &Path,
    paths: &Paths,
    api: &dyn SlackApi,
    bot_token: &str,
    cfg: &Config,
    bot_user_id: &str,
    team_id: &str,
    frame: SocketFrame,
    dedup: &mut EventDedup,
    active_threads: &mut ActiveThreadTracker,
    context_cache: &mut WorkspaceContextCache,
    burst_state: &mut BurstState,
    pushed_asks: &mut HashMap<String, PushedAsk>,
    pushed_skills: &mut HashMap<String, PushedSkillCard>,
    pushed_evolves: &mut HashMap<String, PushedEvolveCard>,
    pushed_crons: &mut HashMap<String, PushedCronCard>,
    pending_replies: &mut HashMap<String, PendingReply>,
    owner_dm_cache: &mut Option<(String, String)>,
    non_owner_dm_guard: &mut NonOwnerDmGuard,
    latest_dm_inbound_ts: &mut HashMap<String, String>,
    now: Instant,
) {
    // Bounded TTL `envelope_id` deduplication across BOTH `EventsApi` and `Interactive`
    // frames so Slack retries never double-execute messages, button clicks, or approvals.
    if let Some(env_id) = frame.envelope_id() {
        if !dedup.check_and_insert_envelope(env_id, now) {
            log_daemon(
                paths,
                &format!("dropped duplicate Socket Mode envelope {env_id}"),
            );
            return;
        }
    }
    match frame {
        SocketFrame::EventsApi { payload, .. } => {
            let Some(event) = payload.get("event") else {
                return;
            };
            let ev_type = event
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let is_ext_shared = payload
                .get("is_ext_shared_channel")
                .and_then(Value::as_bool)
                .unwrap_or(false);

            if ev_type == "member_joined_channel" {
                handle_bot_joined_channel(
                    state,
                    paths,
                    api,
                    bot_token,
                    cfg,
                    bot_user_id,
                    event,
                    is_ext_shared,
                    now,
                    context_cache,
                );
                return;
            }

            if ev_type == "member_left_channel" {
                handle_member_left_channel_event(
                    state,
                    paths,
                    cfg,
                    bot_user_id,
                    event,
                    is_ext_shared,
                    context_cache,
                );
                return;
            }

            if ev_type == "app_home_opened" {
                let tab = event.get("tab").and_then(Value::as_str);
                if tab.is_none() || tab == Some("home") {
                    if let Some(uid) = event
                        .get("user")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        publish_app_home_for_user(state, paths, api, bot_token, cfg, uid);
                    }
                }
                return;
            }

            if ev_type == "assistant_thread_started" {
                if let Some(at) = event.get("assistant_thread") {
                    let user_id = at
                        .get("user_id")
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    let ch = at
                        .get("channel_id")
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    let ts = at
                        .get("thread_ts")
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    let is_owner = cfg
                        .slack
                        .owner_user_id
                        .as_deref()
                        .map(str::trim)
                        .is_some_and(|owner| !owner.is_empty() && owner == user_id);
                    if is_owner && ch.starts_with('D') {
                        record_owner_dm_thread(paths, ch, ts);
                        let zh = crate::i18n::lang() == crate::i18n::Lang::Zh;
                        let title = if zh { "快捷指令" } else { "Quick commands" };
                        let prompts = owner_suggested_prompts(zh);
                        // Per Slack `agent_view` spec: omit `thread_ts` (`None`) so prompts pin
                        // cleanly at the top of the Messages tab instead of silently failing.
                        if let Err(e) = api.assistant_threads_set_suggested_prompts(
                            bot_token,
                            ch,
                            None,
                            Some(title),
                            &prompts,
                        ) {
                            log_daemon(
                                paths,
                                &format!("assistant.threads.setSuggestedPrompts ignored: {e}"),
                            );
                        }
                    }
                }
                return;
            }

            if ev_type == "agent_session_stopped" {
                handle_agent_session_stopped(
                    state,
                    paths,
                    api,
                    bot_token,
                    cfg,
                    event,
                    is_ext_shared,
                    now,
                    active_threads,
                    burst_state,
                    pending_replies,
                );
                return;
            }

            if ev_type == "reaction_added" {
                let effective_team = (!team_id.is_empty())
                    .then_some(team_id)
                    .or_else(|| payload.get("team_id").and_then(Value::as_str))
                    .filter(|t| !t.is_empty())
                    .unwrap_or("T0000000000");
                handle_reaction_added_event_with_approvals(
                    state,
                    paths,
                    api,
                    bot_token,
                    cfg,
                    bot_user_id,
                    effective_team,
                    event,
                    is_ext_shared,
                    now,
                    dedup,
                    context_cache,
                    pushed_asks,
                    pushed_skills,
                    pushed_evolves,
                    pushed_crons,
                    pending_replies,
                );
                return;
            }

            if !matches!(ev_type, "message" | "app_mention") {
                return;
            }
            let channel_id = event
                .get("channel")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            let subtype = event
                .get("subtype")
                .and_then(Value::as_str)
                .map(str::to_string);

            // Channel topic / purpose change notifications refresh `channels/<cid>.md`
            // without ever forwarding as a chat prompt to Moss.
            if ev_type == "message"
                && matches!(
                    subtype.as_deref(),
                    Some("channel_topic" | "channel_purpose" | "group_topic" | "group_purpose")
                )
            {
                if !is_ext_shared && is_valid_slack_home_channel_id(&channel_id) {
                    let brain = moss_core::brain::Brain::open(&moss::home_dir(state)).ok();
                    context_cache.handle_channel_metadata_change(
                        api,
                        bot_token,
                        brain.as_ref(),
                        &channel_id,
                        subtype.as_deref(),
                        event.get("topic").and_then(Value::as_str),
                        event.get("purpose").and_then(Value::as_str),
                        now,
                    );
                }
                return;
            }

            // Bot join notification delivered via `message.channels` / `message.groups`.
            if ev_type == "message"
                && matches!(subtype.as_deref(), Some("channel_join" | "group_join"))
            {
                handle_bot_joined_channel(
                    state,
                    paths,
                    api,
                    bot_token,
                    cfg,
                    bot_user_id,
                    event,
                    is_ext_shared,
                    now,
                    context_cache,
                );
                return;
            }

            // Bot/member leave notification delivered via `message.channels` / `message.groups`.
            if ev_type == "message"
                && matches!(subtype.as_deref(), Some("channel_leave" | "group_leave"))
            {
                handle_member_left_channel_event(
                    state,
                    paths,
                    cfg,
                    bot_user_id,
                    event,
                    is_ext_shared,
                    context_cache,
                );
                return;
            }

            let channel_kind = ChannelKind::from_event(
                event.get("channel_type").and_then(Value::as_str),
                &channel_id,
            );

            // Handle edited Slack messages (`subtype == "message_changed"`):
            // 1. Reject unfurls / bot edits / no-op saves fail-closed via `extract_edited_message_event`.
            // 2. If the edited message is still waiting in `BurstBuffer`, replace its text in place.
            // 3. Otherwise, ONLY re-trigger if it is among the 5 most recent stopped messages within 3m.
            let (inbound, ts, dedup_ts, is_edited_rerun) =
                if ev_type == "message" && subtype.as_deref() == Some("message_changed") {
                    if channel_id.is_empty() || is_ext_shared {
                        return;
                    }
                    let Some(edited) = extract_edited_message_event(event, bot_user_id) else {
                        return;
                    };
                    let stripped_edit = policy::strip_bot_mention(&edited.text, bot_user_id);
                    let clean_edit = sanitize_slack_inbound_text(&stripped_edit);
                    if !clean_edit.is_empty()
                        && burst_state.buffer.replace_item_text(
                            &channel_id,
                            &edited.user_id,
                            &edited.message_ts,
                            clean_edit,
                        )
                    {
                        return;
                    }
                    if !burst_state.stopped_edits.take_if_eligible(
                        &channel_id,
                        &edited.message_ts,
                        &edited.user_id,
                        now,
                    ) {
                        return;
                    }
                    let edited_dedup = format!("edit:{}:{}", edited.message_ts, edited.edited_ts);
                    let edited_ts_orig = edited.message_ts.clone();
                    let edited_inbound = InboundMessage {
                        channel_id: channel_id.clone(),
                        channel_kind,
                        user_id: Some(edited.user_id),
                        bot_id: None,
                        subtype: edited.subtype,
                        ts: edited.message_ts,
                        thread_ts: edited.thread_ts,
                        text: edited.text,
                        is_ext_shared_channel: is_ext_shared,
                        // Stopped channel messages already passed mention/thread gating before being
                        // stopped; keep `is_app_mention = true` in channels so RBAC (`bot_is_member &&
                        // owner_in_channel` + 3 roles) still runs fail-closed without requiring a fresh `@`.
                        is_app_mention: matches!(
                            channel_kind,
                            ChannelKind::Channel | ChannelKind::Group
                        ),
                    };
                    (edited_inbound, edited_ts_orig, edited_dedup, true)
                } else {
                    let ts = event
                        .get("ts")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                    if channel_id.is_empty() || ts.is_empty() {
                        return;
                    }
                    let inbound = InboundMessage {
                        channel_id: channel_id.clone(),
                        channel_kind,
                        user_id: event
                            .get("user")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                        bot_id: event
                            .get("bot_id")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                        subtype,
                        ts: ts.clone(),
                        thread_ts: event
                            .get("thread_ts")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                        text: event
                            .get("text")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string(),
                        is_ext_shared_channel: is_ext_shared,
                        is_app_mention: ev_type == "app_mention",
                    };
                    (inbound, ts.clone(), ts, false)
                };

            let owner_uid_opt = cfg
                .slack
                .owner_user_id
                .as_deref()
                .map(str::trim)
                .filter(|id| is_valid_slack_user_id(id));
            let in_active_thread = inbound.thread_ts.as_deref().is_some_and(|root_ts| {
                active_threads.is_active(&channel_id, root_ts, now)
                    || (owner_uid_opt.is_some()
                        && inbound.user_id.as_deref() == owner_uid_opt
                        && has_pending_approval_in_thread(
                            state,
                            &channel_id,
                            root_ts,
                            pushed_asks,
                            pushed_skills,
                            pushed_evolves,
                            pushed_crons,
                        ))
            });

            // Check authorization & mention/active-thread gating BEFORE deduplicating so an
            // ignored non-mention `message.channels` event never poisons the paired `app_mention`.
            let (from_owner, speaker_role): (bool, Option<policy::ChannelSpeakerRole>) =
                match inbound.channel_kind {
                    ChannelKind::Dm => match policy::authorize_message_in_context(
                        &cfg.slack,
                        bot_user_id,
                        cfg.moss.mode,
                        &inbound,
                        in_active_thread,
                    ) {
                        AuthDecision::Allow { from_owner } => (from_owner, None),
                        AuthDecision::Deny(DenyReason::NonOwnerDmBlocked) => {
                            moss_core::debug::DebugEvent::builder(
                                moss_core::debug::DebugLevel::Warn,
                                "slack",
                                "inbound_denied",
                            )
                            .decision("skip")
                            .reason("non_owner_dm_blocked")
                            .emit();
                            handle_non_owner_dm_blocked(
                                state,
                                paths,
                                api,
                                bot_token,
                                cfg,
                                &inbound,
                                now,
                                dedup,
                                owner_dm_cache,
                                non_owner_dm_guard,
                            );
                            return;
                        }
                        AuthDecision::Deny(reason) => {
                            if moss_core::debug::should_record(
                                moss_core::debug::DebugLevel::Debug,
                                "slack",
                            ) {
                                moss_core::debug::DebugEvent::builder(
                                    moss_core::debug::DebugLevel::Debug,
                                    "slack",
                                    "inbound_ignored",
                                )
                                .decision("skip")
                                .reason(format!("{reason:?}"))
                                .emit();
                            }
                            return;
                        }
                    },
                    ChannelKind::Channel | ChannelKind::Group => {
                        let moss_home = moss::home_dir(state);
                        let mut ch_meta = moss_core::brain::channels::get_channel_meta(
                            &moss_home,
                            &channel_id,
                            &moss_core::brain::CallerScope::OwnerPrivate,
                        )
                        .ok()
                        .flatten();
                        // Lazily hydrate channel info / member roster if missing on disk so
                        // freshly-joined channels enforce Owner presence without waiting for sync.
                        if ch_meta
                            .as_ref()
                            .is_none_or(|m| m.is_member.is_none() || m.member_ids.is_empty())
                        {
                            let brain = moss_core::brain::Brain::open(&moss_home).ok();
                            if ch_meta.is_none() {
                                ch_meta = context_cache.get_or_refresh_channel(
                                    api,
                                    bot_token,
                                    brain.as_ref(),
                                    &channel_id,
                                    now,
                                );
                            }
                            if let Some(ref mut meta) = ch_meta {
                                if meta.member_ids.is_empty() && meta.is_member != Some(false) {
                                    let fetched = context::fetch_channel_members_bounded(
                                        api,
                                        bot_token,
                                        &channel_id,
                                        context::DEFAULT_CHANNEL_MEMBERS_MAX_PAGES,
                                    );
                                    if !fetched.is_empty() {
                                        meta.member_ids = fetched;
                                        let _ =
                                            upsert_channel_meta_if_changed_direct(&moss_home, meta);
                                    }
                                }
                            }
                        }
                        let owner_uid = cfg
                            .slack
                            .owner_user_id
                            .as_deref()
                            .map(str::trim)
                            .filter(|id| is_valid_slack_user_id(id));
                        let bot_is_member =
                            ch_meta.as_ref().and_then(|m| m.is_member).unwrap_or(false);
                        let owner_in_channel = owner_uid.is_some_and(|owner| {
                            ch_meta
                                .as_ref()
                                .is_some_and(|m| m.member_ids.iter().any(|u| u == owner))
                        });
                        let role_members = ch_meta
                            .as_ref()
                            .map(|m| m.role_members.as_slice())
                            .unwrap_or(&[]);
                        let role_reviewers = ch_meta
                            .as_ref()
                            .map(|m| m.role_reviewers.as_slice())
                            .unwrap_or(&[]);
                        match policy::authorize_channel_message_with_rbac(
                            &cfg.slack,
                            bot_user_id,
                            &inbound,
                            in_active_thread,
                            bot_is_member,
                            owner_in_channel,
                            role_members,
                            role_reviewers,
                        ) {
                            Ok(role) => (role == policy::ChannelSpeakerRole::Owner, Some(role)),
                            Err(reason) => {
                                if moss_core::debug::should_record(
                                    moss_core::debug::DebugLevel::Debug,
                                    "slack",
                                ) {
                                    moss_core::debug::DebugEvent::builder(
                                        moss_core::debug::DebugLevel::Debug,
                                        "slack",
                                        "inbound_channel_ignored",
                                    )
                                    .decision("skip")
                                    .reason(format!("{reason:?}"))
                                    .emit();
                                }
                                return;
                            }
                        }
                    }
                    ChannelKind::Mpim | ChannelKind::Unknown => return,
                };
            if !dedup.check_and_insert(&channel_id, &dedup_ts, now) {
                return;
            }

            let is_owner_top_level_dm = inbound.channel_kind == ChannelKind::Dm
                && from_owner
                && inbound
                    .thread_ts
                    .as_deref()
                    .map(str::trim)
                    .is_none_or(|t| t.is_empty() || t == ts.as_str());

            let content_event = if is_edited_rerun {
                event.get("message").unwrap_or(event)
            } else {
                event
            };
            let stripped = policy::strip_bot_mention(&inbound.text, bot_user_id);
            let mut clean_text = sanitize_slack_inbound_text(&stripped);
            if let Some(forwarded) = files::extract_forwarded_attachment_text(content_event) {
                let clean_fwd = sanitize_slack_inbound_text(&forwarded);
                if !clean_fwd.is_empty() {
                    if clean_text.is_empty() {
                        clean_text = clean_fwd;
                    } else {
                        clean_text.push('\n');
                        clean_text.push_str(&clean_fwd);
                    }
                }
            }
            let inbound_files = files::extract_inbound_files(content_event);
            if clean_text.is_empty() && inbound_files.is_empty() {
                return;
            }
            let reply_thread = inbound.thread_ts.clone().unwrap_or_else(|| ts.clone());

            // Handle thread control commands (`!stop`, `!approve [id]`, `!deny [id]`)
            // before forwarding into Moss or applying Host command gating.
            if let Some(cmd) = ThreadCommand::parse(&clean_text) {
                // Keep Owner's active DM thread fresh for in-thread commands other than `!stop`,
                // while never letting top-level `!stop` or raw commands clobber the active thread.
                if inbound.channel_kind == ChannelKind::Dm
                    && from_owner
                    && !matches!(cmd, ThreadCommand::Stop)
                    && inbound
                        .thread_ts
                        .as_deref()
                        .is_some_and(|s| !s.trim().is_empty())
                {
                    record_owner_dm_thread(paths, &inbound.channel_id, &reply_thread);
                }
                handle_thread_command(
                    state,
                    paths,
                    api,
                    bot_token,
                    cfg,
                    &inbound,
                    &reply_thread,
                    cmd,
                    now,
                    active_threads,
                    burst_state,
                    pushed_asks,
                    pending_replies,
                );
                return;
            }

            // Handle `%`-prefixed (and full-width `％`) Moss commands before Host kill-switch
            // or burst buffering: fast-path Daemon commands reply in <200ms, orchestration
            // commands dispatch immediately with Plane B DM-redirect privacy guard.
            if let Some(pcmd) = PercentCommand::parse(&clean_text) {
                if is_owner_top_level_dm {
                    record_latest_dm_inbound_ts(latest_dm_inbound_ts, &channel_id, &ts);
                }
                if inbound.channel_kind == ChannelKind::Dm
                    && from_owner
                    && !matches!(pcmd, PercentCommand::Stop)
                    && inbound
                        .thread_ts
                        .as_deref()
                        .is_some_and(|s| !s.trim().is_empty())
                {
                    record_owner_dm_thread(paths, &inbound.channel_id, &reply_thread);
                }
                handle_percent_command(
                    state,
                    paths,
                    api,
                    bot_token,
                    cfg,
                    team_id,
                    &inbound,
                    &reply_thread,
                    from_owner,
                    pcmd,
                    now,
                    active_threads,
                    burst_state,
                    pushed_asks,
                    pending_replies,
                    owner_dm_cache,
                );
                return;
            }

            // Conversational Owner natural-language approval (`"好"`, `"行"`, `"取消"`, `"算了"`, etc.):
            // resolves an unambiguous pending confirmation in-thread or in Owner DM without
            // forwarding the bare confirmation word as a redundant chat turn to Moss.
            if from_owner && !inbound.is_ext_shared_channel && inbound_files.is_empty() {
                if let Some(intent) = classify_text_approval_intent(&clean_text) {
                    let sender_id = inbound.user_id.as_deref().unwrap_or_default();
                    let in_thread_ts = inbound
                        .thread_ts
                        .as_deref()
                        .map(str::trim)
                        .filter(|t| !t.is_empty() && *t != ts.as_str());
                    if resolve_pending_approval_by_text(
                        state,
                        paths,
                        api,
                        bot_token,
                        cfg,
                        &channel_id,
                        inbound.channel_kind,
                        in_thread_ts,
                        sender_id,
                        intent,
                        now_ms(),
                        pushed_asks,
                        pushed_skills,
                        pushed_evolves,
                        pushed_crons,
                    ) {
                        if is_owner_top_level_dm {
                            record_latest_dm_inbound_ts(latest_dm_inbound_ts, &channel_id, &ts);
                        }
                        return;
                    }
                }
            }

            // Enforce Host-mode remote command kill-switch before forwarding into OwnerMain.
            // Sandboxed Plane B `ChannelWorker` turns (channels & non-Owner allowed DMs) cannot
            // execute `moss act` host commands and remain governed by per-channel 3-role RBAC.
            let target_plane =
                routing::classify_plane(inbound.channel_kind, from_owner, &channel_id);
            if cfg.moss.mode == MossMode::Host && matches!(target_plane, ExecutionPlane::OwnerMain)
            {
                let sender_id = inbound.user_id.as_deref().unwrap_or_default();
                if !policy::can_run_host_command(&cfg.slack, cfg.moss.mode, sender_id) {
                    let refusal = if !cfg.slack.allow_host_commands {
                        tr!(
                            "Remote control from Slack is currently turned off. You can enable it anytime in Settings › Slack on your Mac.",
                            "现在关闭了通过 Slack 远程执行本机操作，想开的话去本机设置 › Slack 里打开远程控制开关就行。"
                        )
                    } else {
                        tr!(
                            "Remote commands from Slack are only available to the workspace owner.",
                            "这类远程操作只对绑定的本人开放。"
                        )
                    };
                    let req = PostMessageRequest {
                        channel: channel_id,
                        text: refusal.to_string(),
                        thread_ts: Some(reply_thread),
                        blocks: None,
                    };
                    if let Err(e) = api.chat_post_message(bot_token, &req) {
                        log_daemon(
                            paths,
                            &format!("failed to post Host kill-switch reply: {e}"),
                        );
                    }
                    return;
                }
            }

            // When a Plane B channel worker is cold (not listed in `workers-status.json`),
            // clear any stale backfilled thread keys for that channel so the freshly spawned
            // worker receives `[Thread History]` on first entry.
            if matches!(
                routing::classify_plane(inbound.channel_kind, from_owner, &channel_id),
                ExecutionPlane::ChannelWorker { .. }
            ) {
                if let Some(ws) = proactive::read_workers_status(state) {
                    if !ws.workers.iter().any(|w| w.channel_id == channel_id) {
                        context_cache.clear_backfilled_threads_for_channel(&channel_id);
                    }
                }
            }

            let is_first_thread_entry = inbound
                .thread_ts
                .as_deref()
                .filter(|root| !root.is_empty() && *root != inbound.ts.as_str())
                .is_some_and(|root| {
                    !in_active_thread && !context_cache.has_backfilled_thread(&channel_id, root)
                });
            let is_top_level_channel_mention = matches!(
                inbound.channel_kind,
                ChannelKind::Channel | ChannelKind::Group
            ) && inbound.is_app_mention
                && inbound
                    .thread_ts
                    .as_deref()
                    .map(str::trim)
                    .is_none_or(|t| t.is_empty() || t == inbound.ts.as_str());

            // Record active channel/group threads so follow-up messages in the same thread
            // work without repeating `@Moss`.
            if matches!(
                inbound.channel_kind,
                ChannelKind::Channel | ChannelKind::Group
            ) {
                active_threads.mark_active(&channel_id, &reply_thread, now);
            }

            // "先响应、后建档": read from in-memory roster cache only; queue unknown speakers
            // for lazy `users.info` enrichment on the idle loop so inbound dispatch never blocks.
            let cached_speaker = inbound.user_id.as_deref().and_then(|uid| {
                context_cache.note_recent_speaker(uid);
                if let Some(u) = context_cache.get_user(uid).cloned() {
                    Some(u)
                } else {
                    context_cache.queue_lazy_user_lookup(uid);
                    None
                }
            });

            let effective_team = (!team_id.is_empty())
                .then_some(team_id)
                .or_else(|| payload.get("team_id").and_then(Value::as_str))
                .filter(|t| !t.is_empty())
                .unwrap_or("T0000000000");
            let sender_id = inbound.user_id.clone().unwrap_or_default();
            let make_chat_key = |thread: Option<String>| {
                ChatKey::new(effective_team, &channel_id, thread.clone()).unwrap_or_else(|_| {
                    ChatKey {
                        team_id: effective_team.to_string(),
                        channel_id: channel_id.clone(),
                        thread_ts: thread,
                    }
                })
            };
            let burst_chat_key = if let Some(root) = inbound
                .thread_ts
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                // If a top-level DM burst is already open starting at `root`, keep coalescing
                // immediate in-thread follow-ups into that same burst bucket.
                if inbound.channel_kind == ChannelKind::Dm {
                    let dm_none_key = BurstKey::new(make_chat_key(None), sender_id.clone());
                    if burst_state
                        .indicators
                        .get(&dm_none_key)
                        .is_some_and(|ind| ind.source_ts == root)
                    {
                        dm_none_key.chat_key
                    } else {
                        make_chat_key(Some(root.to_string()))
                    }
                } else {
                    make_chat_key(Some(root.to_string()))
                }
            } else if inbound.channel_kind == ChannelKind::Dm {
                // Top-level DM messages share a channel-level bucket (`thread_ts: None`) so rapid
                // consecutive DM messages coalesce into ONE turn with ONE `:eyes:`.
                make_chat_key(None)
            } else {
                make_chat_key(Some(reply_thread.clone()))
            };

            let burst_key = BurstKey::new(burst_chat_key, sender_id);
            let channel_kind = inbound.channel_kind;
            let buffered = BufferedInbound {
                inbound,
                from_owner,
                speaker_role,
                reply_thread: reply_thread.clone(),
                is_first_thread_entry,
                is_top_level_channel_mention,
                cached_speaker,
            };
            let outcome = burst_state.buffer.push(
                burst_key.clone(),
                BurstItem::new(ts.clone(), clean_text, buffered),
                now,
            );
            if outcome.accepted && !inbound_files.is_empty() {
                burst_state
                    .files
                    .entry(burst_key.clone())
                    .or_default()
                    .extend(inbound_files);
            }
            if outcome.opened_bucket {
                if is_owner_top_level_dm {
                    record_latest_dm_inbound_ts(latest_dm_inbound_ts, &channel_id, &ts);
                }
                let (eyes_attached, status_active) = acknowledge_inbound(
                    paths,
                    api,
                    bot_token,
                    &channel_id,
                    channel_kind,
                    &ts,
                    &reply_thread,
                );
                burst_state.indicators.insert(
                    burst_key,
                    BurstIndicator {
                        source_ts: ts,
                        eyes_attached,
                        status_active,
                    },
                );
            }
            if burst_state.window.is_zero() {
                flush_due_bursts(
                    state,
                    paths,
                    api,
                    bot_token,
                    cfg,
                    bot_user_id,
                    context_cache,
                    burst_state,
                    pending_replies,
                    now,
                );
            }
        }
        SocketFrame::Interactive { payload, .. } => {
            match blockkit::parse_skill_approval_interaction(&payload) {
                Ok(Some(skill_action)) => {
                    handle_skill_approval_interaction(
                        state,
                        paths,
                        api,
                        bot_token,
                        cfg,
                        skill_action,
                        pushed_skills,
                    );
                    return;
                }
                Ok(None) => {}
                Err(e) => {
                    log_daemon(
                        paths,
                        &format!("ignored malformed skill approval payload: {e}"),
                    );
                    return;
                }
            }

            if let Some(evolve_action) = blockkit::parse_evolve_interaction(&payload) {
                handle_evolve_interaction(
                    state,
                    paths,
                    api,
                    bot_token,
                    cfg,
                    evolve_action,
                    pushed_evolves,
                );
                return;
            }

            if let Some(cron_action) = blockkit::parse_cron_interaction(&payload) {
                handle_cron_interaction(
                    state,
                    paths,
                    api,
                    bot_token,
                    cfg,
                    cron_action,
                    pushed_crons,
                );
                return;
            }

            if let Some(step_up_action) = blockkit::parse_step_up_interaction(&payload) {
                handle_step_up_interaction(state, paths, api, bot_token, cfg, &step_up_action);
                return;
            }

            if let Some(turn_ctl) = blockkit::parse_turn_control_interaction(&payload) {
                if let Some((aborted_ch, aborted_ts, aborted_uid)) = handle_turn_control_interaction(
                    state,
                    paths,
                    api,
                    bot_token,
                    cfg,
                    &turn_ctl,
                    pending_replies,
                ) {
                    burst_state.stopped_edits.record(
                        &aborted_ch,
                        &aborted_ts,
                        Some(&aborted_uid),
                        now,
                    );
                }
                return;
            }

            if let Some(fb) = blockkit::parse_feedback_interaction(&payload) {
                handle_feedback_interaction_with_api(
                    state,
                    paths,
                    Some(api),
                    Some(bot_token),
                    cfg,
                    &fb,
                );
                return;
            }

            if let Some(fb_reason) = parse_feedback_reason_interaction(&payload) {
                handle_feedback_reason_interaction(state, paths, api, bot_token, cfg, &fb_reason);
                return;
            }

            if let Some(home_action) = app_home::parse_home_interaction(&payload) {
                handle_home_interaction(
                    state,
                    paths,
                    api,
                    bot_token,
                    cfg,
                    team_id,
                    home_action,
                    pending_replies,
                    owner_dm_cache,
                );
                return;
            }

            match blockkit::parse_reply_button_interaction(&payload) {
                Ok(Some(btn)) => {
                    handle_reply_button_interaction(
                        state,
                        paths,
                        api,
                        bot_token,
                        cfg,
                        team_id,
                        btn,
                        active_threads,
                        context_cache,
                        pending_replies,
                    );
                    return;
                }
                Ok(None) => {}
                Err(e) => {
                    log_daemon(
                        paths,
                        &format!("ignored malformed reply button payload: {e}"),
                    );
                    return;
                }
            }

            let action = match blockkit::parse_interaction(&payload) {
                Ok(a) => a,
                Err(e) => {
                    log_daemon(paths, &format!("ignored interactive payload: {e}"));
                    return;
                }
            };
            let actor = match &action {
                SlackAskAction::Permission { user_id, .. }
                | SlackAskAction::SingleButton { user_id, .. }
                | SlackAskAction::FormSubmit { user_id, .. }
                | SlackAskAction::OpenCustomModal { user_id, .. }
                | SlackAskAction::CustomReplySubmit { user_id, .. }
                | SlackAskAction::StateChangeOnly { user_id } => user_id.as_str(),
            };
            if !policy::authorize_ask_interaction(&cfg.slack, actor) {
                log_daemon(paths, "denied interactive ask action from non-owner user");
                return;
            }
            handle_ask_interaction(state, paths, api, bot_token, action, pushed_asks);
        }
        SocketFrame::Hello { .. }
        | SocketFrame::Disconnect { .. }
        | SocketFrame::Unknown { .. } => {}
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn handle_bot_joined_channel(
    state: &Path,
    paths: &Paths,
    api: &dyn SlackApi,
    bot_token: &str,
    cfg: &Config,
    bot_user_id: &str,
    event: &Value,
    is_ext_shared: bool,
    now: Instant,
    context_cache: &mut WorkspaceContextCache,
) {
    if is_ext_shared || bot_user_id.is_empty() {
        return;
    }
    let joined_user = event
        .get("user")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if joined_user != bot_user_id {
        return;
    }
    let channel_id = event
        .get("channel")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if !is_valid_slack_home_channel_id(channel_id) {
        return;
    }

    let moss_home = moss::home_dir(state);
    let brain = moss_core::brain::Brain::open(&moss_home).ok();
    let mut refreshed = context_cache
        .refresh_channel_info(api, bot_token, brain.as_ref(), channel_id, now)
        .unwrap_or_else(|| moss_core::brain::ChannelMeta {
            channel_id: channel_id.to_string(),
            name: channel_id.to_string(),
            is_private: channel_id.starts_with('G'),
            is_member: Some(true),
            ..Default::default()
        });
    refreshed.is_member = Some(true);
    let members = context::fetch_channel_members_bounded(
        api,
        bot_token,
        channel_id,
        context::DEFAULT_CHANNEL_MEMBERS_MAX_PAGES,
    );
    if !members.is_empty() {
        refreshed.member_ids = members;
    }
    let _ = upsert_channel_meta_if_changed_direct(&moss_home, &refreshed);

    let owner_in_channel = cfg
        .slack
        .owner_user_id
        .as_deref()
        .map(str::trim)
        .filter(|id| is_valid_slack_user_id(id))
        .is_some_and(|o| refreshed.member_ids.iter().any(|u| u == o));
    if !owner_in_channel {
        return;
    }

    if cfg.slack.join_intro && context_cache.should_send_join_intro(channel_id, now) {
        let intro = tr!(
            "Hey everyone — I'm Moss. Mention @Moss in a thread whenever you want a hand; follow-ups in the same thread work without mentioning me again.",
            "大家好，我是 Moss。有事在线程里 @Moss 叫我就行，同一条线程后续直接回不用再 @。"
        );
        let req = PostMessageRequest {
            channel: channel_id.to_string(),
            text: intro.to_string(),
            thread_ts: None,
            blocks: None,
        };
        if let Err(e) = api.chat_post_message(bot_token, &req) {
            log_daemon(
                paths,
                &format!("failed to post join intro in {channel_id}: {e}"),
            );
        }
    }
}

pub(super) fn handle_member_left_channel_event(
    state: &Path,
    paths: &Paths,
    cfg: &Config,
    bot_user_id: &str,
    event: &Value,
    is_ext_shared: bool,
    context_cache: &mut WorkspaceContextCache,
) {
    if is_ext_shared {
        return;
    }
    let channel_id = event
        .get("channel")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default();
    if !is_valid_slack_home_channel_id(channel_id) {
        return;
    }
    let user_id = event
        .get("user")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default();
    if user_id.is_empty() {
        return;
    }
    let is_bot = !bot_user_id.is_empty() && user_id == bot_user_id;
    let is_owner = cfg
        .slack
        .owner_user_id
        .as_deref()
        .map(str::trim)
        .is_some_and(|owner| !owner.is_empty() && owner == user_id);
    let moss_home = moss::home_dir(state);
    let brain = moss_core::brain::Brain::open(&moss_home).ok();
    context_cache.handle_member_left_channel(brain.as_ref(), channel_id, user_id, is_bot, is_owner);
    if is_bot || is_owner {
        log_daemon(
            paths,
            &format!(
                "channel {channel_id} marked inactive after {} left",
                if is_bot { "bot" } else { "owner" }
            ),
        );
    }
}

pub(super) fn record_slack_inbound_to_brain(
    state: &Path,
    inbound: &InboundMessage,
    reply_thread: &str,
    clean_text: &str,
    cached_speaker: Option<&CachedUser>,
) {
    let home = moss::home_dir(state);
    let Ok(brain) = moss_core::brain::Brain::open(&home) else {
        return;
    };
    if let Some(ref uid) = inbound.user_id {
        let (username, display_name) = if let Some(u) = cached_speaker {
            (
                u.username.clone(),
                u.display_name.clone().or_else(|| u.real_name.clone()),
            )
        } else {
            slack::read_status(state)
                .filter(|st| st.owner_user_id.as_deref() == Some(uid.as_str()))
                .map(|st| (st.owner_username, st.owner_display_name))
                .unwrap_or((None, None))
        };
        let _ = brain.upsert_contact(&moss_core::brain::ContactUpdate {
            user_id: uid.clone(),
            username,
            display_name,
            last_seen_at: Some(rfc3339(now_ms())),
            ..Default::default()
        });
    }
    let summary: String = redact_text(clean_text)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(500)
        .collect();
    if !summary.is_empty() {
        let _ = brain.append_thread(
            &inbound.channel_id,
            reply_thread,
            inbound.user_id.as_deref(),
            &summary,
        );
    }
}

/// Strip unsafe control characters (`c.is_control() && c != '\n' && c != '\t'`,
/// matching `cmd/moss.rs::say`) after normalizing `\r\n` / `\r` to `\n`.
pub(super) fn sanitize_slack_inbound_text(raw: &str) -> String {
    let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");
    normalized
        .chars()
        .filter(|&c| !c.is_control() || c == '\n' || c == '\t')
        .collect::<String>()
        .trim()
        .to_string()
}

/// Handles Slack's modern Agentic App `agent_session_stopped` event (native Stop button).
/// Strictly access-checked (rejects external shared channels; DM requires Owner; shared
/// channels require an allowlisted channel + Owner or allowlisted user) and performs an
/// out-of-band abort + `agents.sessions.setStatus("active")` cleanup.
#[allow(clippy::too_many_arguments)]
pub(super) fn handle_agent_session_stopped(
    state: &Path,
    paths: &Paths,
    api: &dyn SlackApi,
    bot_token: &str,
    cfg: &Config,
    event: &Value,
    is_ext_shared: bool,
    now: Instant,
    active_threads: &mut ActiveThreadTracker,
    burst_state: &mut BurstState,
    pending_replies: &mut HashMap<String, PendingReply>,
) {
    if is_ext_shared {
        return;
    }
    let channel_id = event
        .get("channel")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default();
    if routing::validate_channel_id(channel_id).is_err() {
        return;
    }
    let user_id = event
        .get("user")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default();
    if user_id.is_empty() {
        return;
    }
    let is_owner = cfg
        .slack
        .owner_user_id
        .as_deref()
        .map(str::trim)
        .is_some_and(|owner| !owner.is_empty() && owner == user_id);
    let is_dm = channel_id.starts_with('D');
    let authorized = if is_dm {
        is_owner
            || cfg
                .slack
                .allowed_user_ids
                .iter()
                .any(|u| u.trim() == user_id)
    } else {
        is_channel_speaker_authorized(state, cfg, channel_id, user_id)
    };
    if !authorized {
        log_daemon(
            paths,
            &format!("ignored unauthorized agent_session_stopped in {channel_id}"),
        );
        return;
    }

    let thread_ts = event
        .get("thread_ts")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty() && routing::validate_thread_ts(s).is_ok());
    let mut cancelled_bursts = Vec::new();
    if let Some(ts) = thread_ts {
        active_threads.deactivate(channel_id, ts);
        cancelled_bursts.extend(burst_state.buffer.cancel_thread(channel_id, ts));
    }
    if is_dm && thread_ts.is_none() {
        let dm_none_roots: Vec<String> = burst_state
            .indicators
            .iter()
            .filter(|(k, _)| k.chat_key.channel_id == channel_id && k.chat_key.thread_ts.is_none())
            .map(|(_, ind)| ind.source_ts.clone())
            .collect();
        for root in dm_none_roots {
            cancelled_bursts.extend(burst_state.buffer.cancel_thread(channel_id, &root));
        }
    }
    for cancelled in cancelled_bursts {
        for item_ts in &cancelled.item_timestamps {
            burst_state.stopped_edits.record(
                &cancelled.meta.inbound.channel_id,
                item_ts,
                Some(&cancelled.key.user_id),
                now,
            );
        }
        burst_state.files.remove(&cancelled.key);
        if let Some(ind) = burst_state.indicators.remove(&cancelled.key) {
            clear_reply_indicators(
                paths,
                api,
                bot_token,
                &cancelled.meta.inbound.channel_id,
                &cancelled.meta.reply_thread,
                Some(&ind.source_ts),
                ind.eyes_attached,
                ind.status_active,
            );
        }
    }

    let cancelled_ids: Vec<String> = pending_replies
        .iter()
        .filter(|(_, p)| {
            p.channel == channel_id
                && match thread_ts {
                    Some(ts) => p.thread_ts == ts,
                    None => is_dm && p.top_level_dm,
                }
        })
        .map(|(id, _)| id.clone())
        .collect();

    let mut in_flight_by_home: HashMap<PathBuf, Vec<String>> = HashMap::new();
    for id in cancelled_ids {
        if let Some(target) = pending_replies.remove(&id) {
            let stopped_msg_ts = target
                .source_ts
                .as_deref()
                .unwrap_or(target.thread_ts.as_str());
            burst_state
                .stopped_edits
                .record(&target.channel, stopped_msg_ts, Some(user_id), now);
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
            if let Some(ref ts) = target.sla.progress_msg_ts {
                let _ = api.chat_delete(bot_token, &target.channel, ts);
            }
            let mut removed_from_inbox = false;
            for (path, msg) in inbox::waiting(&target.worker_home) {
                if msg.as_ref().is_some_and(|m| m.id == id) {
                    let _ = inbox::take(&target.worker_home, &path);
                    removed_from_inbox = true;
                }
            }
            if !removed_from_inbox {
                in_flight_by_home
                    .entry(target.worker_home)
                    .or_default()
                    .push(id);
            }
        }
    }
    for (worker_home, mut ids) in in_flight_by_home {
        ids.sort();
        let active_id = progress::read(&worker_home).map(|p| p.active_msg_id);
        let abort_id = active_id
            .filter(|aid| ids.iter().any(|id| id == aid))
            .or_else(|| ids.pop());
        if let Some(id) = abort_id {
            progress::clear_active_target(&worker_home, Some(&id));
            progress::clear_turn_plan(&worker_home, Some(&id));
            let _ = progress::write_abort(
                &worker_home,
                &progress::TurnAbort {
                    schema: progress::PROGRESS_SCHEMA,
                    msg_id: id,
                    requested_at_ms: now_ms(),
                    reason: "agent_session_stopped".into(),
                },
            );
        }
    }
    persist_pending_replies(state, pending_replies);
    let _ = api.agents_sessions_set_status(bot_token, channel_id, thread_ts, "active");
}

#[allow(clippy::too_many_arguments)]
pub(super) fn handle_thread_command(
    state: &Path,
    paths: &Paths,
    api: &dyn SlackApi,
    bot_token: &str,
    cfg: &Config,
    inbound: &InboundMessage,
    reply_thread: &str,
    cmd: ThreadCommand,
    now: Instant,
    active_threads: &mut ActiveThreadTracker,
    burst_state: &mut BurstState,
    pushed_asks: &mut HashMap<String, PushedAsk>,
    pending_replies: &mut HashMap<String, PendingReply>,
) {
    let is_top_level_dm = inbound.channel_kind == ChannelKind::Dm
        && inbound
            .thread_ts
            .as_deref()
            .is_none_or(|s| s.trim().is_empty());
    let post_reply_thread =
        (!is_top_level_dm && !reply_thread.trim().is_empty()).then(|| reply_thread.to_string());
    let post_reply = |text: &str| {
        let req = PostMessageRequest {
            channel: inbound.channel_id.clone(),
            text: text.to_string(),
            thread_ts: post_reply_thread.clone(),
            blocks: None,
        };
        if let Err(e) = api.chat_post_message(bot_token, &req) {
            log_daemon(paths, &format!("failed to post thread command reply: {e}"));
        }
    };

    match cmd {
        ThreadCommand::Stop => {
            active_threads.deactivate(&inbound.channel_id, reply_thread);
            let is_top_level_dm_stop = inbound.channel_kind == ChannelKind::Dm
                && inbound
                    .thread_ts
                    .as_deref()
                    .is_none_or(|s| s.trim().is_empty());
            // Cancel any buffered burst items in this thread (and channel-level `thread_ts: None`
            // DM buckets when cancelling a top-level DM burst) and clear their indicators immediately.
            let mut cancelled_bursts = burst_state
                .buffer
                .cancel_thread(&inbound.channel_id, reply_thread);
            if is_top_level_dm_stop {
                let dm_none_roots: Vec<String> = burst_state
                    .indicators
                    .iter()
                    .filter(|(k, _)| {
                        k.chat_key.channel_id == inbound.channel_id
                            && k.chat_key.thread_ts.is_none()
                    })
                    .map(|(_, ind)| ind.source_ts.clone())
                    .collect();
                for root in dm_none_roots {
                    cancelled_bursts
                        .extend(burst_state.buffer.cancel_thread(&inbound.channel_id, &root));
                }
            }
            for cancelled in cancelled_bursts {
                for item_ts in &cancelled.item_timestamps {
                    burst_state.stopped_edits.record(
                        &cancelled.meta.inbound.channel_id,
                        item_ts,
                        Some(&cancelled.key.user_id),
                        now,
                    );
                }
                burst_state.files.remove(&cancelled.key);
                if let Some(ind) = burst_state.indicators.remove(&cancelled.key) {
                    clear_reply_indicators(
                        paths,
                        api,
                        bot_token,
                        &cancelled.meta.inbound.channel_id,
                        &cancelled.meta.reply_thread,
                        Some(&ind.source_ts),
                        ind.eyes_attached,
                        ind.status_active,
                    );
                }
            }
            let cancelled_ids: Vec<String> = pending_replies
                .iter()
                .filter(|(_, p)| {
                    p.channel == inbound.channel_id
                        && (p.thread_ts == reply_thread || (is_top_level_dm_stop && p.top_level_dm))
                })
                .map(|(id, _)| id.clone())
                .collect();
            let mut in_flight_by_home: HashMap<PathBuf, Vec<String>> = HashMap::new();
            for id in cancelled_ids {
                if let Some(target) = pending_replies.remove(&id) {
                    let stopped_msg_ts = target
                        .source_ts
                        .as_deref()
                        .unwrap_or(target.thread_ts.as_str());
                    burst_state.stopped_edits.record(
                        &target.channel,
                        stopped_msg_ts,
                        inbound.user_id.as_deref(),
                        now,
                    );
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
                    if let Some(ref ts) = target.sla.progress_msg_ts {
                        let _ = api.chat_delete(bot_token, &target.channel, ts);
                    }
                    // First remove any matching queued message from `inbox/` so queued
                    // siblings never overwrite an active in-flight turn's `turn-abort.json`.
                    let mut removed_from_inbox = false;
                    for (path, msg) in inbox::waiting(&target.worker_home) {
                        if msg.as_ref().is_some_and(|m| m.id == id) {
                            let _ = inbox::take(&target.worker_home, &path);
                            removed_from_inbox = true;
                        }
                    }
                    if !removed_from_inbox {
                        in_flight_by_home
                            .entry(target.worker_home)
                            .or_default()
                            .push(id);
                    }
                }
            }
            for (worker_home, mut ids) in in_flight_by_home {
                ids.sort();
                let active_id = progress::read(&worker_home).map(|p| p.active_msg_id);
                let abort_id = active_id
                    .filter(|aid| ids.iter().any(|id| id == aid))
                    .or_else(|| ids.pop());
                if let Some(id) = abort_id {
                    progress::clear_active_target(&worker_home, Some(&id));
                    let _ = progress::write_abort(
                        &worker_home,
                        &progress::TurnAbort {
                            schema: progress::PROGRESS_SCHEMA,
                            msg_id: id,
                            requested_at_ms: now_ms(),
                            reason: "thread_stop".into(),
                        },
                    );
                }
            }
            persist_pending_replies(state, pending_replies);
            let stop_reply = if inbound.channel_kind == ChannelKind::Dm {
                tr!(
                    "Stopped that — let me know whenever you need anything else.",
                    "好，先停掉了，有别的直接说。"
                )
            } else {
                tr!(
                    "Stopped following this thread — @mention me anytime you need me.",
                    "好，先停掉不跟这条了，有需要再 @我。"
                )
            };
            post_reply(stop_reply);
        }
        ThreadCommand::Approve { ref ask_id } | ThreadCommand::Deny { ref ask_id } => {
            let allow = matches!(cmd, ThreadCommand::Approve { .. });
            let sender_id = inbound.user_id.as_deref().unwrap_or_default();
            if !policy::authorize_ask_interaction(&cfg.slack, sender_id) {
                log_daemon(paths, "denied thread ask command from non-owner user");
                post_reply(tr!(
                    "Only the owner can approve or cancel pending requests.",
                    "只有本人可以确认或取消这类请求。"
                ));
                return;
            }

            let ask_store = ask::Store::new(state);
            let now = now_ms();
            let pending_step_ups = StepUpStore::list_pending(state, now).unwrap_or_default();

            // When `!approve <id>` / `!deny <id>` targets a Step-Up request (exact ID or unique
            // prefix) and no open `ask` matches that ID, resolve the Step-Up request directly.
            if let Some(id) = ask_id.as_deref() {
                let open_ask = ask_store.get(id).filter(|a| ask_store.is_open(a, now));
                if open_ask.is_none() {
                    match match_pending_step_up(
                        &pending_step_ups,
                        Some(id),
                        &inbound.channel_id,
                        reply_thread,
                    ) {
                        StepUpMatch::Found(req_id) => {
                            resolve_step_up_thread_command(
                                state,
                                paths,
                                api,
                                bot_token,
                                cfg,
                                sender_id,
                                &req_id,
                                allow,
                                now,
                                &post_reply,
                            );
                            return;
                        }
                        StepUpMatch::Ambiguous(ids) => {
                            let count = ids.len();
                            let short_list = format_short_id_list(&ids);
                            post_reply(&tr!(
                                format!(
                                    "Multiple ({count}) pending step-up requests match `{id}` ({short_list}); please pass the full request ID."
                                ),
                                format!(
                                    "有 {count} 条待确认敏感操作匹配 `{id}`（{short_list}），请提供完整请求 ID。"
                                )
                            ));
                            return;
                        }
                        StepUpMatch::None => {
                            if let Ok(Some(existing)) = StepUpStore::load_request(state, id) {
                                if existing.status != StepUpStatus::Pending
                                    || existing.is_expired(now)
                                {
                                    let (approved, actor_label) =
                                        step_up_terminal_receipt_meta(&existing);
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
                                    post_reply(tr!(
                                        "That confirmation has already expired or been handled.",
                                        "这条确认已经过期或处理过了。"
                                    ));
                                    return;
                                }
                            }
                        }
                    }
                }
            }

            // When `!approve` / `!deny` is sent without an ID, inspect ALL open Step-Up
            // cards and open pushed Ask cards in this `(channel, reply_thread)`.
            // Never guess when multiple approval cards share the same thread (e.g. Owner's
            // active Assistant DM thread).
            let mut matched_pushed_ask: Option<ask::Ask> = None;
            if ask_id.is_none() {
                let mut in_thread_perm_asks: Vec<ask::Ask> = pushed_asks
                    .iter()
                    .filter(|(_, p)| {
                        p.channel == inbound.channel_id
                            && p.thread_ts.as_deref().unwrap_or(p.ts.as_str()) == reply_thread
                    })
                    .filter_map(|(id, _)| ask_store.get(id))
                    .filter(|a| ask_store.is_open(a, now) && a.kind == ask::Kind::Permission)
                    .collect();
                in_thread_perm_asks.sort_by(|a, b| a.id.cmp(&b.id));

                let step_up_match = match_pending_step_up(
                    &pending_step_ups,
                    None,
                    &inbound.channel_id,
                    reply_thread,
                );
                let in_thread_step_ups: Vec<String> = match &step_up_match {
                    StepUpMatch::Found(id) => vec![id.clone()],
                    StepUpMatch::Ambiguous(ids) => ids.clone(),
                    StepUpMatch::None => Vec::new(),
                };

                let total_in_thread = in_thread_perm_asks.len() + in_thread_step_ups.len();
                if total_in_thread > 1 {
                    let mut all_ids: Vec<String> = in_thread_step_ups;
                    all_ids.extend(in_thread_perm_asks.iter().map(|a| a.id.clone()));
                    let short_list = format_short_id_list(&all_ids);
                    post_reply(&tr!(
                        format!(
                            "There are {total_in_thread} open approval requests in this thread ({short_list}); specify `!approve <id>` or `!deny <id>`."
                        ),
                        format!(
                            "当前线程有 {total_in_thread} 条待确认请求（{short_list}），请使用 `!approve <id>` 或 `!deny <id>` 指定请求。"
                        )
                    ));
                    return;
                }

                if let [req_id] = in_thread_step_ups.as_slice() {
                    resolve_step_up_thread_command(
                        state,
                        paths,
                        api,
                        bot_token,
                        cfg,
                        sender_id,
                        req_id,
                        allow,
                        now,
                        &post_reply,
                    );
                    return;
                }

                if let Some(only_ask) = in_thread_perm_asks.into_iter().next() {
                    matched_pushed_ask = Some(only_ask);
                } else {
                    // Preserve the helpful error when replying `!approve` directly on a
                    // multiple-choice Question card with no other open approval in thread.
                    matched_pushed_ask = pushed_asks
                        .iter()
                        .filter(|(_, p)| {
                            p.channel == inbound.channel_id
                                && p.thread_ts.as_deref().unwrap_or(p.ts.as_str()) == reply_thread
                        })
                        .filter_map(|(id, _)| ask_store.get(id))
                        .find(|a| ask_store.is_open(a, now));
                }
            }

            let target_ask = match ask_id.as_deref() {
                Some(id) => ask_store.get(id).filter(|a| ask_store.is_open(a, now)),
                None => match matched_pushed_ask {
                    Some(a) => Some(a),
                    None => {
                        let mut open_perms: Vec<ask::Ask> = ask_store
                            .open(now)
                            .into_iter()
                            .filter(|a| a.kind == ask::Kind::Permission)
                            .collect();
                        if open_perms.len() > 1 {
                            open_perms.sort_by(|a, b| a.id.cmp(&b.id));
                            let ids: Vec<String> =
                                open_perms.iter().map(|a| a.id.clone()).collect();
                            let short_list = format_short_id_list(&ids);
                            post_reply(&tr!(
                                format!(
                                    "There are {} open permission requests ({short_list}); specify `!approve <id>` or `!deny <id>`.",
                                    open_perms.len()
                                ),
                                format!(
                                    "当前有 {} 条待确认权限请求（{short_list}），请使用 `!approve <id>` 或 `!deny <id>` 指定请求。",
                                    open_perms.len()
                                )
                            ));
                            return;
                        }
                        open_perms.into_iter().next()
                    }
                },
            };

            let Some(ask_obj) = target_ask else {
                // Bare `!approve` / `!deny` never falls back across threads to unrelated Step-Up
                // requests: in-thread Step-Up cards were already matched above.
                post_reply(tr!(
                    "No pending confirmation found right now.",
                    "眼下没有待处理的确认项。"
                ));
                return;
            };
            if ask_obj.kind != ask::Kind::Permission {
                post_reply(tr!(
                    "That one is a multiple-choice question — just reply with your pick.",
                    "这是一道选择题，直接回复你的选择就行。"
                ));
                return;
            }

            let zh = crate::i18n::lang() == crate::i18n::Lang::Zh;
            let action = SlackAskAction::Permission {
                user_id: sender_id.to_string(),
                ask_id: ask_obj.id.clone(),
                allow,
                channel_id: inbound.channel_id.clone(),
                message_ts: reply_thread.to_string(),
            };
            let (answer, summary, resolved_status) =
                match blockkit::build_ask_answer_lang(&ask_obj, &action, zh) {
                    Ok(v) => v,
                    Err(e) => {
                        log_daemon(
                            paths,
                            &format!("failed to build thread ask answer for {}: {e}", ask_obj.id),
                        );
                        return;
                    }
                };

            match ask_store.answer(&ask_obj.id, &answer) {
                Ok(()) => {
                    let pending = PendingAskConfirm {
                        summary,
                        intended_status: resolved_status,
                        reply_target: Some((
                            inbound.channel_id.clone(),
                            post_reply_thread.clone(),
                            allow,
                        )),
                        deadline: Instant::now() + ASK_CONFIRM_TIMEOUT,
                    };
                    if let Some(closed) = ask_store.closed(&ask_obj.id) {
                        let card = pushed_asks
                            .remove(&ask_obj.id)
                            .unwrap_or_else(|| PushedAsk {
                                channel: String::new(),
                                ts: String::new(),
                                thread_ts: None,
                                header: blockkit::ask_card_header_lang(&ask_obj, zh),
                                pending_confirm: None,
                                pushed_at_ms: now,
                            });
                        let _ = finalize_ask_confirmation(
                            paths,
                            api,
                            bot_token,
                            &ask_obj.id,
                            &card,
                            &pending,
                            Some(closed.reason),
                        );
                    } else if let Some(card) = pushed_asks.get_mut(&ask_obj.id) {
                        card.pending_confirm = Some(pending);
                    } else {
                        pushed_asks.insert(
                            ask_obj.id.clone(),
                            PushedAsk {
                                channel: String::new(),
                                ts: String::new(),
                                thread_ts: None,
                                header: blockkit::ask_card_header_lang(&ask_obj, zh),
                                pending_confirm: Some(pending),
                                pushed_at_ms: now,
                            },
                        );
                    }
                }
                Err(AnswerError::AlreadyAnswered) => {
                    if !pushed_asks
                        .get(&ask_obj.id)
                        .is_some_and(|p| p.pending_confirm.is_some())
                    {
                        pushed_asks.remove(&ask_obj.id);
                    }
                    post_reply(tr!("That one was already answered.", "这条已经处理过了。"));
                }
                Err(AnswerError::Closed | AnswerError::NotFound) => {
                    pushed_asks.remove(&ask_obj.id);
                    post_reply(tr!(
                        "That one has already expired or closed.",
                        "这条已经过期或关掉了。"
                    ));
                }
                Err(e) => {
                    log_daemon(
                        paths,
                        &format!("failed to record thread ask answer {}: {e}", ask_obj.id),
                    );
                }
            }
        }
    }
}

pub(super) fn acknowledge_inbound(
    paths: &Paths,
    api: &dyn SlackApi,
    bot_token: &str,
    channel_id: &str,
    channel_kind: ChannelKind,
    ts: &str,
    reply_thread: &str,
) -> (bool, bool) {
    let eyes_attached = match api.reactions_add(bot_token, channel_id, ts, "eyes") {
        Ok(()) => true,
        Err(e) => {
            log_daemon(paths, &format!("reactions.add(eyes) ignored: {e}"));
            false
        }
    };
    let status_active = if channel_kind == ChannelKind::Dm {
        let zh = crate::i18n::lang() == crate::i18n::Lang::Zh;
        let status = tr!("Thinking…", "思考中…");
        let loading = progress::initial_loading_messages(zh);
        let _ =
            api.agents_sessions_set_status(bot_token, channel_id, Some(reply_thread), "processing");
        match api.assistant_threads_set_status_with_loading(
            bot_token,
            channel_id,
            reply_thread,
            status,
            &loading,
        ) {
            Ok(()) => true,
            Err(e) => {
                log_daemon(paths, &format!("assistant.threads.setStatus ignored: {e}"));
                false
            }
        }
    } else {
        false
    };
    (eyes_attached, status_active)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn clear_reply_indicators(
    paths: &Paths,
    api: &dyn SlackApi,
    bot_token: &str,
    channel: &str,
    thread_ts: &str,
    source_ts: Option<&str>,
    eyes_attached: bool,
    status_active: bool,
) {
    // 1. FIRST remove `:eyes:` reaction.
    if eyes_attached {
        if let Some(ts) = source_ts.filter(|s| !s.is_empty()) {
            if let Err(e) = api.reactions_remove(bot_token, channel, ts, "eyes") {
                log_daemon(paths, &format!("reactions.remove(eyes) ignored: {e}"));
            }
        }
    }
    // 2. SECOND clear assistant thread status (`""`) and reset Agentic session status (`active`).
    if status_active || channel.starts_with('D') {
        if status_active {
            if let Err(e) = api.assistant_threads_set_status(bot_token, channel, thread_ts, "") {
                log_daemon(
                    paths,
                    &format!("assistant.threads.setStatus(clear) ignored: {e}"),
                );
            }
        }
        let _ = api.agents_sessions_set_status(
            bot_token,
            channel,
            (!thread_ts.is_empty()).then_some(thread_ts),
            "active",
        );
    }
}

pub(super) fn clear_all_burst_indicators(
    paths: &Paths,
    api: &dyn SlackApi,
    bot_token: &str,
    burst_state: &mut BurstState,
) {
    for flushed in burst_state.buffer.drain_all() {
        if let Some(ind) = burst_state.indicators.remove(&flushed.key) {
            clear_reply_indicators(
                paths,
                api,
                bot_token,
                &flushed.meta.inbound.channel_id,
                &flushed.meta.reply_thread,
                Some(&ind.source_ts),
                ind.eyes_attached,
                ind.status_active,
            );
        }
    }
    burst_state.indicators.clear();
    burst_state.files.clear();
}

pub(super) fn clear_all_pending_indicators(
    paths: &Paths,
    api: &dyn SlackApi,
    bot_token: &str,
    pending_replies: &mut HashMap<String, PendingReply>,
) {
    for (_, target) in pending_replies.drain() {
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
    }
}

pub(super) fn clear_all_active_indicators(
    paths: &Paths,
    api: &dyn SlackApi,
    bot_token: &str,
    burst_state: &mut BurstState,
    pending_replies: &mut HashMap<String, PendingReply>,
) {
    clear_all_burst_indicators(paths, api, bot_token, burst_state);
    clear_all_pending_indicators(paths, api, bot_token, pending_replies);
}

#[allow(clippy::too_many_arguments)]
pub(super) fn flush_due_bursts(
    state: &Path,
    paths: &Paths,
    api: &dyn SlackApi,
    bot_token: &str,
    cfg: &Config,
    bot_user_id: &str,
    context_cache: &mut WorkspaceContextCache,
    burst_state: &mut BurstState,
    pending_replies: &mut HashMap<String, PendingReply>,
    now: Instant,
) {
    let due = burst_state.buffer.drain_due(now);
    for flushed in due {
        let ind = burst_state.indicators.remove(&flushed.key);
        let mut burst_files = burst_state.files.remove(&flushed.key).unwrap_or_default();
        let source_ts = ind
            .as_ref()
            .map(|i| i.source_ts.clone())
            .unwrap_or_else(|| flushed.first_ts.clone());
        let eyes_attached = ind.as_ref().is_some_and(|i| i.eyes_attached);
        let status_active = ind.as_ref().is_some_and(|i| i.status_active);

        let meta = flushed.meta;
        let channel_id = meta.inbound.channel_id.clone();
        let is_top_level_dm = meta.inbound.channel_kind == ChannelKind::Dm
            && meta
                .inbound
                .thread_ts
                .as_deref()
                .is_none_or(|s| s.trim().is_empty());
        let reply_thread = if is_top_level_dm {
            flushed.first_ts.clone()
        } else {
            meta.reply_thread.clone()
        };
        if meta.inbound.channel_kind == ChannelKind::Dm && meta.from_owner {
            if is_top_level_dm {
                // Owner is chatting directly in DM main stream: clear any old thread pointer
                // so proactive notices also land cleanly in DM root instead of a past thread.
                let _ = std::fs::remove_file(owner_dm_thread_path(paths));
            } else {
                record_owner_dm_thread(paths, &channel_id, &reply_thread);
            }
        }

        let brain_summary = if flushed.merged_text.trim().is_empty() && !burst_files.is_empty() {
            format!(
                "[Shared {} attachment{}]",
                burst_files.len(),
                if burst_files.len() == 1 { "" } else { "s" }
            )
        } else {
            flushed.merged_text.clone()
        };
        record_slack_inbound_to_brain(
            state,
            &meta.inbound,
            &reply_thread,
            &brain_summary,
            meta.cached_speaker.as_ref(),
        );

        let plane =
            routing::classify_plane(meta.inbound.channel_kind, meta.from_owner, &channel_id);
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
                        clear_reply_indicators(
                            paths,
                            api,
                            bot_token,
                            &channel_id,
                            &reply_thread,
                            Some(&source_ts),
                            eyes_attached,
                            status_active,
                        );
                        continue;
                    }
                }
            }
        };

        // Download any inbound Slack attachments strictly into this plane's isolated
        // `<worker_home>/media-inbox/` (never touching Plane A for channel turns).
        let attachments = if burst_files.is_empty() {
            Vec::new()
        } else {
            download_inbound_attachments(
                state,
                &worker_home,
                paths,
                api,
                bot_token,
                &mut burst_files,
                Some(context_cache),
            )
        };
        let prompt_body = flushed.merged_text;

        let brain = moss_core::brain::Brain::open(&moss::home_dir(state)).ok();
        let is_channel_or_group = matches!(
            meta.inbound.channel_kind,
            ChannelKind::Channel | ChannelKind::Group
        );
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
        let bot_uid_opt = (!bot_user_id.trim().is_empty()).then_some(bot_user_id);
        let is_owner_main_plane = matches!(plane, ExecutionPlane::OwnerMain);
        let thread_history = if meta.is_first_thread_entry {
            if let Some(root) = meta.inbound.thread_ts.as_deref() {
                context_cache.mark_thread_backfilled(&channel_id, root);
                if is_owner_main_plane {
                    if let Some(epoch) = current_moss_epoch(state) {
                        let owner_threads: Vec<(String, String)> = context_cache
                            .export_backfilled_threads()
                            .into_iter()
                            .filter(|(ch, _)| ch == &channel_id || ch.starts_with('D'))
                            .collect();
                        let _ = context::save_backfilled_threads(state, &epoch, &owner_threads);
                    }
                }
                context_cache.fetch_first_entry_thread_history_scoped(
                    api,
                    bot_token,
                    &channel_id,
                    root,
                    &flushed.item_timestamps,
                    bot_uid_opt,
                )
            } else {
                Vec::new()
            }
        } else {
            if !context_cache.has_backfilled_thread(&channel_id, &reply_thread) {
                context_cache.mark_thread_backfilled(&channel_id, &reply_thread);
                if is_owner_main_plane {
                    if let Some(epoch) = current_moss_epoch(state) {
                        let owner_threads: Vec<(String, String)> = context_cache
                            .export_backfilled_threads()
                            .into_iter()
                            .filter(|(ch, _)| ch == &channel_id || ch.starts_with('D'))
                            .collect();
                        let _ = context::save_backfilled_threads(state, &epoch, &owner_threads);
                    }
                }
            }
            Vec::new()
        };

        let channel_history = if meta.is_top_level_channel_mention && !meta.is_first_thread_entry {
            context_cache.fetch_channel_shallow_history(
                api,
                bot_token,
                &channel_id,
                &flushed.item_timestamps,
                bot_uid_opt,
                now,
            )
        } else {
            Vec::new()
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
            context_cache.format_channel_members_roster(&member_ids, brain.as_ref(), bot_uid_opt)
        } else {
            Vec::new()
        };
        let display_text = format_slack_chat_display(&prompt_body, &burst_files);
        let prompt_ctx = PromptContext {
            speaker: meta.cached_speaker,
            channel: channel_meta,
            channel_role,
            speaker_role: meta.speaker_role,
            thread_history,
            channel_history,
            attachments,
            message_ts: (!meta.inbound.ts.trim().is_empty()).then(|| meta.inbound.ts.clone()),
            channel_members,
        };
        let (mut framed, taint_sources) = context::build_enriched_slack_prompt_with_taint(
            &meta.inbound,
            meta.from_owner,
            &prompt_body,
            &prompt_ctx,
        );
        if let Some(uid) = meta
            .inbound
            .user_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let contact_scope = if matches!(plane, ExecutionPlane::OwnerMain) {
                moss_core::brain::CallerScope::OwnerPrivate
            } else {
                moss_core::brain::CallerScope::Shared
            };
            if let Ok(Some(card)) =
                moss_core::brain::contacts::get_contact(&moss::home_dir(state), uid, &contact_scope)
            {
                if let Some(cue) = format_speaker_profile_cue(&card, now_ms() / 1000) {
                    inject_speaker_profile_cue(&mut framed, &cue);
                }
            }
        }
        let feedback_cue = moss_core::moss::feedback::active_feedback_calibration_cue(
            &moss::home_dir(state),
            now_ms(),
        );
        maybe_inject_owner_dm_voice_cue(
            &mut framed,
            meta.inbound.channel_kind,
            meta.from_owner,
            &plane,
            cfg.moss.persona,
            feedback_cue.as_deref(),
        );
        let pending_chat_key = ChatKey::new(
            &flushed.key.chat_key.team_id,
            &channel_id,
            Some(reply_thread.clone()),
        )
        .unwrap_or_else(|_| ChatKey {
            team_id: flushed.key.chat_key.team_id.clone(),
            channel_id: channel_id.clone(),
            thread_ts: Some(reply_thread.clone()),
        });
        let now_epoch = now_ms();
        let msg_id = inbox::new_id(now_epoch);
        let slack_target_thread = (!is_top_level_dm).then_some(reply_thread.as_str());
        let taint_count = taint_sources.len();
        let taint_preview = if taint_count > 0
            && moss_core::debug::should_record(moss_core::debug::DebugLevel::Info, "slack")
        {
            Some(taint_sources.clone())
        } else {
            None
        };
        if enqueue_to_home_with_id(
            &worker_home,
            &msg_id,
            now_epoch,
            from_tag,
            &framed,
            &display_text,
            taint_sources,
            Some(&channel_id),
            slack_target_thread,
        )
        .is_ok()
        {
            if moss_core::debug::should_record(moss_core::debug::DebugLevel::Info, "slack") {
                moss_core::debug::DebugEvent::builder(
                    moss_core::debug::DebugLevel::Info,
                    "slack",
                    "inbound_routed",
                )
                .trace_id(msg_id.clone())
                .decision("route")
                .data(serde_json::json!({
                    "channel_id": channel_id,
                    "from_owner": meta.from_owner,
                    "taint_count": taint_count,
                }))
                .emit();
                if let Some(sources) = taint_preview {
                    moss_core::debug::DebugEvent::builder(
                        moss_core::debug::DebugLevel::Info,
                        "slack",
                        "inbound_tainted",
                    )
                    .trace_id(msg_id.clone())
                    .decision("route")
                    .data(serde_json::json!({ "sources": sources }))
                    .emit();
                }
            }
            pending_replies.insert(
                msg_id,
                PendingReply {
                    worker_home,
                    chat_key: pending_chat_key,
                    origin: TurnOrigin::User,
                    channel: channel_id,
                    thread_ts: reply_thread,
                    top_level_dm: is_top_level_dm,
                    source_ts: Some(source_ts),
                    eyes_attached,
                    status_active,
                    queued_at: now,
                    queued_at_ms: now_epoch,
                    sla: SlaTracker::new(now_epoch),
                },
            );
            persist_pending_replies(state, pending_replies);
        } else {
            log_daemon(paths, "failed to enqueue Slack message into Moss inbox");
            clear_reply_indicators(
                paths,
                api,
                bot_token,
                &channel_id,
                &reply_thread,
                Some(&source_ts),
                eyes_attached,
                status_active,
            );
        }
    }
}

pub(super) fn current_moss_epoch(state: &Path) -> Option<String> {
    let stored = moss::read(&moss::status_path(state))?;
    Some(format!("{}:{}", stored.started_ms, stored.session_id))
}

pub(super) fn current_worker_epochs(state: &Path) -> HashMap<String, i64> {
    proactive::read_workers_status(state)
        .map(|snap| {
            snap.workers
                .into_iter()
                .map(|w| (w.channel_id, w.started_at_ms.unwrap_or(0)))
                .collect()
        })
        .unwrap_or_default()
}

/// Synchronize thread-backfill deduplication state against BOTH Plane A (`moss.json` epoch)
/// and Plane B warm channel worker epochs (`workers-status.json`).
///
/// - When OwnerMain restarts into a fresh session, Plane A backfilled threads are cleared
///   (and reloaded from `slack-backfilled-threads.json` only if matching the new epoch).
/// - When any Plane B channel worker is reaped, evicted, or respawned with a new
///   `started_at_ms`, that channel's backfilled keys are cleared so the fresh worker
///   receives `[Thread History]` on its next first entry.
pub(super) fn sync_backfill_epochs(
    state: &Path,
    last_moss_epoch: &mut Option<String>,
    last_worker_epochs: &mut HashMap<String, i64>,
    context_cache: &mut WorkspaceContextCache,
) {
    let cur_epoch = current_moss_epoch(state);
    if cur_epoch != *last_moss_epoch {
        // Preserve still-live Plane B channel entries across an OwnerMain-only restart.
        let preserved_workers: Vec<(String, String)> = context_cache
            .export_backfilled_threads()
            .into_iter()
            .filter(|(ch, _)| last_worker_epochs.contains_key(ch))
            .collect();
        context_cache.clear_backfilled_threads();
        if let Some(ref epoch) = cur_epoch {
            let restored = context::load_backfilled_threads(state, epoch);
            if !restored.is_empty() {
                context_cache.restore_backfilled_threads(restored);
            }
        }
        for (ch, root) in preserved_workers {
            context_cache.mark_thread_backfilled(&ch, &root);
        }
        *last_moss_epoch = cur_epoch;
    }

    let cur_workers = current_worker_epochs(state);
    for (cid, prev_started) in last_worker_epochs.iter() {
        if cur_workers.get(cid) != Some(prev_started) {
            context_cache.clear_backfilled_threads_for_channel(cid);
        }
    }
    for (cid, cur_started) in &cur_workers {
        if last_worker_epochs.get(cid) != Some(cur_started) {
            context_cache.clear_backfilled_threads_for_channel(cid);
        }
    }
    *last_worker_epochs = cur_workers;
}

/// Format clean, human-readable text stored in `chat.jsonl` for the panel/console UI,
/// decoupled from the raw `[Slack ...]` / `[Thread History]` prompt wrapper sent to `inbox/`.
pub(super) fn format_slack_chat_display(
    prompt_body: &str,
    burst_files: &[InboundSlackFile],
) -> String {
    let clean_body = prompt_body.trim();
    if burst_files.is_empty() {
        return clean_body.to_string();
    }
    let names: Vec<String> = burst_files
        .iter()
        .take(files::MAX_INBOUND_FILES_PER_MESSAGE)
        .map(|f| format!("📎 {}", files::sanitize_filename(&f.name)))
        .collect();
    if clean_body.is_empty() {
        names.join("\n")
    } else {
        format!("{clean_body}\n{}", names.join("\n"))
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn enqueue_to_home_with_id(
    home: &Path,
    msg_id: &str,
    now: i64,
    from: &str,
    inbox_prompt: &str,
    display_text: &str,
    taint_sources: Vec<String>,
    target_channel: Option<&str>,
    target_thread_ts: Option<&str>,
) -> Result<()> {
    store_dir::ensure_private_dir(home)?;
    let at = rfc3339(now);
    let message = inbox::Message {
        schema: 1,
        id: msg_id.to_string(),
        at: at.clone(),
        from: from.to_string(),
        text: inbox_prompt.to_string(),
        ..inbox::Message::default()
    }
    .with_taint_sources(taint_sources)
    .with_slack_target(
        target_channel.map(str::to_string),
        target_thread_ts.map(str::to_string),
    );
    let shown = if display_text.trim().is_empty() {
        inbox_prompt
    } else {
        display_text
    };
    // NEVER write Slack messages with `chat::FROM_YOU`: `cmd/act.rs::consent`
    // only trusts `FROM_YOU`, preventing Slack consent forgery.
    chat::append(home, &chat::Line::message(msg_id, &at, from, shown))?;
    inbox::put(home, &message)?;
    Ok(())
}

pub(super) fn download_inbound_attachments(
    state: &Path,
    worker_home: &Path,
    paths: &Paths,
    api: &dyn SlackApi,
    bot_token: &str,
    inbound_files: &mut [InboundSlackFile],
    context_cache: Option<&WorkspaceContextCache>,
) -> Vec<String> {
    let mut lines = Vec::with_capacity(inbound_files.len());
    for (idx, file) in inbound_files.iter_mut().enumerate() {
        let display_name = files::sanitize_filename(&file.name);
        if idx >= files::MAX_INBOUND_FILES_PER_MESSAGE {
            lines.push(format!(
                "[Attachment skipped: {display_name} (limit {} files per message)]",
                files::MAX_INBOUND_FILES_PER_MESSAGE
            ));
            continue;
        }
        if file.size > files::INBOUND_MAX_FILE_BYTES as u64 {
            lines.push(format!(
                "[Attachment skipped: {display_name} (exceeds 10 MiB limit)]"
            ));
            continue;
        }
        if !files::is_allowed_slack_download_url(&file.download_url) {
            log_daemon(
                paths,
                &format!(
                    "skipped inbound attachment {} with disallowed host",
                    file.id
                ),
            );
            lines.push(format!(
                "[Attachment skipped: {display_name} (disallowed host)]"
            ));
            continue;
        }

        match api.download_private_file(
            bot_token,
            &file.download_url,
            files::INBOUND_MAX_FILE_BYTES,
        ) {
            Ok(bytes) => {
                set_file_scopes_ready(state, true);
                let is_canvas = files::is_slack_canvas_doc(
                    file.filetype.as_deref(),
                    file.mimetype.as_deref(),
                    &bytes,
                );
                if is_canvas {
                    let raw_html = String::from_utf8_lossy(&bytes);
                    let (title, cleaned_md) =
                        files::clean_slack_canvas_to_markdown(&raw_html, |uid| {
                            context_cache.and_then(|c| c.resolve_user_display_name(uid))
                        });
                    let readable_name = files::readable_canvas_filename(
                        &file.id,
                        title.as_deref(),
                        Some(&file.name),
                    );
                    let md_bytes = cleaned_md.as_bytes();
                    match files::save_inbound_attachment(
                        worker_home,
                        &file.id,
                        &readable_name,
                        md_bytes,
                        files::INBOUND_CACHE_MAX_BYTES,
                    ) {
                        Ok(saved_path) => {
                            file.name = readable_name.clone();
                            file.mimetype = Some("text/markdown".to_string());
                            lines.push(format!(
                                "- {readable_name} (text/markdown, {} bytes): {}",
                                md_bytes.len(),
                                saved_path.display()
                            ));
                        }
                        Err(e) => {
                            log_daemon(
                                paths,
                                &format!("failed to save cleaned Slack Canvas {}: {e}", file.id),
                            );
                            lines.push(format!(
                                "[Attachment skipped: {readable_name} (save failed)]"
                            ));
                        }
                    }
                } else {
                    match files::save_inbound_attachment(
                        worker_home,
                        &file.id,
                        &file.name,
                        &bytes,
                        files::INBOUND_CACHE_MAX_BYTES,
                    ) {
                        Ok(saved_path) => {
                            let mime = sanitize_mimetype(file.mimetype.as_deref());
                            lines.push(format!(
                                "- {display_name} ({mime}, {} bytes): {}",
                                bytes.len(),
                                saved_path.display()
                            ));
                        }
                        Err(e) => {
                            log_daemon(
                                paths,
                                &format!("failed to save inbound attachment {}: {e}", file.id),
                            );
                            lines.push(format!(
                                "[Attachment skipped: {display_name} (save failed)]"
                            ));
                        }
                    }
                }
            }
            Err(e) if e.is_missing_scope() => {
                set_file_scopes_ready(state, false);
                log_daemon(
                    paths,
                    &format!(
                        "inbound attachment {} skipped: Slack App missing files:read scope",
                        file.id
                    ),
                );
                lines.push(format!(
                    "[Attachment skipped: {display_name} (missing files:read scope — click Reinstall App once)]"
                ));
            }
            Err(SlackApiError::SlackErrorCode(ref code))
                if moss_core::slack::api::base_slack_error_code(code) == "file_too_large" =>
            {
                lines.push(format!(
                    "[Attachment skipped: {display_name} (exceeds 10 MiB limit)]"
                ));
            }
            Err(e) => {
                log_daemon(
                    paths,
                    &format!("failed to download inbound attachment {}: {e}", file.id),
                );
                lines.push(format!(
                    "[Attachment skipped: {display_name} (download failed)]"
                ));
            }
        }
    }
    lines
}

/// Strip control characters and newlines from an untrusted Slack file MIME type
/// before interpolating it into `[Attachments]` prompt lines.
pub(super) fn sanitize_mimetype(raw: Option<&str>) -> String {
    let cleaned: String = raw
        .unwrap_or_default()
        .chars()
        .filter(|&c| !c.is_control() && c != '\n' && c != '\r')
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "application/octet-stream".to_string()
    } else {
        trimmed.chars().take(128).collect()
    }
}

fn sanitize_cue_fragment(raw: &str) -> String {
    let collapsed: String = raw
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    moss_core::slack::untrusted::neutralize_boundary_markers(&collapsed)
}

fn truncate_cue_chars(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    let keep = max_chars.saturating_sub(1);
    text.chars().take(keep).chain(['…']).collect()
}

/// Format a compact, single-line internal colleague profile cue for Moss's inbound prompt
/// envelope from a locally cached [`moss_core::brain::ContactCard`] (zero network calls,
/// never includes `private_notes`). Returns `None` when no profile cues are populated.
pub(super) fn format_speaker_profile_cue(
    card: &moss_core::brain::ContactCard,
    now_unix_secs: i64,
) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    if let Some(lang) = card
        .language
        .as_deref()
        .map(sanitize_cue_fragment)
        .filter(|s| !s.is_empty())
    {
        parts.push(format!("lang={lang}"));
    }
    if let Some(local) = moss_core::brain::contacts::compute_local_time(
        card.tz_offset_secs,
        card.timezone.as_deref(),
        now_unix_secs,
    ) {
        parts.push(format!("local={} ({})", local.hhmm, local.period));
    } else if let Some(tz) = card
        .timezone
        .as_deref()
        .map(sanitize_cue_fragment)
        .filter(|s| !s.is_empty())
    {
        parts.push(format!("tz={tz}"));
    }
    if let Some(pres) = card
        .presence
        .as_deref()
        .map(sanitize_cue_fragment)
        .filter(|s| !s.is_empty())
    {
        parts.push(pres);
    }
    if let Some(st) = card
        .status_text
        .as_deref()
        .map(|raw| sanitize_cue_fragment(&truncate_cue_chars(&redact_text(raw), 60)))
        .filter(|s| !s.is_empty())
    {
        let emoji_prefix = card
            .status_emoji
            .as_deref()
            .map(sanitize_cue_fragment)
            .filter(|e| !e.is_empty())
            .map(|e| format!("{e} "))
            .unwrap_or_default();
        parts.push(format!("status={emoji_prefix}{st}"));
    }
    if let Some(mbti) = card
        .mbti
        .as_deref()
        .map(sanitize_cue_fragment)
        .filter(|s| !s.is_empty())
    {
        let conf = card
            .mbti_confidence
            .as_deref()
            .map(sanitize_cue_fragment)
            .filter(|s| !s.is_empty())
            .map(|c| format!(" ({c})"))
            .unwrap_or_default();
        parts.push(format!("MBTI={mbti}{conf}"));
    }
    if !card.tags.is_empty() {
        let tags: Vec<String> = card
            .tags
            .iter()
            .take(6)
            .map(|t| sanitize_cue_fragment(t))
            .filter(|t| !t.is_empty())
            .collect();
        if !tags.is_empty() {
            parts.push(format!("tags={}", tags.join(",")));
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(format!("speaker profile: {}", parts.join(" · ")))
    }
}

/// Format a compact single-line internal voice calibration cue for Owner DM
/// inbound envelopes (never emitted in `display_text` or public channels).
pub(super) fn format_owner_dm_voice_cue(dials: moss_core::config::PersonaDials) -> String {
    format!("voice: {}", dials.compact_voice_cue())
}

/// Format the Owner DM voice cue with optional recent thumbs-down feedback calibration.
pub(super) fn format_owner_dm_voice_cue_with_feedback(
    dials: moss_core::config::PersonaDials,
    feedback_cue: Option<&str>,
) -> String {
    match feedback_cue.map(str::trim).filter(|s| !s.is_empty()) {
        Some(fb) => format!("voice: {} · {fb}", dials.compact_voice_cue()),
        None => format_owner_dm_voice_cue(dials),
    }
}

/// Inject the compact internal voice calibration cue strictly on Owner DM
/// turns routed to `OwnerMain` (never on public/private channels or non-owner turns).
pub(super) fn maybe_inject_owner_dm_voice_cue(
    framed: &mut String,
    channel_kind: ChannelKind,
    from_owner: bool,
    plane: &ExecutionPlane,
    dials: moss_core::config::PersonaDials,
    feedback_cue: Option<&str>,
) {
    if channel_kind == ChannelKind::Dm && from_owner && matches!(plane, ExecutionPlane::OwnerMain) {
        let voice_cue = format_owner_dm_voice_cue_with_feedback(dials, feedback_cue);
        inject_speaker_profile_cue(framed, &voice_cue);
    }
}

/// Insert a single-line internal metadata cue directly after the `[Slack ...]` header line.
pub(super) fn inject_speaker_profile_cue(framed: &mut String, cue: &str) {
    let clean = cue.trim();
    if clean.is_empty() {
        return;
    }
    if let Some(pos) = framed.find('\n') {
        framed.insert_str(pos + 1, &format!("{clean}\n"));
    } else {
        framed.push('\n');
        framed.push_str(clean);
    }
}

#[cfg(test)]
mod voice_cue_tests {
    use super::*;
    use moss_core::config::PersonaDials;

    #[test]
    fn owner_dm_voice_cue_injects_only_for_owner_dm_and_never_in_channels_or_display() {
        let cue = format_owner_dm_voice_cue(PersonaDials::INFJ_A);
        assert_eq!(
            cue,
            "voice: INFJ-A (80/35/75/70) · plain & brief, match length, never echo/leak errors, use [[react:<emoji>]] naturally ([[silent]]+react for acks & quick dispatches, zero filler)"
        );

        // 1. Owner DM on OwnerMain -> injects voice cue right after header.
        let mut dm_framed = "[Slack DM user:Owner]\n进展怎么样".to_string();
        maybe_inject_owner_dm_voice_cue(
            &mut dm_framed,
            ChannelKind::Dm,
            true,
            &ExecutionPlane::OwnerMain,
            PersonaDials::INFJ_A,
            None,
        );
        let lines: Vec<&str> = dm_framed.lines().collect();
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0], "[Slack DM user:Owner]");
        assert_eq!(lines[1], cue);
        assert_eq!(lines[2], "进展怎么样");

        // 1b. Owner DM with recent feedback calibration cue appends it cleanly on the same line.
        let mut dm_fb = "[Slack DM user:Owner]\n进展怎么样".to_string();
        maybe_inject_owner_dm_voice_cue(
            &mut dm_fb,
            ChannelKind::Dm,
            true,
            &ExecutionPlane::OwnerMain,
            PersonaDials::INFJ_A,
            Some("recent Owner feedback: avoid too_long (2x), echoing (1x)"),
        );
        assert!(
            dm_fb.contains("recent Owner feedback: avoid too_long (2x), echoing (1x)"),
            "{dm_fb}"
        );

        // 2. Public channel, private group, and non-owner DM -> NEVER injects voice cue.
        for (kind, from_owner, plane) in [
            (
                ChannelKind::Channel,
                true,
                ExecutionPlane::ChannelWorker {
                    channel_id: "C0123456789".into(),
                },
            ),
            (ChannelKind::Group, true, ExecutionPlane::OwnerMain),
            (ChannelKind::Dm, false, ExecutionPlane::OwnerMain),
        ] {
            let mut framed = "[Slack channel:C0123456789 user:Alice]\nhello".to_string();
            let before = framed.clone();
            maybe_inject_owner_dm_voice_cue(
                &mut framed,
                kind,
                from_owner,
                &plane,
                PersonaDials::TARS,
                Some("recent Owner feedback: avoid too_long (2x)"),
            );
            assert_eq!(
                framed, before,
                "unexpected voice cue injection for {kind:?}"
            );
        }

        // 3. Display text remains clean user text without internal voice metadata.
        let display = format_slack_chat_display("进展怎么样", &[]);
        assert_eq!(display, "进展怎么样");
        assert!(!display.contains("voice:"));
    }
}
