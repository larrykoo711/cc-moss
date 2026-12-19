#[allow(unused_imports)]
use super::*;

pub(super) const PROGRESS_SAY_MAX_RETRIES: u8 = 5;
pub(super) const PROGRESS_SAY_MAX_AGE_MS: i64 = 15 * 60 * 1_000;

#[allow(clippy::too_many_arguments)]
pub(super) fn authorize_progress_say_target(
    is_owner_main: bool,
    worker_cid: Option<&str>,
    target_channel: &str,
    cfg: &Config,
    api: &dyn SlackApi,
    bot_token: &str,
    owner_dm_cache: &mut Option<(String, String)>,
    paths: &Paths,
) -> (OutboxAuthVerdict, bool) {
    if !is_owner_main {
        let verdict = authorize_outbox_target(
            false,
            worker_cid,
            target_channel,
            cfg,
            api,
            bot_token,
            owner_dm_cache,
            paths,
        );
        return (verdict, false);
    }
    if routing::validate_channel_id(target_channel).is_err() {
        return (
            OutboxAuthVerdict::Rejected("invalid target channel_id".into()),
            false,
        );
    }
    let is_home_channel = cfg
        .slack
        .home_channel_id
        .as_deref()
        .map(str::trim)
        .filter(|c| is_valid_slack_home_channel_id(c))
        .is_some_and(|home_ch| home_ch == target_channel);
    if is_home_channel {
        return (OutboxAuthVerdict::Allowed, false);
    }
    let verdict = authorize_outbox_target(
        true,
        None,
        target_channel,
        cfg,
        api,
        bot_token,
        owner_dm_cache,
        paths,
    );
    let is_owner_dm = matches!(verdict, OutboxAuthVerdict::Allowed)
        && target_channel.starts_with('D')
        && owner_dm_cache
            .as_ref()
            .is_some_and(|(_, dm)| dm == target_channel);
    (verdict, is_owner_dm)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn post_delegation_chunk(
    paths: &Paths,
    api: &dyn SlackApi,
    bot_token: &str,
    channel: &str,
    is_owner_dm: bool,
    thread_ts: Option<String>,
    msg: RenderedSlackMessage,
) -> Result<Option<String>, SlackApiError> {
    let fallback = msg.fallback_text;
    let try_post = |blocks: Option<Vec<Value>>| -> Result<Option<String>, SlackApiError> {
        if is_owner_dm {
            post_to_owner_dm(
                paths,
                api,
                bot_token,
                channel,
                fallback.clone(),
                blocks,
                thread_ts.clone(),
            )
            .map(|r| r.effective_thread_ts().map(str::to_string))
        } else {
            api.chat_post_message(
                bot_token,
                &PostMessageRequest {
                    channel: channel.to_string(),
                    text: fallback.clone(),
                    thread_ts: thread_ts.clone(),
                    blocks,
                },
            )
            .map(|resp| {
                thread_ts.clone().or_else(|| {
                    let ts = resp.ts.trim();
                    (!ts.is_empty()).then(|| ts.to_string())
                })
            })
        }
    };
    match try_post(Some(msg.blocks)) {
        Ok(next_thread) => Ok(next_thread),
        Err(SlackApiError::SlackErrorCode(ref code))
            if matches!(
                moss_core::slack::api::base_slack_error_code(code),
                "invalid_blocks" | "msg_too_long"
            ) =>
        {
            log_daemon(
                paths,
                &format!(
                    "delegation chat.postMessage returned {code}; retrying with legacy mrkdwn fallback"
                ),
            );
            try_post(None)
        }
        Err(e) => Err(e),
    }
}

/// Drain agent-authored mid-turn Slack updates and delegation completions from
/// `<home>/progress-say/` across Plane A and active Plane B workers, enforcing
/// fail-closed target authorization, Plane A turn-taint isolation, symlink safety,
/// Slack Markdown chunking for delegation replies, Owner DM thread routing, and
/// bounded retries on transient errors.
#[allow(clippy::too_many_arguments)]
pub(super) fn flush_progress_says(
    state: &Path,
    paths: &Paths,
    api: &dyn SlackApi,
    bot_token: &str,
    cfg: &Config,
    owner_dm_cache: &mut Option<(String, String)>,
    retries: &mut HashMap<String, ProgressSayRetry>,
) {
    let main_home = moss::home_dir(state);
    let mut homes: Vec<(PathBuf, Option<String>)> = vec![(main_home.clone(), None)];
    let workers_root = moss::home::workers_root_dir(state);
    if std::fs::symlink_metadata(&workers_root).is_ok_and(|m| m.file_type().is_dir()) {
        if let Ok(entries) = std::fs::read_dir(&workers_root) {
            let mut worker_cids: Vec<String> = Vec::new();
            for entry in entries.flatten() {
                if !entry.file_type().is_ok_and(|ft| ft.is_dir()) {
                    continue;
                }
                if let Some(cid) = entry
                    .file_name()
                    .to_str()
                    .filter(|cid| routing::validate_channel_id(cid).is_ok())
                {
                    worker_cids.push(cid.to_string());
                }
            }
            worker_cids.sort();
            for cid in worker_cids {
                if let Ok(worker_home) = moss::home::worker_home_dir(state, &cid) {
                    homes.push((worker_home, Some(cid)));
                }
            }
        }
    }

    let now_epoch = now_ms();
    for (home, bound_cid) in homes {
        let is_owner_main = bound_cid.is_none();
        let plane_key = bound_cid.as_deref().unwrap_or(OWNER_MAIN_PLANE);
        for (filename, item) in progress::list_progress_says(&home) {
            let retry_key = format!("{plane_key}:{filename}");
            let drop_item = |retries: &mut HashMap<String, ProgressSayRetry>| {
                progress::remove_progress_say(&home, &filename);
                retries.remove(&retry_key);
            };

            if replies::is_raw_backend_api_error(&item.text) {
                log_daemon(
                    paths,
                    &format!(
                        "suppressed raw backend API error in progress-say {} (route_owner_dm={})",
                        item.id, item.route_owner_dm
                    ),
                );
                moss_core::debug::DebugEvent::builder(
                    moss_core::debug::DebugLevel::Warn,
                    "slack",
                    "suppressed_backend_api_error",
                )
                .decision("suppress")
                .reason("raw_backend_api_error_progress_say")
                .data(serde_json::json!({
                    "item_id": item.id,
                    "route_owner_dm": item.route_owner_dm,
                }))
                .emit();
                drop_item(retries);
                continue;
            }

            let auto_owner_dm =
                is_owner_main && item.route_owner_dm && item.channel_id.trim().is_empty();
            let (effective_channel, is_owner_dm) = if auto_owner_dm {
                if !cfg.slack.enabled
                    || !cfg
                        .slack
                        .owner_user_id
                        .as_deref()
                        .is_some_and(is_valid_slack_user_id)
                {
                    log_daemon(
                        paths,
                        &format!(
                            "dropped route_owner_dm progress-say {} (Slack disabled or invalid owner_user_id)",
                            item.id
                        ),
                    );
                    drop_item(retries);
                    continue;
                }
                match resolve_owner_dm_channel_res(
                    paths,
                    api,
                    bot_token,
                    cfg,
                    owner_dm_cache,
                    "owner-dm callback",
                ) {
                    Ok(Some(dm_ch)) => (dm_ch, true),
                    Ok(None) => {
                        drop_item(retries);
                        continue;
                    }
                    Err(_) => {
                        let entry = retries.entry(retry_key.clone()).or_default();
                        entry.attempts = entry.attempts.saturating_add(1);
                        let expired =
                            now_epoch.saturating_sub(item.created_at_ms) > PROGRESS_SAY_MAX_AGE_MS;
                        if entry.attempts >= PROGRESS_SAY_MAX_RETRIES || expired {
                            log_daemon(
                                paths,
                                &format!(
                                    "dropping route_owner_dm progress-say {} after DM resolve limit/expiry",
                                    item.id
                                ),
                            );
                            drop_item(retries);
                        }
                        continue;
                    }
                }
            } else {
                if routing::validate_channel_id(&item.channel_id).is_err() {
                    log_daemon(
                        paths,
                        &format!(
                            "dropped progress-say with invalid channel_id `{}`",
                            redact_text(&item.channel_id)
                        ),
                    );
                    drop_item(retries);
                    continue;
                }
                let (verdict, is_dm) = authorize_progress_say_target(
                    is_owner_main,
                    bound_cid.as_deref(),
                    &item.channel_id,
                    cfg,
                    api,
                    bot_token,
                    owner_dm_cache,
                    paths,
                );
                match verdict {
                    OutboxAuthVerdict::Allowed => (item.channel_id.clone(), is_dm),
                    OutboxAuthVerdict::Rejected(reason) => {
                        log_daemon(
                            paths,
                            &format!(
                                "dropped unauthorized progress-say from {plane_key} targeting {}: {reason}",
                                item.channel_id
                            ),
                        );
                        drop_item(retries);
                        continue;
                    }
                    OutboxAuthVerdict::Defer | OutboxAuthVerdict::DeferRateLimited(_) => {
                        let entry = retries.entry(retry_key.clone()).or_default();
                        entry.attempts = entry.attempts.saturating_add(1);
                        let expired =
                            now_epoch.saturating_sub(item.created_at_ms) > PROGRESS_SAY_MAX_AGE_MS;
                        if entry.attempts >= PROGRESS_SAY_MAX_RETRIES || expired {
                            log_daemon(
                                paths,
                                &format!(
                                    "dropping progress-say {} after deferred auth limit/expiry",
                                    item.id
                                ),
                            );
                            drop_item(retries);
                        }
                        continue;
                    }
                }
            };
            let trimmed_thread = item.thread_ts.trim();
            if !trimmed_thread.is_empty() && routing::validate_thread_ts(trimmed_thread).is_err() {
                log_daemon(
                    paths,
                    &format!(
                        "dropped progress-say for {} with invalid thread_ts",
                        effective_channel
                    ),
                );
                drop_item(retries);
                continue;
            }

            // Plane A taint containment: while OwnerMain is tainted, non-delegation
            // `moss progress --say` may ONLY post to the active turn's bound Slack channel
            // (blocking prompt-injected cross-channel exfiltration via `--channel <OTHER>`).
            if is_owner_main
                && !item.is_delegation
                && !auto_owner_dm
                && is_turn_tainted_for_plane(state, OWNER_MAIN_PLANE)
            {
                let active_matches = progress::read_active_target(&home)
                    .is_some_and(|t| t.channel_id == effective_channel);
                if !active_matches {
                    log_daemon(
                        paths,
                        &format!(
                            "blocked tainted Plane A progress-say targeting cross-channel {}",
                            effective_channel
                        ),
                    );
                    drop_item(retries);
                    continue;
                }
            }

            let sanitized = policy::sanitize_outbound(&item.text);
            let sanitized = if !is_owner_main || !effective_channel.starts_with('D') {
                policy::scrub_channel_leakage(&sanitized)
            } else {
                sanitized
            };
            let clean: String = sanitized
                .chars()
                .filter(|c| !c.is_control() || *c == '\n' || *c == '\t')
                .collect();
            let safe_text = if item.is_delegation || auto_owner_dm {
                clean.trim().to_string()
            } else {
                clean
                    .trim()
                    .chars()
                    .take(progress::MAX_PROGRESS_SAY_CHARS)
                    .collect::<String>()
                    .trim()
                    .to_string()
            };
            if safe_text.is_empty() {
                drop_item(retries);
                continue;
            }

            let initial_thread = (!trimmed_thread.is_empty()).then(|| trimmed_thread.to_string());
            let zh = crate::i18n::lang() == crate::i18n::Lang::Zh;
            let safe_chars = safe_text.chars().count();
            let delivery_res: Result<(), SlackApiError> = if item.is_delegation || auto_owner_dm {
                let already_sent = retries.get(&retry_key).map_or(0, |r| r.sent_chunks);
                // Unify proactive Owner DM reports with the same CJK/structure-aware visual
                // brief guardrail used on inbound user turns so 500-char Leader/review digests
                // never dump as plain text walls in Owner's DM.
                let upgraded_to_brief = is_owner_dm
                    && already_sent == 0
                    && replies::is_oversized_for_plain_chat(&safe_text)
                    && replies::try_auto_attach_long_reply(
                        paths,
                        api,
                        bot_token,
                        &effective_channel,
                        initial_thread.as_deref(),
                        &item.id,
                        &safe_text,
                    );
                if upgraded_to_brief {
                    if moss_core::debug::should_record(moss_core::debug::DebugLevel::Debug, "slack")
                    {
                        moss_core::debug::DebugEvent::builder(
                            moss_core::debug::DebugLevel::Debug,
                            "slack",
                            "post_message",
                        )
                        .trace_id(item.id.clone())
                        .decision("deliver")
                        .data(serde_json::json!({
                            "channel": effective_channel,
                            "proactive": true,
                            "upgraded_to_brief": true,
                            "chars": safe_chars,
                        }))
                        .emit();
                    }
                    Ok(())
                } else {
                    let mut chunks = format::render_reply_messages(
                        &safe_text,
                        format::SLACK_MARKDOWN_BLOCK_CHAR_LIMIT,
                    );
                    if is_owner_dm && (safe_chars >= 40 || safe_text.contains('\n')) {
                        if let Some(last) = chunks.last_mut() {
                            blockkit::append_feedback_buttons_block(&mut last.blocks, &item.id, zh);
                        }
                    }
                    if chunks.is_empty() {
                        Ok(())
                    } else {
                        let mut cur_thread = initial_thread;
                        let mut result = Ok(());
                        for (idx, chunk) in chunks.into_iter().enumerate() {
                            if idx < already_sent {
                                continue;
                            }
                            match post_delegation_chunk(
                                paths,
                                api,
                                bot_token,
                                &effective_channel,
                                is_owner_dm,
                                cur_thread.clone(),
                                chunk,
                            ) {
                                Ok(next_thread) => {
                                    if next_thread.is_some() {
                                        cur_thread = next_thread;
                                    }
                                    let entry = retries.entry(retry_key.clone()).or_default();
                                    entry.sent_chunks = idx + 1;
                                }
                                Err(e) => {
                                    result = Err(e);
                                    break;
                                }
                            }
                        }
                        if result.is_ok()
                            && moss_core::debug::should_record(
                                moss_core::debug::DebugLevel::Debug,
                                "slack",
                            )
                        {
                            moss_core::debug::DebugEvent::builder(
                                moss_core::debug::DebugLevel::Debug,
                                "slack",
                                "post_message",
                            )
                            .trace_id(item.id.clone())
                            .decision("deliver")
                            .data(serde_json::json!({
                                "channel": effective_channel,
                                "proactive": true,
                                "upgraded_to_brief": false,
                                "chars": safe_chars,
                            }))
                            .emit();
                        }
                        result
                    }
                }
            } else if is_owner_dm {
                post_to_owner_dm(
                    paths,
                    api,
                    bot_token,
                    &effective_channel,
                    safe_text,
                    None,
                    initial_thread,
                )
                .map(|_| ())
            } else {
                api.chat_post_message(
                    bot_token,
                    &PostMessageRequest {
                        channel: effective_channel.clone(),
                        text: safe_text,
                        thread_ts: initial_thread,
                        blocks: None,
                    },
                )
                .map(|_| ())
            };

            match delivery_res {
                Ok(()) => {
                    drop_item(retries);
                }
                Err(err) => {
                    let transient = proactive_transient_backoff(&err).is_some();
                    let entry = retries.entry(retry_key.clone()).or_default();
                    entry.attempts = entry.attempts.saturating_add(1);
                    let expired =
                        now_epoch.saturating_sub(item.created_at_ms) > PROGRESS_SAY_MAX_AGE_MS;
                    if !transient || entry.attempts >= PROGRESS_SAY_MAX_RETRIES || expired {
                        log_daemon(
                            paths,
                            &format!(
                                "dropping progress-say {} after failure (transient={transient}, attempts={}): {err}",
                                item.id, entry.attempts
                            ),
                        );
                        drop_item(retries);
                    } else {
                        log_daemon(
                            paths,
                            &format!(
                                "progress-say {} hit transient error (attempt {}); will retry: {err}",
                                item.id, entry.attempts
                            ),
                        );
                    }
                }
            }
        }
    }
}

/// Deliver a pending post-reboot auto-recovery summary to the bound Owner DM
/// once Slack is connected, then delete the notice file.
pub(super) fn flush_boot_notice(
    paths: &Paths,
    api: &dyn SlackApi,
    bot_token: &str,
    cfg: &Config,
    owner_dm_cache: &mut Option<(String, String)>,
    last_try: &mut Option<Instant>,
) {
    const MAX_BOOT_NOTICE_BYTES: usize = 64 * 1024;
    let notice_path = paths.dir.join(crate::cmd::host::PENDING_BOOT_NOTICE_FILE);
    let Ok(stat) = std::fs::symlink_metadata(&notice_path) else {
        return;
    };
    if stat.file_type().is_symlink() || !stat.file_type().is_file() {
        return;
    }
    if last_try.is_some_and(|t| t.elapsed() < Duration::from_secs(30)) {
        return;
    }
    let Some(owner_id) = cfg.slack.owner_user_id.as_deref() else {
        return;
    };
    let Ok(file) = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&notice_path)
    else {
        return;
    };
    if !file.metadata().is_ok_and(|m| m.file_type().is_file()) {
        return;
    }
    let mut raw = Vec::new();
    if file
        .take((MAX_BOOT_NOTICE_BYTES as u64) + 1)
        .read_to_end(&mut raw)
        .is_err()
        || raw.len() > MAX_BOOT_NOTICE_BYTES
    {
        return;
    }
    let mut text = String::from_utf8_lossy(&raw).trim().to_string();
    if text.is_empty() {
        let _ = std::fs::remove_file(&notice_path);
        return;
    }
    let state = paths.dir.parent().unwrap_or(&paths.dir);
    if let Some(blocked) = moss::read_blocked(state) {
        // Give NetworkRestore a brief window (up to 15s from notice creation) to auto-heal
        // a login-blocked Moss before sending an alarm to Owner DM.
        let notice_age_secs = stat
            .modified()
            .ok()
            .and_then(|m| SystemTime::now().duration_since(m).ok())
            .map(|d| d.as_secs())
            .unwrap_or(u64::MAX);
        if blocked.kind == moss_core::moss::reply::Dialog::Login.as_str() && notice_age_secs < 15 {
            return;
        }
        let lower = text.to_ascii_lowercase();
        let already_mentions_blocked = lower.contains("blocked")
            || lower.contains("attention")
            || lower.contains("sign-in prompt")
            || lower.contains("confirmation prompt")
            || text.contains("需要关注")
            || text.contains("登录验证")
            || text.contains("待确认弹窗");
        if !already_mentions_blocked {
            let zh = crate::i18n::lang() == crate::i18n::Lang::Zh;
            let note = if blocked.kind == moss_core::moss::reply::Dialog::Login.as_str() {
                if zh {
                    "\n顺便说一声，助手当前停在登录验证页，需要你在本机点一下登录。"
                } else {
                    "\nHeads up — your assistant is waiting on a sign-in prompt on this Mac and needs a quick click to log in."
                }
            } else if zh {
                "\n顺便说一声，助手当前有个待确认弹窗卡着，需要你本机看一下。"
            } else {
                "\nHeads up — your assistant is paused on a confirmation prompt on this Mac and needs a quick look."
            };
            text.push_str(note);
        }
    }
    if let Some(rec) = crate::cmd::host::read_boot_recovery(&paths.dir) {
        let already_mentions_failed = text.contains("failed")
            || text.contains("couldn't restart")
            || text.contains("失败")
            || text.contains("没拉起来");
        if rec.failed > 0 && !already_mentions_failed {
            if crate::i18n::lang() == crate::i18n::Lang::Zh {
                text.push_str(&format!(
                    "\n另外有 {} 个会话没能自动拉起来，方便时瞄一眼。",
                    rec.failed
                ));
            } else {
                text.push_str(&format!(
                    "\nAlso, {} session(s) couldn't restart automatically — worth a quick look when you have a moment.",
                    rec.failed
                ));
            }
        }
    }
    *last_try = Some(Instant::now());
    let dm_channel = match owner_dm_cache {
        Some((cached_owner, ch)) if cached_owner == owner_id => ch.clone(),
        _ => match api.conversations_open(bot_token, owner_id) {
            Ok(resp) => {
                *owner_dm_cache = Some((owner_id.to_string(), resp.channel_id.clone()));
                resp.channel_id
            }
            Err(e) => {
                log_daemon(
                    paths,
                    &format!("failed to open Owner DM for boot recovery notice: {e}"),
                );
                return;
            }
        },
    };
    match post_to_owner_dm(paths, api, bot_token, &dm_channel, text, None, None) {
        Ok(_) => {
            let _ = std::fs::remove_file(&notice_path);
            log_daemon(paths, "sent boot recovery notice to Owner DM");
        }
        Err(e) => {
            log_daemon(paths, &format!("failed to post boot recovery notice: {e}"));
        }
    }
}

pub(super) const OWNER_DM_THREAD_SCHEMA: u32 = 1;
pub(super) const OWNER_DM_THREAD_FILE: &str = "slack-owner-dm-thread.json";
pub(super) const OWNER_DM_THREAD_MAX_BYTES: u64 = 16 * 1024;
static OWNER_DM_THREAD_TMP_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct OwnerDmThreadState {
    pub(super) schema: u32,
    pub(super) channel_id: String,
    pub(super) thread_ts: String,
    pub(super) updated_at_ms: i64,
}

#[derive(Debug, Clone)]
pub(super) struct OwnerDmPostResult {
    pub(super) response: moss_core::slack::api::PostMessageResponse,
    /// Parent thread timestamp where the message was posted, or `None` when posted at DM root.
    pub(super) thread_ts: Option<String>,
}

impl OwnerDmPostResult {
    /// Effective thread root for follow-up replies (`thread_ts` when posted inside a thread,
    /// otherwise the newly posted message's own `ts`).
    pub(super) fn effective_thread_ts(&self) -> Option<&str> {
        self.thread_ts
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                let ts = self.response.ts.trim();
                (!ts.is_empty()).then_some(ts)
            })
    }
}

pub(super) fn owner_dm_thread_path(paths: &Paths) -> PathBuf {
    paths.dir.join(OWNER_DM_THREAD_FILE)
}

/// Reads the Owner's most recently active DM Assistant thread for `expected_channel`,
/// refusing symlinks, non-regular files, oversized payloads, schema mismatches, and invalid timestamps.
pub(super) fn read_owner_dm_thread(paths: &Paths, expected_channel: &str) -> Option<String> {
    let path = owner_dm_thread_path(paths);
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
    let raw = String::from_utf8(buf).ok()?;
    let state: OwnerDmThreadState = serde_json::from_str(&raw).ok()?;
    if state.schema != OWNER_DM_THREAD_SCHEMA {
        return None;
    }
    if state.channel_id != expected_channel || !state.channel_id.starts_with('D') {
        return None;
    }
    if routing::validate_thread_ts(&state.thread_ts).is_err() {
        return None;
    }
    Some(state.thread_ts)
}

/// Persists the Owner's most recently active DM thread so proactive notices and
/// approval cards without an explicit `thread_ts` surface inside the open Slack
/// Agents & AI Apps "Chat" tab instead of disappearing into a new History thread.
pub(super) fn record_owner_dm_thread(paths: &Paths, channel_id: &str, thread_ts: &str) {
    let ch = channel_id.trim();
    let ts = thread_ts.trim();
    if !ch.starts_with('D')
        || routing::validate_channel_id(ch).is_err()
        || routing::validate_thread_ts(ts).is_err()
    {
        return;
    }
    if read_owner_dm_thread(paths, ch).as_deref() == Some(ts) {
        return;
    }
    let _ = store_dir::ensure_private_dir(&paths.dir);
    let payload = OwnerDmThreadState {
        schema: OWNER_DM_THREAD_SCHEMA,
        channel_id: ch.to_string(),
        thread_ts: ts.to_string(),
        updated_at_ms: now_ms(),
    };
    let Ok(json) = serde_json::to_string(&payload) else {
        return;
    };
    let path = owner_dm_thread_path(paths);
    if std::fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_symlink()) {
        return;
    }
    let seq = OWNER_DM_THREAD_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = paths.dir.join(format!(
        ".{OWNER_DM_THREAD_FILE}.{}.{seq}.tmp",
        std::process::id(),
    ));
    let Ok(mut file) = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&tmp)
    else {
        return;
    };
    use std::io::Write as _;
    if file.write_all(json.as_bytes()).is_ok() && file.write_all(b"\n").is_ok() {
        drop(file);
        if std::fs::rename(&tmp, &path).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
    } else {
        drop(file);
        let _ = std::fs::remove_file(&tmp);
    }
}

/// Removes the stored Owner DM thread only when it still matches `stale_thread_ts`.
pub(super) fn clear_owner_dm_thread(paths: &Paths, expected_channel: &str, stale_thread_ts: &str) {
    if read_owner_dm_thread(paths, expected_channel).as_deref() == Some(stale_thread_ts) {
        let _ = std::fs::remove_file(owner_dm_thread_path(paths));
    }
}

/// Posts to Owner DM, defaulting to the Owner's last active DM thread when
/// `explicit_thread_ts` is `None`. On `thread_not_found` / `cannot_reply_to_message`,
/// clears the stale thread pointer and retries once in DM root.
///
/// Returns both the Slack `PostMessageResponse` (`ts` of the card message, needed for
/// `chat.update`) and `thread_ts` (the parent thread where the card landed, or `None`
/// if posted at DM root).
pub(super) fn post_to_owner_dm(
    paths: &Paths,
    api: &dyn SlackApi,
    bot_token: &str,
    owner_dm: &str,
    text: String,
    blocks: Option<Vec<Value>>,
    explicit_thread_ts: Option<String>,
) -> Result<OwnerDmPostResult, SlackApiError> {
    let fallback_thread = if explicit_thread_ts.is_none() {
        read_owner_dm_thread(paths, owner_dm)
    } else {
        None
    };
    let chosen_thread = explicit_thread_ts.or_else(|| fallback_thread.clone());
    let req = PostMessageRequest {
        channel: owner_dm.to_string(),
        text: text.clone(),
        thread_ts: chosen_thread.clone(),
        blocks: blocks.clone(),
    };
    match api.chat_post_message(bot_token, &req) {
        Ok(resp) => Ok(OwnerDmPostResult {
            response: resp,
            thread_ts: chosen_thread,
        }),
        Err(SlackApiError::SlackErrorCode(ref code))
            if chosen_thread.is_some()
                && matches!(
                    moss_core::slack::api::base_slack_error_code(code),
                    "thread_not_found" | "cannot_reply_to_message"
                ) =>
        {
            if let Some(ref stale) = fallback_thread {
                clear_owner_dm_thread(paths, owner_dm, stale);
            }
            log_daemon(
                paths,
                &format!(
                    "Owner DM thread reply in {owner_dm} failed ({code}); retrying in DM root"
                ),
            );
            api.chat_post_message(
                bot_token,
                &PostMessageRequest {
                    channel: owner_dm.to_string(),
                    text,
                    thread_ts: None,
                    blocks,
                },
            )
            .map(|resp| OwnerDmPostResult {
                response: resp,
                thread_ts: None,
            })
        }
        Err(err) => Err(err),
    }
}

pub(super) fn resolve_owner_dm_channel_res(
    paths: &Paths,
    api: &dyn SlackApi,
    bot_token: &str,
    cfg: &Config,
    owner_dm_cache: &mut Option<(String, String)>,
    purpose: &str,
) -> Result<Option<String>, SlackApiError> {
    let Some(owner_id) = cfg.slack.owner_user_id.as_deref() else {
        return Ok(None);
    };
    match owner_dm_cache {
        Some((cached_owner, ch)) if cached_owner == owner_id => Ok(Some(ch.clone())),
        _ => match api.conversations_open(bot_token, owner_id) {
            Ok(resp) => {
                *owner_dm_cache = Some((owner_id.to_string(), resp.channel_id.clone()));
                Ok(Some(resp.channel_id))
            }
            Err(e) => {
                log_daemon(
                    paths,
                    &format!("failed to open Owner DM for {purpose}: {e}"),
                );
                Err(e)
            }
        },
    }
}

pub(super) fn resolve_owner_dm_channel(
    paths: &Paths,
    api: &dyn SlackApi,
    bot_token: &str,
    cfg: &Config,
    owner_dm_cache: &mut Option<(String, String)>,
    purpose: &str,
) -> Option<String> {
    resolve_owner_dm_channel_res(paths, api, bot_token, cfg, owner_dm_cache, purpose)
        .ok()
        .flatten()
}

pub(super) fn format_restart_sentinel_receipt(
    state: &Path,
    sentinel: &core_daemon::sentinel::RestartSentinel,
    cfg: &Config,
) -> String {
    use core_daemon::sentinel::SentinelKind;

    let zh = crate::i18n::lang() == crate::i18n::Lang::Zh;
    if cfg.moss.enabled && moss::read_error(state).is_some() {
        return if zh {
            "刚重启完了，但助手启动时遇到点小异常，方便时在本机看一下。".to_string()
        } else {
            "Just finished restarting, though the assistant hit a snag starting up — worth a quick check on this Mac.".to_string()
        };
    }
    match sentinel.kind {
        SentinelKind::Upgrade if sentinel.from_version != VERSION => {
            if zh {
                format!("刚重启好了，现在在线（已切到 v{VERSION}）。")
            } else {
                format!("Updated to v{VERSION} and restarted — back online now.")
            }
        }
        SentinelKind::Upgrade => {
            if zh {
                format!("刚重启好了，当前已经是最新 v{VERSION}，现在正常在线。")
            } else {
                format!("Restart complete — already on the latest v{VERSION} and back online.")
            }
        }
        SentinelKind::MossRestart => {
            if zh {
                "刚重启好了，现在正常在线。".to_string()
            } else {
                "Just finished restarting — back online now.".to_string()
            }
        }
    }
}

pub(super) fn clear_sentinel_if_id_matches(state: &Path, expected_id: &str) -> Result<bool> {
    use core_daemon::sentinel;
    match sentinel::read_sentinel(state)? {
        Some(current) if current.id == expected_id => {
            sentinel::clear_sentinel(state)?;
            Ok(true)
        }
        _ => Ok(false),
    }
}

/// Deliver a completed post-restart / post-upgrade receipt back to the exact
/// originating Slack thread (or Owner DM when unaddressed / unwhitelisted),
/// then immediately delete `restart-sentinel.json` only if the on-disk sentinel
/// still carries the same `id` so it can never duplicate or delete a freshly
/// scheduled sentinel.
#[allow(clippy::too_many_arguments)]
pub(super) fn flush_restart_sentinel(
    state: &Path,
    paths: &Paths,
    api: &dyn SlackApi,
    bot_token: &str,
    cfg: &Config,
    owner_dm_cache: &mut Option<(String, String)>,
    last_try: &mut Option<Instant>,
    last_flushed_id: &mut Option<String>,
) {
    use core_daemon::sentinel::{self, SentinelPhase};

    let sentinel = match sentinel::read_sentinel(state) {
        Ok(Some(s)) => s,
        Ok(None) => return,
        Err(e) => {
            if last_try.is_none_or(|t| t.elapsed() >= Duration::from_secs(30)) {
                *last_try = Some(Instant::now());
                log_daemon(paths, &format!("failed to read restart sentinel: {e:#}"));
            }
            return;
        }
    };
    if sentinel.phase != SentinelPhase::Restarted {
        return;
    }
    // Under real launchd upgrades (`follow_update`), `launchctl kickstart -k`
    // takes a short moment to SIGTERM this process; wait 5s when `from_version`
    // still equals our own VERSION so the newly booted daemon delivers the receipt.
    if sentinel.kind == core_daemon::sentinel::SentinelKind::Upgrade
        && sentinel.from_version.trim() == env!("CARGO_PKG_VERSION")
        && std::env::var_os("CC_MOSS_FORBID_LAUNCHCTL").is_none()
        && now_ms().saturating_sub(sentinel.requested_at_ms) < 5_000
    {
        return;
    }
    if last_flushed_id.as_deref() == Some(sentinel.id.as_str()) {
        // Already posted this exact sentinel; never spam duplicate notices if a prior
        // `clear_sentinel` failed. Retry id-matched cleanup quietly at most every 30s.
        if last_try.is_none_or(|t| t.elapsed() >= Duration::from_secs(30)) {
            *last_try = Some(Instant::now());
            if clear_sentinel_if_id_matches(state, &sentinel.id).is_ok() {
                *last_try = None;
            }
        }
        return;
    }
    if last_try.is_some_and(|t| t.elapsed() < Duration::from_secs(30)) {
        return;
    }
    *last_try = Some(Instant::now());

    // Target authorization (fail-closed): only deliver to a channel if it is an
    // active 3-role RBAC channel (bot + Owner present), matches valid `home_channel_id`,
    // or matches Owner's DM; otherwise fall back safely (preferring valid `home_channel_id`
    // when unaddressed, or Owner DM) and drop `thread_ts` so a foreign thread_ts never crosses channels.
    let home_ch = cfg
        .slack
        .home_channel_id
        .as_deref()
        .map(str::trim)
        .filter(|c| is_valid_slack_home_channel_id(c));
    let (target_channel, target_thread_ts) = match sentinel.channel_id.as_deref() {
        Some(cid)
            if is_channel_active_for_bot_and_owner(state, cfg, cid) || home_ch == Some(cid) =>
        {
            (cid.to_string(), sentinel.thread_ts.clone())
        }
        Some(cid) => {
            let Some(owner_dm) = resolve_owner_dm_channel(
                paths,
                api,
                bot_token,
                cfg,
                owner_dm_cache,
                "restart sentinel receipt",
            ) else {
                return;
            };
            if cid == owner_dm {
                (owner_dm, sentinel.thread_ts.clone())
            } else {
                log_daemon(
                    paths,
                    &format!(
                        "restart sentinel target `{cid}` is not whitelisted; falling back to Owner DM"
                    ),
                );
                (owner_dm, None)
            }
        }
        None => {
            if let Some(ch) = home_ch {
                (ch.to_string(), None)
            } else {
                let Some(owner_dm) = resolve_owner_dm_channel(
                    paths,
                    api,
                    bot_token,
                    cfg,
                    owner_dm_cache,
                    "restart sentinel receipt",
                ) else {
                    return;
                };
                (owner_dm, None)
            }
        }
    };

    let receipt_text = format_restart_sentinel_receipt(state, &sentinel, cfg);
    let post_res = if target_channel.starts_with('D') {
        post_to_owner_dm(
            paths,
            api,
            bot_token,
            &target_channel,
            receipt_text,
            None,
            target_thread_ts,
        )
        .map(|r| r.response)
    } else {
        api.chat_post_message(
            bot_token,
            &PostMessageRequest {
                channel: target_channel.clone(),
                text: receipt_text,
                thread_ts: target_thread_ts,
                blocks: None,
            },
        )
    };
    match post_res {
        Ok(_) => {
            *last_flushed_id = Some(sentinel.id.clone());
            match clear_sentinel_if_id_matches(state, &sentinel.id) {
                Ok(true) => {
                    *last_try = None;
                    log_daemon(
                        paths,
                        &format!("sent restart sentinel receipt to {target_channel}"),
                    );
                }
                Ok(false) => {
                    *last_try = None;
                    log_daemon(
                        paths,
                        &format!(
                            "sent restart sentinel receipt to {target_channel} (kept newer sentinel on disk)"
                        ),
                    );
                }
                Err(e) => {
                    log_daemon(
                        paths,
                        &format!(
                            "sent restart sentinel receipt but failed to clear sentinel: {e:#}"
                        ),
                    );
                }
            }
        }
        Err(e) => {
            log_daemon(
                paths,
                &format!("failed to post restart sentinel receipt: {e}"),
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn resolve_proactive_notice_target(
    state: &Path,
    paths: &Paths,
    api: &dyn SlackApi,
    bot_token: &str,
    cfg: &Config,
    home_ch: Option<&str>,
    alert_ch: Option<&str>,
    owner_dm_cache: &mut Option<(String, String)>,
    target_channel: Option<&str>,
    target_thread_ts: Option<&str>,
) -> Result<Option<(String, Option<String>)>, SlackApiError> {
    let resolve_default =
        |owner_dm_cache: &mut Option<(String, String)>| -> Result<Option<String>, SlackApiError> {
            if let Some(ch) = home_ch {
                return Ok(Some(ch.to_string()));
            }
            if let Some(ch) = alert_ch {
                return Ok(Some(ch.to_string()));
            }
            resolve_owner_dm_channel_res(
                paths,
                api,
                bot_token,
                cfg,
                owner_dm_cache,
                "proactive notice",
            )
        };

    let Some(raw_ch) = target_channel.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(resolve_default(owner_dm_cache)?.map(|ch| (ch, None)));
    };

    let valid_thread = target_thread_ts
        .map(str::trim)
        .filter(|ts| !ts.is_empty() && routing::validate_thread_ts(ts).is_ok())
        .map(str::to_string);

    if routing::validate_channel_id(raw_ch).is_ok() {
        let rbac_allowed = is_channel_active_for_bot_and_owner(state, cfg, raw_ch)
            || home_ch == Some(raw_ch)
            || alert_ch == Some(raw_ch);
        if rbac_allowed {
            return Ok(Some((raw_ch.to_string(), valid_thread)));
        }

        if raw_ch.starts_with('D') && cfg.slack.owner_user_id.is_some() {
            let Some(owner_dm) = resolve_owner_dm_channel_res(
                paths,
                api,
                bot_token,
                cfg,
                owner_dm_cache,
                "proactive notice",
            )?
            else {
                return Ok(None);
            };
            if owner_dm == raw_ch {
                return Ok(Some((owner_dm, valid_thread)));
            }
            log_daemon(
                paths,
                &format!(
                    "proactive notice target DM `{raw_ch}` does not match Owner DM; falling back to ops target"
                ),
            );
            let fallback = home_ch.or(alert_ch).map(str::to_string).unwrap_or(owner_dm);
            return Ok(Some((fallback, None)));
        }
    }

    log_daemon(
        paths,
        &format!(
            "proactive notice target `{raw_ch}` is not authorized; falling back to ops target"
        ),
    );
    Ok(resolve_default(owner_dm_cache)?.map(|ch| (ch, None)))
}

pub(super) fn proactive_transient_backoff(err: &SlackApiError) -> Option<Duration> {
    match err {
        SlackApiError::RateLimited { retry_after_secs } => {
            Some(Duration::from_secs((*retry_after_secs).max(1)))
        }
        SlackApiError::SlackErrorCode(code)
            if matches!(
                moss_core::slack::api::base_slack_error_code(code),
                "ratelimited"
                    | "rate_limited"
                    | "internal_error"
                    | "service_unavailable"
                    | "request_timeout"
            ) =>
        {
            Some(Duration::from_secs(30))
        }
        SlackApiError::Transport(_) | SlackApiError::Decode(_) => Some(Duration::from_secs(30)),
        SlackApiError::SlackErrorCode(_) => None,
    }
}

pub(super) fn is_proactive_channel_fallback_code(code: &str) -> bool {
    matches!(
        moss_core::slack::api::base_slack_error_code(code),
        "channel_not_found"
            | "not_in_channel"
            | "is_archived"
            | "cant_post_to_channel"
            | "restricted_action"
            | "invalid_channel"
            | "ekm_access_denied"
            | "thread_not_found"
            | "cannot_reply_to_message"
    )
}

pub(super) fn ack_proactive_notice(
    state: &Path,
    paths: &Paths,
    acked_notices: &mut AckedNoticeCache,
    notice_id: &str,
) {
    acked_notices.insert(notice_id.to_string());
    if let Err(e) = proactive::ack_notice(state, notice_id) {
        log_daemon(
            paths,
            &format!("failed to ack delivered proactive notice {notice_id}: {e:#}"),
        );
    }
}

/// Deliver pending proactive notices (`<state>/daemon/proactive-notices/<id>.json`)
/// to their authorized Slack destination (or `home_channel_id` → `alert_target` →
/// Owner DM fallback), redacting secrets and acknowledging each delivered notice.
#[allow(clippy::too_many_arguments)]
pub(super) fn flush_proactive_notices(
    state: &Path,
    paths: &Paths,
    api: &dyn SlackApi,
    bot_token: &str,
    cfg: &Config,
    owner_dm_cache: &mut Option<(String, String)>,
    backoff_until: &mut Option<Instant>,
    acked_notices: &mut AckedNoticeCache,
) {
    let now = Instant::now();
    if backoff_until.is_some_and(|until| now < until) {
        return;
    }
    *backoff_until = None;

    let notices = match proactive::list_pending_notices(state) {
        Ok(list) => list,
        Err(e) => {
            *backoff_until = Some(Instant::now() + Duration::from_secs(30));
            log_daemon(paths, &format!("failed to list proactive notices: {e:#}"));
            return;
        }
    };
    if notices.is_empty() {
        return;
    }

    let home_ch = cfg
        .slack
        .home_channel_id
        .as_deref()
        .map(str::trim)
        .filter(|c| is_valid_slack_home_channel_id(c));
    let alert_ch = cfg
        .slack
        .alert_target
        .as_deref()
        .map(str::trim)
        .filter(|c| is_valid_slack_channel_id(c));

    for notice in notices {
        if acked_notices.contains(&notice.id) {
            let _ = proactive::ack_notice(state, &notice.id);
            continue;
        }
        if proactive::is_heartbeat_ok_or_silent(&notice.body) {
            ack_proactive_notice(state, paths, acked_notices, &notice.id);
            continue;
        }

        let title = notice.title.trim();
        let body = notice.body.trim();
        let combined =
            if title.is_empty() || title == crate::cmd::proactive::PROACTIVE_NO_HEADER_TITLE {
                body.to_string()
            } else {
                format!("*{title}*\n{body}")
            };
        let safe_text = policy::sanitize_outbound(&combined);
        if safe_text.trim().is_empty() || proactive::is_heartbeat_ok_or_silent(&safe_text) {
            ack_proactive_notice(state, paths, acked_notices, &notice.id);
            continue;
        }

        // Fail-closed isolation for cross-Topic proactive shares: NEVER fall back to Owner DM
        // when the target channel is missing, invalid, or no longer authorized.
        if notice.kind == proactive::ProactiveNoticeKind::TopicShare {
            let valid_topic_ch = notice
                .target_channel
                .as_deref()
                .map(str::trim)
                .filter(|ch| {
                    moss_core::moss::topic_share::is_valid_topic_channel_id(ch)
                        && is_channel_active_for_bot_and_owner(state, cfg, ch)
                });
            if valid_topic_ch.is_none() {
                log_daemon(
                    paths,
                    &format!(
                        "dropping unauthorized TopicShare notice {} without Owner DM fallback",
                        notice.id
                    ),
                );
                ack_proactive_notice(state, paths, acked_notices, &notice.id);
                continue;
            }
        }

        let (dest_ch, dest_thread) = match resolve_proactive_notice_target(
            state,
            paths,
            api,
            bot_token,
            cfg,
            home_ch,
            alert_ch,
            owner_dm_cache,
            notice.target_channel.as_deref(),
            notice.target_thread_ts.as_deref(),
        ) {
            Ok(Some(dest)) => dest,
            Ok(None) => {
                *backoff_until = Some(Instant::now() + Duration::from_secs(30));
                return;
            }
            Err(err) => {
                if let Some(delay) = proactive_transient_backoff(&err) {
                    *backoff_until = Some(Instant::now() + delay);
                    return;
                }
                log_daemon(
                    paths,
                    &format!(
                        "dropping undeliverable proactive notice {} after permanent target resolution error: {err}",
                        notice.id
                    ),
                );
                ack_proactive_notice(state, paths, acked_notices, &notice.id);
                continue;
            }
        };

        let active_dm_fallback = if dest_thread.is_none() && dest_ch.starts_with('D') {
            read_owner_dm_thread(paths, &dest_ch)
        } else {
            None
        };
        let effective_thread = dest_thread.or_else(|| active_dm_fallback.clone());
        let had_thread = effective_thread.is_some();
        let req = PostMessageRequest {
            channel: dest_ch.clone(),
            text: safe_text.clone(),
            thread_ts: effective_thread,
            blocks: None,
        };
        let first_res = api.chat_post_message(bot_token, &req);
        let post_err = match first_res {
            Ok(_) => {
                ack_proactive_notice(state, paths, acked_notices, &notice.id);
                continue;
            }
            Err(SlackApiError::SlackErrorCode(ref code))
                if had_thread
                    && matches!(
                        moss_core::slack::api::base_slack_error_code(code),
                        "thread_not_found" | "cannot_reply_to_message"
                    ) =>
            {
                if let Some(ref stale) = active_dm_fallback {
                    clear_owner_dm_thread(paths, &dest_ch, stale);
                }
                log_daemon(
                    paths,
                    &format!(
                        "proactive notice {} thread reply in {dest_ch} failed ({code}); retrying in channel root",
                        notice.id
                    ),
                );
                let root_req = PostMessageRequest {
                    channel: dest_ch.clone(),
                    text: safe_text.clone(),
                    thread_ts: None,
                    blocks: None,
                };
                match api.chat_post_message(bot_token, &root_req) {
                    Ok(_) => {
                        ack_proactive_notice(state, paths, acked_notices, &notice.id);
                        continue;
                    }
                    Err(retry_err) => retry_err,
                }
            }
            Err(err) => err,
        };

        if let Some(delay) = proactive_transient_backoff(&post_err) {
            *backoff_until = Some(Instant::now() + delay);
            log_daemon(
                paths,
                &format!(
                    "failed to post proactive notice {} to {dest_ch}: {post_err}",
                    notice.id
                ),
            );
            return;
        }

        let SlackApiError::SlackErrorCode(code) = post_err else {
            unreachable!(
                "non-SlackErrorCode errors always return Some from proactive_transient_backoff"
            );
        };

        if notice.kind != proactive::ProactiveNoticeKind::TopicShare
            && is_proactive_channel_fallback_code(&code)
        {
            let fallback_dm = match resolve_owner_dm_channel_res(
                paths,
                api,
                bot_token,
                cfg,
                owner_dm_cache,
                "proactive notice fallback",
            ) {
                Ok(dm) => dm,
                Err(dm_err) => {
                    if let Some(delay) = proactive_transient_backoff(&dm_err) {
                        *backoff_until = Some(Instant::now() + delay);
                        return;
                    }
                    None
                }
            };
            if let Some(dm) = fallback_dm.filter(|dm| dm != &dest_ch) {
                match post_to_owner_dm(paths, api, bot_token, &dm, safe_text, None, None) {
                    Ok(_) => {
                        ack_proactive_notice(state, paths, acked_notices, &notice.id);
                        log_daemon(
                            paths,
                            &format!(
                                "proactive notice {} target {dest_ch} failed ({code}); delivered to Owner DM",
                                notice.id
                            ),
                        );
                    }
                    Err(fb_err) => {
                        if let Some(delay) = proactive_transient_backoff(&fb_err) {
                            *backoff_until = Some(Instant::now() + delay);
                            log_daemon(
                                paths,
                                &format!(
                                    "proactive notice {} fallback to Owner DM hit transient error: {fb_err}",
                                    notice.id
                                ),
                            );
                            return;
                        }
                        log_daemon(
                            paths,
                            &format!(
                                "dropping undeliverable proactive notice {} after fallback Slack error: {fb_err}",
                                notice.id
                            ),
                        );
                        ack_proactive_notice(state, paths, acked_notices, &notice.id);
                    }
                }
            } else {
                log_daemon(
                    paths,
                    &format!(
                        "dropping undeliverable proactive notice {} for {dest_ch} ({code})",
                        notice.id
                    ),
                );
                ack_proactive_notice(state, paths, acked_notices, &notice.id);
            }
            continue;
        }

        log_daemon(
            paths,
            &format!(
                "dropping proactive notice {} after permanent Slack error {code}",
                notice.id
            ),
        );
        ack_proactive_notice(state, paths, acked_notices, &notice.id);
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn sync_asks(
    state: &Path,
    paths: &Paths,
    api: &dyn SlackApi,
    bot_token: &str,
    cfg: &Config,
    pushed_asks: &mut HashMap<String, PushedAsk>,
    owner_dm_cache: &mut Option<(String, String)>,
    last_taker_touch: &mut Option<Instant>,
    backoff: &mut RetryBackoff,
) {
    if !backoff.is_due(Instant::now()) {
        return;
    }
    let ask_store = ask::Store::new(state);
    let now = now_ms();
    let presence = blockkit::read_presence_hint(state);
    let mut saw_error: Option<Option<u64>> = None;

    // 1. Confirm pending Slack-submitted answers (non-blocking) and update cards for any
    //    previously pushed asks that resolved locally or expired.
    let zh = crate::i18n::lang() == crate::i18n::Lang::Zh;
    let check_now = Instant::now();
    let mut resolved = Vec::new();
    for (ask_id, card) in pushed_asks.iter() {
        if let Some(ref pending) = card.pending_confirm {
            let reason = ask_store.closed(ask_id).map(|c| c.reason);
            if reason.is_none() && check_now < pending.deadline {
                continue;
            }
            if let Err(e) =
                finalize_ask_confirmation(paths, api, bot_token, ask_id, card, pending, reason)
            {
                saw_error = Some(rate_limit_retry_after(&e));
                if matches!(e, SlackApiError::RateLimited { .. }) {
                    break;
                }
            }
            resolved.push(ask_id.clone());
            continue;
        }
        let still_open = ask_store
            .get(ask_id)
            .is_some_and(|a| ask_store.is_open(&a, now));
        if !still_open {
            let status = match ask_store.closed(ask_id).map(|c| c.reason) {
                Some(Reason::Timeout) => ResolvedStatus::Expired,
                Some(Reason::AnsweredInSession | Reason::SessionEnded | Reason::Answered) => {
                    ResolvedStatus::AnsweredLocally
                }
                _ => ResolvedStatus::Expired,
            };
            let blocks = blockkit::render_resolved_blocks_lang(&card.header, "", status, zh);
            if let Err(e) = api.chat_update(
                bot_token,
                &UpdateMessageRequest {
                    channel: card.channel.clone(),
                    ts: card.ts.clone(),
                    text: card.header.clone(),
                    blocks: Some(blocks),
                },
            ) {
                log_daemon(
                    paths,
                    &format!("failed to update resolved ask card {ask_id}: {e}"),
                );
                saw_error = Some(rate_limit_retry_after(&e));
                if matches!(e, SlackApiError::RateLimited { .. }) {
                    break;
                }
            }
            resolved.push(ask_id.clone());
        }
    }
    for id in resolved {
        pushed_asks.remove(&id);
    }
    if let Some(retry_after) = saw_error {
        backoff.record_failure(Instant::now(), retry_after);
        return;
    }

    // 2. Check if we should forward new pending asks to Owner DM.
    if !blockkit::should_forward_ask(&cfg.slack, cfg.moss.mode, true, presence.as_ref()) {
        ask_store.untake("slack");
        *last_taker_touch = None;
        backoff.reset();
        return;
    }

    if last_taker_touch.is_none_or(|t| t.elapsed() >= TAKER_REFRESH_INTERVAL) {
        let _ = ask_store.take("slack");
        *last_taker_touch = Some(Instant::now());
    }

    let Some(owner_id) = cfg.slack.owner_user_id.as_deref() else {
        ask_store.untake("slack");
        *last_taker_touch = None;
        backoff.reset();
        return;
    };
    let open = ask_store.open(now);
    let active_at_mac = matches!(presence, Some(ref p) if !p.is_away_or_locked());
    // When a fresh desktop presence hint explicitly reports the Owner is active at this Mac
    // (e.g. `presence_route = false`), wait a short 5-second local grace window before posting
    // to Slack so fast local terminal answers never spam Slack with "Answered locally" cards.
    // Headless Macs (`presence == None`) and confirmed away/locked sessions forward immediately.
    const ASK_SLACK_LOCAL_GRACE_MS: i64 = 5_000;
    for a in open {
        if pushed_asks.contains_key(&a.id) {
            continue;
        }
        if active_at_mac {
            if let Some(created_ms) = moss::reply::parse_ms(&a.created_at) {
                if now.saturating_sub(created_ms) < ASK_SLACK_LOCAL_GRACE_MS {
                    continue;
                }
            }
        }
        let dm_channel = match owner_dm_cache {
            Some((cached_owner, ch)) if cached_owner == owner_id => ch.clone(),
            _ => match api.conversations_open(bot_token, owner_id) {
                Ok(resp) => {
                    *owner_dm_cache = Some((owner_id.to_string(), resp.channel_id.clone()));
                    resp.channel_id
                }
                Err(e) => {
                    log_daemon(paths, &format!("conversations.open failed: {e}"));
                    backoff.record_failure(Instant::now(), rate_limit_retry_after(&e));
                    return;
                }
            },
        };
        let header = blockkit::ask_card_header_lang(&a, zh);
        let blocks = blockkit::render_ask_blocks_lang(&a, zh);
        match post_to_owner_dm(
            paths,
            api,
            bot_token,
            &dm_channel,
            blockkit::ask_fallback_text_lang(&a, zh),
            Some(blocks),
            None,
        ) {
            Ok(posted) => {
                let channel = if posted.response.channel.trim().is_empty() {
                    dm_channel.clone()
                } else {
                    posted.response.channel
                };
                pushed_asks.insert(
                    a.id.clone(),
                    PushedAsk {
                        channel,
                        ts: posted.response.ts,
                        thread_ts: posted.thread_ts,
                        header,
                        pending_confirm: None,
                        pushed_at_ms: now,
                    },
                );
            }
            Err(e) => {
                log_daemon(paths, &format!("failed to push ask card {}: {e}", a.id));
                backoff.record_failure(Instant::now(), rate_limit_retry_after(&e));
                return;
            }
        }
    }
    backoff.reset();
}

#[allow(clippy::too_many_arguments)]
pub(super) fn sync_skill_proposals(
    state: &Path,
    paths: &Paths,
    api: &dyn SlackApi,
    bot_token: &str,
    cfg: &Config,
    pushed_skills: &mut HashMap<String, PushedSkillCard>,
    owner_dm_cache: &mut Option<(String, String)>,
    backoff: &mut RetryBackoff,
) {
    if !backoff.is_due(Instant::now()) {
        return;
    }
    let Some(owner_id) = cfg
        .slack
        .owner_user_id
        .as_deref()
        .map(str::trim)
        .filter(|id| is_valid_slack_user_id(id))
    else {
        backoff.reset();
        return;
    };
    let home = moss::home_dir(state);
    let zh = crate::i18n::lang() == crate::i18n::Lang::Zh;
    let mut saw_error: Option<Option<u64>> = None;

    // 1. Update any previously pushed cards whose proposal was already decided (e.g. via CLI).
    let mut resolved = Vec::new();
    for (prop_id, card) in pushed_skills.iter() {
        match skills_user::get_proposal(&home, prop_id) {
            Ok(Some(p)) if p.status == ProposalStatus::Pending => {}
            Ok(Some(p)) => {
                let approved = p.status == ProposalStatus::Approved;
                let actor = p.decided_by.as_deref().unwrap_or("Owner");
                let blocks = blockkit::render_skill_resolved_blocks_lang(
                    &card.skill_name,
                    approved,
                    actor,
                    zh,
                );
                let text = match (approved, zh) {
                    (true, true) => format!("已保存技能「{}」", card.skill_name),
                    (true, false) => format!("Approved skill \"{}\"", card.skill_name),
                    (false, true) => format!("已取消保存技能「{}」", card.skill_name),
                    (false, false) => format!("Declined skill \"{}\"", card.skill_name),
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
                    log_daemon(
                        paths,
                        &format!("failed to update resolved skill card {prop_id}: {e}"),
                    );
                    saw_error = Some(rate_limit_retry_after(&e));
                    if matches!(e, SlackApiError::RateLimited { .. }) {
                        break;
                    }
                }
                resolved.push(prop_id.clone());
            }
            Ok(None) => {
                resolved.push(prop_id.clone());
            }
            Err(_) => {}
        }
    }
    for id in resolved {
        pushed_skills.remove(&id);
    }
    if let Some(retry_after) = saw_error {
        backoff.record_failure(Instant::now(), retry_after);
        return;
    }

    // 2. Push any newly created Pending proposals to Owner DM.
    let Ok(pending) = skills_user::list_pending_proposals(&home) else {
        backoff.reset();
        return;
    };
    for p in pending {
        if pushed_skills.contains_key(&p.id) {
            continue;
        }
        let dm_channel = match owner_dm_cache {
            Some((cached_owner, ch)) if cached_owner == owner_id => ch.clone(),
            _ => match api.conversations_open(bot_token, owner_id) {
                Ok(resp) => {
                    *owner_dm_cache = Some((owner_id.to_string(), resp.channel_id.clone()));
                    resp.channel_id
                }
                Err(e) => {
                    log_daemon(paths, &format!("conversations.open failed: {e}"));
                    backoff.record_failure(Instant::now(), rate_limit_retry_after(&e));
                    return;
                }
            },
        };
        let blocks = blockkit::render_skill_proposal_blocks_lang(&p, zh);
        match post_to_owner_dm(
            paths,
            api,
            bot_token,
            &dm_channel,
            blockkit::skill_proposal_fallback_text_lang(&p, zh),
            Some(blocks),
            None,
        ) {
            Ok(posted) => {
                let channel = if posted.response.channel.trim().is_empty() {
                    dm_channel.clone()
                } else {
                    posted.response.channel
                };
                pushed_skills.insert(
                    p.id.clone(),
                    PushedSkillCard {
                        channel,
                        ts: posted.response.ts,
                        thread_ts: posted.thread_ts,
                        skill_name: p.skill_name,
                        pushed_at_ms: now_ms(),
                    },
                );
            }
            Err(e) => {
                log_daemon(
                    paths,
                    &format!("failed to push skill proposal card {}: {e}", p.id),
                );
                backoff.record_failure(Instant::now(), rate_limit_retry_after(&e));
                return;
            }
        }
    }
    backoff.reset();
}

#[allow(clippy::too_many_arguments)]
pub(super) fn sync_evolve_proposals(
    state: &Path,
    paths: &Paths,
    api: &dyn SlackApi,
    bot_token: &str,
    cfg: &Config,
    pushed_evolves: &mut HashMap<String, PushedEvolveCard>,
    owner_dm_cache: &mut Option<(String, String)>,
    backoff: &mut RetryBackoff,
) {
    if !backoff.is_due(Instant::now()) {
        return;
    }
    let Some(owner_id) = cfg
        .slack
        .owner_user_id
        .as_deref()
        .map(str::trim)
        .filter(|id| is_valid_slack_user_id(id))
    else {
        backoff.reset();
        return;
    };
    let zh = crate::i18n::lang() == crate::i18n::Lang::Zh;
    let mut saw_error: Option<Option<u64>> = None;

    // 1. Update any previously pushed evolution cards that were resolved out-of-band (e.g. via CLI).
    let mut resolved = Vec::new();
    for (prop_id, card) in pushed_evolves.iter() {
        match evolution::load(state, prop_id) {
            Ok(p) if p.status == EvolveStatus::Pending => {}
            Ok(p) => {
                let blocks = blockkit::render_evolve_resolved_blocks(&p, zh);
                let text = blockkit::evolve_proposal_fallback_text(&p, zh);
                if let Err(e) = api.chat_update(
                    bot_token,
                    &UpdateMessageRequest {
                        channel: card.channel.clone(),
                        ts: card.ts.clone(),
                        text,
                        blocks: Some(blocks),
                    },
                ) {
                    log_daemon(
                        paths,
                        &format!("failed to update resolved evolve card {prop_id}: {e}"),
                    );
                    saw_error = Some(rate_limit_retry_after(&e));
                    if matches!(e, SlackApiError::RateLimited { .. }) {
                        break;
                    }
                }
                resolved.push(prop_id.clone());
            }
            Err(_) => {
                resolved.push(prop_id.clone());
            }
        }
    }
    for id in resolved {
        pushed_evolves.remove(&id);
    }
    if let Some(retry_after) = saw_error {
        backoff.record_failure(Instant::now(), retry_after);
        return;
    }

    // 2. Push any newly created Pending evolution proposals to origin_channel/origin_thread_ts
    //    (defaulting to Owner DM).
    let Ok(pending) = evolution::list_pending(state) else {
        backoff.reset();
        return;
    };
    for p in pending {
        if pushed_evolves.contains_key(&p.id) {
            continue;
        }
        let blocks = blockkit::render_evolve_proposal_blocks(&p, zh);
        let fallback = blockkit::evolve_proposal_fallback_text(&p, zh);
        let origin_ch = p
            .origin_channel
            .as_deref()
            .map(str::trim)
            .filter(|c| routing::validate_channel_id(c).is_ok());
        let origin_thread = p
            .origin_thread_ts
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty() && routing::validate_thread_ts(t).is_ok())
            .map(str::to_string);

        // Resolve Owner DM once when needed so DM posts always honor Owner DM routing.
        let owner_dm_ch = if origin_ch.is_none() || origin_ch.is_some_and(|c| c.starts_with('D')) {
            match owner_dm_cache {
                Some((cached_owner, ch)) if cached_owner == owner_id => Some(ch.clone()),
                _ => match api.conversations_open(bot_token, owner_id) {
                    Ok(resp) => {
                        *owner_dm_cache = Some((owner_id.to_string(), resp.channel_id.clone()));
                        Some(resp.channel_id)
                    }
                    Err(e) => {
                        log_daemon(paths, &format!("conversations.open failed for evolve: {e}"));
                        backoff.record_failure(Instant::now(), rate_limit_retry_after(&e));
                        return;
                    }
                },
            }
        } else {
            None
        };

        let post_result: Result<(String, String, Option<String>), SlackApiError> = match origin_ch {
            Some(ch) if owner_dm_ch.as_deref() == Some(ch) => post_to_owner_dm(
                paths,
                api,
                bot_token,
                ch,
                fallback,
                Some(blocks),
                origin_thread,
            )
            .map(|r| {
                let eff_ch = if r.response.channel.trim().is_empty() {
                    ch.to_string()
                } else {
                    r.response.channel
                };
                (eff_ch, r.response.ts, r.thread_ts)
            }),
            Some(ch) if !ch.starts_with('D') => {
                let th = origin_thread.clone();
                api.chat_post_message(
                    bot_token,
                    &PostMessageRequest {
                        channel: ch.to_string(),
                        text: fallback,
                        thread_ts: origin_thread,
                        blocks: Some(blocks),
                    },
                )
                .map(|r| {
                    let eff_ch = if r.channel.trim().is_empty() {
                        ch.to_string()
                    } else {
                        r.channel
                    };
                    (eff_ch, r.ts, th)
                })
            }
            _ => {
                let Some(dm_ch) = owner_dm_ch else {
                    continue;
                };
                post_to_owner_dm(
                    paths,
                    api,
                    bot_token,
                    &dm_ch,
                    fallback,
                    Some(blocks),
                    origin_thread,
                )
                .map(|r| {
                    let eff_ch = if r.response.channel.trim().is_empty() {
                        dm_ch.clone()
                    } else {
                        r.response.channel
                    };
                    (eff_ch, r.response.ts, r.thread_ts)
                })
            }
        };

        match post_result {
            Ok((channel, ts, thread_ts)) => {
                pushed_evolves.insert(
                    p.id.clone(),
                    PushedEvolveCard {
                        channel,
                        ts,
                        thread_ts,
                        pushed_at_ms: now_ms(),
                    },
                );
            }
            Err(e) => {
                log_daemon(
                    paths,
                    &format!("failed to push evolve proposal card {}: {e}", p.id),
                );
                backoff.record_failure(Instant::now(), rate_limit_retry_after(&e));
                return;
            }
        }
    }
    backoff.reset();
}

pub(super) fn step_up_terminal_receipt_meta(req: &StepUpRequest) -> (bool, String) {
    let zh = crate::i18n::lang() == crate::i18n::Lang::Zh;
    match req.status {
        StepUpStatus::Approved | StepUpStatus::Consumed => (
            true,
            req.decided_by
                .clone()
                .unwrap_or_else(|| "Owner".to_string()),
        ),
        StepUpStatus::Denied => (
            false,
            req.decided_by
                .clone()
                .unwrap_or_else(|| "Owner".to_string()),
        ),
        StepUpStatus::Expired | StepUpStatus::Pending => (
            false,
            if zh { "超时自动失效" } else { "Expired" }.to_string(),
        ),
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn update_step_up_card_receipt(
    paths: &Paths,
    api: &dyn SlackApi,
    bot_token: &str,
    req: &StepUpRequest,
    channel_id: Option<&str>,
    message_ts: Option<&str>,
    approved: bool,
    actor_label: &str,
) {
    let channel = channel_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            req.pushed_channel_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
        });
    let ts = message_ts
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            req.pushed_message_ts
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
        });
    let (Some(channel), Some(ts)) = (channel, ts) else {
        return;
    };
    let zh = crate::i18n::lang() == crate::i18n::Lang::Zh;
    let blocks = blockkit::build_step_up_receipt_blocks_lang(req, approved, actor_label, zh);
    let action_label = req.action_kind.label(zh);
    let text = if approved {
        if zh {
            format!("已确认 · {action_label}")
        } else {
            format!("Approved · {action_label}")
        }
    } else if req.status == StepUpStatus::Expired {
        if zh {
            format!("已超时失效 · {action_label}")
        } else {
            format!("Expired · {action_label}")
        }
    } else if zh {
        format!("已取消 · {action_label}")
    } else {
        format!("Cancelled · {action_label}")
    };
    if let Err(e) = api.chat_update(
        bot_token,
        &UpdateMessageRequest {
            channel: channel.to_string(),
            ts: ts.to_string(),
            text,
            blocks: Some(blocks),
        },
    ) {
        log_daemon(
            paths,
            &format!("failed to update step-up receipt card: {e}"),
        );
    }
}

/// Push unpushed pending Step-Up approval requests exclusively to the bound Owner DM.
#[allow(clippy::too_many_arguments)]
pub(super) fn sync_step_up_requests(
    state: &Path,
    paths: &Paths,
    api: &dyn SlackApi,
    bot_token: &str,
    cfg: &Config,
    owner_dm_cache: &mut Option<(String, String)>,
    last_try: &mut Option<Instant>,
) {
    let Some(_owner_id) = cfg
        .slack
        .owner_user_id
        .as_deref()
        .map(str::trim)
        .filter(|id| is_valid_slack_user_id(id))
    else {
        return;
    };
    if last_try.is_some_and(|t| t.elapsed() < Duration::from_secs(30)) {
        return;
    }

    let (pending, newly_expired) =
        match StepUpStore::list_pending_and_newly_expired(state, now_ms()) {
            Ok(res) => res,
            Err(e) => {
                *last_try = Some(Instant::now());
                log_daemon(paths, &format!("failed to list step-up requests: {e:#}"));
                return;
            }
        };
    let zh = crate::i18n::lang() == crate::i18n::Lang::Zh;
    let expired_label = if zh { "超时自动失效" } else { "Expired" };
    for expired in newly_expired {
        if expired.pushed_channel_id.is_some() && expired.pushed_message_ts.is_some() {
            update_step_up_card_receipt(
                paths,
                api,
                bot_token,
                &expired,
                expired.pushed_channel_id.as_deref(),
                expired.pushed_message_ts.as_deref(),
                false,
                expired_label,
            );
        }
    }
    let unpushed: Vec<StepUpRequest> = pending
        .into_iter()
        .filter(|r| r.pushed_message_ts.is_none())
        .collect();
    if unpushed.is_empty() {
        return;
    }

    // Security invariant: NEVER push Step-Up approval cards to public/group channels.
    let Some(owner_dm) = resolve_owner_dm_channel(
        paths,
        api,
        bot_token,
        cfg,
        owner_dm_cache,
        "step-up approval",
    ) else {
        *last_try = Some(Instant::now());
        return;
    };

    for req in unpushed {
        let blocks = blockkit::build_step_up_approval_blocks_lang(&req, zh);
        let fallback = blockkit::step_up_fallback_text_lang(&req, zh);
        match post_to_owner_dm(
            paths,
            api,
            bot_token,
            &owner_dm,
            fallback,
            Some(blocks),
            None,
        ) {
            Ok(posted) => {
                *last_try = None;
                let pushed_channel = if posted.response.channel.trim().is_empty() {
                    owner_dm.as_str()
                } else {
                    posted.response.channel.as_str()
                };
                if let Err(e) = StepUpStore::mark_pushed_in_thread(
                    state,
                    &req.id,
                    pushed_channel,
                    &posted.response.ts,
                    posted.thread_ts.as_deref(),
                ) {
                    log_daemon(
                        paths,
                        &format!("failed to mark step-up request {} pushed: {e:#}", req.id),
                    );
                }
            }
            Err(e) => {
                *last_try = Some(Instant::now());
                log_daemon(
                    paths,
                    &format!("failed to push step-up approval card {}: {e}", req.id),
                );
                return;
            }
        }
    }
}

/// Push unpushed pending 1-Tap Cron approval proposals to their `origin_channel`/`origin_thread_ts`
/// (defaulting to Owner DM), and update any out-of-band resolved cards in place.
#[allow(clippy::too_many_arguments)]
pub(super) fn sync_cron_proposals(
    state: &Path,
    paths: &Paths,
    api: &dyn SlackApi,
    bot_token: &str,
    cfg: &Config,
    pushed_crons: &mut HashMap<String, PushedCronCard>,
    owner_dm_cache: &mut Option<(String, String)>,
    backoff: &mut RetryBackoff,
) {
    if !backoff.is_due(Instant::now()) {
        return;
    }
    let Some(owner_id) = cfg
        .slack
        .owner_user_id
        .as_deref()
        .map(str::trim)
        .filter(|id| is_valid_slack_user_id(id))
    else {
        backoff.reset();
        return;
    };
    let zh = crate::i18n::lang() == crate::i18n::Lang::Zh;
    let mut saw_error: Option<Option<u64>> = None;

    // 1. Update any previously pushed Cron cards that were resolved out-of-band.
    let mut resolved = Vec::new();
    for (prop_id, card) in pushed_crons.iter() {
        match proactive::get_cron_proposal(state, prop_id) {
            Ok(Some(p)) if p.status == proactive::CronProposalStatus::Pending => {}
            Ok(Some(p)) => {
                let blocks = blockkit::render_cron_resolved_blocks(&p, zh);
                let text = blockkit::cron_proposal_fallback_text(&p, zh);
                if let Err(e) = api.chat_update(
                    bot_token,
                    &UpdateMessageRequest {
                        channel: card.channel.clone(),
                        ts: card.ts.clone(),
                        text,
                        blocks: Some(blocks),
                    },
                ) {
                    log_daemon(
                        paths,
                        &format!("failed to update resolved cron card {prop_id}: {e}"),
                    );
                    saw_error = Some(rate_limit_retry_after(&e));
                    if matches!(e, SlackApiError::RateLimited { .. }) {
                        break;
                    }
                }
                resolved.push(prop_id.clone());
            }
            Ok(None) | Err(_) => {
                resolved.push(prop_id.clone());
            }
        }
    }
    for id in resolved {
        pushed_crons.remove(&id);
    }
    if let Some(retry_after) = saw_error {
        backoff.record_failure(Instant::now(), retry_after);
        return;
    }

    // 2. Push any newly created Pending Cron proposals to origin_channel/origin_thread_ts
    //    (defaulting to Owner DM).
    let Ok(pending) = proactive::list_pending_cron_proposals(state) else {
        backoff.reset();
        return;
    };
    for p in pending {
        if pushed_crons.contains_key(&p.id) {
            continue;
        }
        let blocks = blockkit::render_cron_proposal_blocks(&p, zh);
        let fallback = blockkit::cron_proposal_fallback_text(&p, zh);
        let origin_ch = p
            .origin_channel
            .as_deref()
            .map(str::trim)
            .filter(|c| routing::validate_channel_id(c).is_ok());
        let origin_thread = p
            .origin_thread_ts
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty() && routing::validate_thread_ts(t).is_ok())
            .map(str::to_string);

        let owner_dm_ch = if origin_ch.is_none() || origin_ch.is_some_and(|c| c.starts_with('D')) {
            match owner_dm_cache {
                Some((cached_owner, ch)) if cached_owner == owner_id => Some(ch.clone()),
                _ => match api.conversations_open(bot_token, owner_id) {
                    Ok(resp) => {
                        *owner_dm_cache = Some((owner_id.to_string(), resp.channel_id.clone()));
                        Some(resp.channel_id)
                    }
                    Err(e) => {
                        log_daemon(
                            paths,
                            &format!("conversations.open failed for cron proposal: {e}"),
                        );
                        backoff.record_failure(Instant::now(), rate_limit_retry_after(&e));
                        return;
                    }
                },
            }
        } else {
            None
        };

        let post_result: Result<(String, String, Option<String>), SlackApiError> = match origin_ch {
            Some(ch) if owner_dm_ch.as_deref() == Some(ch) => post_to_owner_dm(
                paths,
                api,
                bot_token,
                ch,
                fallback,
                Some(blocks),
                origin_thread,
            )
            .map(|r| {
                let eff_ch = if r.response.channel.trim().is_empty() {
                    ch.to_string()
                } else {
                    r.response.channel
                };
                (eff_ch, r.response.ts, r.thread_ts)
            }),
            Some(ch) if !ch.starts_with('D') => {
                let th = origin_thread.clone();
                api.chat_post_message(
                    bot_token,
                    &PostMessageRequest {
                        channel: ch.to_string(),
                        text: fallback,
                        thread_ts: origin_thread,
                        blocks: Some(blocks),
                    },
                )
                .map(|r| {
                    let eff_ch = if r.channel.trim().is_empty() {
                        ch.to_string()
                    } else {
                        r.channel
                    };
                    (eff_ch, r.ts, th)
                })
            }
            _ => {
                let Some(dm_ch) = owner_dm_ch else {
                    continue;
                };
                post_to_owner_dm(
                    paths,
                    api,
                    bot_token,
                    &dm_ch,
                    fallback,
                    Some(blocks),
                    origin_thread,
                )
                .map(|r| {
                    let eff_ch = if r.response.channel.trim().is_empty() {
                        dm_ch.clone()
                    } else {
                        r.response.channel
                    };
                    (eff_ch, r.response.ts, r.thread_ts)
                })
            }
        };

        match post_result {
            Ok((channel, ts, thread_ts)) => {
                pushed_crons.insert(
                    p.id.clone(),
                    PushedCronCard {
                        channel,
                        ts,
                        thread_ts,
                        pushed_at_ms: now_ms(),
                    },
                );
            }
            Err(e) => {
                log_daemon(
                    paths,
                    &format!("failed to push cron proposal card {}: {e}", p.id),
                );
                backoff.record_failure(Instant::now(), rate_limit_retry_after(&e));
                return;
            }
        }
    }
    backoff.reset();
}
