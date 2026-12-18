#[allow(unused_imports)]
use super::*;

pub(super) enum OutboxAuthVerdict {
    Allowed,
    Rejected(String),
    Defer,
    DeferRateLimited(u64),
}

/// Poll atomic outboxes for Plane A OwnerMain (`<state>/moss/outbox/`) and all
/// active Plane B channel/peer-DM workers (`<state>/moss/workers/<cid>/outbox/`).
///
/// Returns `OutboxFlow::DeferBatch { retry_after_secs }` on HTTP 429 or transient
/// authorization deferral so the caller backs off exponentially before polling again.
#[allow(clippy::too_many_arguments)]
pub(super) fn flush_outbox(
    state: &Path,
    paths: &Paths,
    api: &dyn SlackApi,
    bot_token: &str,
    cfg: &Config,
    owner_dm_cache: &mut Option<(String, String)>,
    outbox_progress: &mut HashMap<String, OutboxPartialProgress>,
) -> OutboxFlow {
    let main_home = moss::home_dir(state);
    if let defer @ OutboxFlow::DeferBatch { .. } = process_outbox_home(
        state,
        &main_home,
        true,
        None,
        paths,
        api,
        bot_token,
        cfg,
        owner_dm_cache,
        outbox_progress,
    ) {
        return defer;
    }

    let workers_root = moss::home::workers_root_dir(state);
    if !std::fs::symlink_metadata(&workers_root).is_ok_and(|m| m.file_type().is_dir()) {
        return OutboxFlow::Continue;
    }
    let Ok(entries) = std::fs::read_dir(&workers_root) else {
        return OutboxFlow::Continue;
    };
    let mut worker_cids: Vec<String> = Vec::new();
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if !ft.is_dir() {
            continue;
        }
        let name = entry.file_name();
        let Some(cid) = name.to_str() else {
            continue;
        };
        if routing::validate_channel_id(cid).is_ok() {
            worker_cids.push(cid.to_string());
        }
    }
    worker_cids.sort();
    for cid in worker_cids {
        let Ok(worker_home) = moss::home::worker_home_dir(state, &cid) else {
            continue;
        };
        if let defer @ OutboxFlow::DeferBatch { .. } = process_outbox_home(
            state,
            &worker_home,
            false,
            Some(&cid),
            paths,
            api,
            bot_token,
            cfg,
            owner_dm_cache,
            outbox_progress,
        ) {
            return defer;
        }
    }
    OutboxFlow::Continue
}

#[allow(clippy::too_many_arguments)]
pub(super) fn authorize_outbox_target(
    is_owner_main: bool,
    worker_cid: Option<&str>,
    target_channel: &str,
    cfg: &Config,
    api: &dyn SlackApi,
    bot_token: &str,
    owner_dm_cache: &mut Option<(String, String)>,
    paths: &Paths,
) -> OutboxAuthVerdict {
    if routing::validate_channel_id(target_channel).is_err() {
        return OutboxAuthVerdict::Rejected("invalid target channel_id".into());
    }
    if !is_owner_main {
        let Some(cid) = worker_cid else {
            return OutboxAuthVerdict::Rejected("missing worker channel scope".into());
        };
        if target_channel != cid {
            return OutboxAuthVerdict::Rejected(format!(
                "worker outbox for {cid} cannot target cross-channel {target_channel}"
            ));
        }
        // Plane B workers may ONLY deliver to their own active shared channel —
        // NEVER to any DM (DMs are strictly Owner-only on Plane A).
        let state_root = paths.dir.parent();
        let rbac_active =
            state_root.is_some_and(|st| is_channel_active_for_bot_and_owner(st, cfg, cid));
        let allowed_channel = !cid.starts_with('D') && rbac_active;
        if !allowed_channel {
            return OutboxAuthVerdict::Rejected(format!(
                "channel {cid} is not an active authorized channel"
            ));
        }
        return OutboxAuthVerdict::Allowed;
    }

    let state_root = paths.dir.parent();
    if !target_channel.starts_with('D')
        && state_root.is_some_and(|st| is_channel_active_for_bot_and_owner(st, cfg, target_channel))
    {
        return OutboxAuthVerdict::Allowed;
    }

    if target_channel.starts_with('D') {
        if !cfg.slack.allow_dm {
            return OutboxAuthVerdict::Rejected(
                "DM uploads are disabled (allow_dm = false)".into(),
            );
        }
        let Some(owner_id) = cfg
            .slack
            .owner_user_id
            .as_deref()
            .map(str::trim)
            .filter(|s| is_valid_slack_user_id(s))
        else {
            return OutboxAuthVerdict::Rejected("owner_user_id is not configured".into());
        };
        let dm_channel = match owner_dm_cache {
            Some((cached_owner, ch)) if cached_owner == owner_id => ch.clone(),
            _ => match api.conversations_open(bot_token, owner_id) {
                Ok(resp) => {
                    *owner_dm_cache = Some((owner_id.to_string(), resp.channel_id.clone()));
                    resp.channel_id
                }
                Err(SlackApiError::RateLimited { retry_after_secs }) => {
                    log_daemon(
                        paths,
                        &format!(
                            "conversations.open rate-limited while verifying outbox DM target (retry after {retry_after_secs}s)"
                        ),
                    );
                    return OutboxAuthVerdict::DeferRateLimited(retry_after_secs);
                }
                Err(e) => {
                    log_daemon(
                        paths,
                        &format!("conversations.open failed while verifying outbox DM target: {e}"),
                    );
                    return OutboxAuthVerdict::Defer;
                }
            },
        };
        if dm_channel == target_channel {
            return OutboxAuthVerdict::Allowed;
        }
        return OutboxAuthVerdict::Rejected(format!(
            "DM channel {target_channel} does not match bound Owner DM"
        ));
    }

    OutboxAuthVerdict::Rejected(format!(
        "channel {target_channel} is not an active authorized channel"
    ))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn process_outbox_home(
    state: &Path,
    home: &Path,
    is_owner_main: bool,
    worker_cid: Option<&str>,
    paths: &Paths,
    api: &dyn SlackApi,
    bot_token: &str,
    cfg: &Config,
    owner_dm_cache: &mut Option<(String, String)>,
    outbox_progress: &mut HashMap<String, OutboxPartialProgress>,
) -> OutboxFlow {
    let pending = files::read_pending_outbox(home);
    if pending.is_empty() {
        return OutboxFlow::Continue;
    }
    for item in pending {
        match authorize_outbox_target(
            is_owner_main,
            worker_cid,
            &item.channel_id,
            cfg,
            api,
            bot_token,
            owner_dm_cache,
            paths,
        ) {
            OutboxAuthVerdict::Allowed => {}
            OutboxAuthVerdict::Defer => {
                return OutboxFlow::DeferBatch {
                    retry_after_secs: None,
                };
            }
            OutboxAuthVerdict::DeferRateLimited(retry_after_secs) => {
                return OutboxFlow::DeferBatch {
                    retry_after_secs: Some(retry_after_secs),
                };
            }
            OutboxAuthVerdict::Rejected(reason) => {
                log_daemon(
                    paths,
                    &format!("rejected outbox item {}: {reason}", item.id),
                );
                record_outbox_settlement(
                    home,
                    paths,
                    &item.id,
                    OutboxStatus::Rejected,
                    None,
                    None,
                    Some(&reason),
                );
                outbox_progress.remove(&item.id);
                continue;
            }
        }

        if let Some(ref ts) = item.thread_ts {
            if let Err(e) = routing::validate_thread_ts(ts) {
                let reason = format!("invalid outbox thread_ts: {e}");
                log_daemon(
                    paths,
                    &format!("rejected outbox item {}: {reason}", item.id),
                );
                record_outbox_settlement(
                    home,
                    paths,
                    &item.id,
                    OutboxStatus::Rejected,
                    None,
                    None,
                    Some(&reason),
                );
                outbox_progress.remove(&item.id);
                continue;
            }
        }

        // Raw or obfuscated `.svg`/`.svgz` files have zero preview in Slack (XSS blocked);
        // check both raw and post-sanitize forms and reject with an actionable error.
        if is_svg_any_form(&item.filename) || is_svg_any_form(&item.rel_path) {
            let msg =
                "raw .svg uploads are blocked (Slack shows no preview); rasterize to .png first";
            log_daemon(paths, &format!("rejected outbox item {}: {msg}", item.id));
            record_outbox_settlement(
                home,
                paths,
                &item.id,
                OutboxStatus::Rejected,
                None,
                None,
                Some(msg),
            );
            outbox_progress.remove(&item.id);
            continue;
        }

        let verified_path = match files::verify_outbox_file_path(home, &item.rel_path) {
            Ok(p) => p,
            Err(e) => {
                let reason = format!("outbox path verification failed: {e}");
                log_daemon(
                    paths,
                    &format!("rejected outbox item {}: {reason}", item.id),
                );
                record_outbox_settlement(
                    home,
                    paths,
                    &item.id,
                    OutboxStatus::Rejected,
                    None,
                    None,
                    Some(&reason),
                );
                outbox_progress.remove(&item.id);
                continue;
            }
        };

        let bytes = match read_verified_outbox_bytes(&verified_path) {
            Ok(b) => b,
            Err(e) => {
                let reason = format!("cannot read outbox file: {e}");
                log_daemon(
                    paths,
                    &format!("rejected outbox item {}: {reason}", item.id),
                );
                record_outbox_settlement(
                    home,
                    paths,
                    &item.id,
                    OutboxStatus::Rejected,
                    None,
                    None,
                    Some(&reason),
                );
                outbox_progress.remove(&item.id);
                continue;
            }
        };

        let flow = match item.mode {
            OutboxDeliveryMode::FileUpload => {
                execute_outbox_file_upload(state, home, paths, api, bot_token, &item, &bytes)
            }
            OutboxDeliveryMode::VisualBrief => execute_outbox_visual_brief(
                state,
                home,
                paths,
                api,
                bot_token,
                cfg,
                owner_dm_cache.as_ref(),
                &item,
                bytes,
                outbox_progress,
            ),
            OutboxDeliveryMode::CanvasOrMd => execute_outbox_canvas_or_md(
                state,
                home,
                paths,
                api,
                bot_token,
                cfg,
                owner_dm_cache.as_ref(),
                &item,
                bytes,
                outbox_progress,
            ),
            OutboxDeliveryMode::HtmlWithPreview => execute_outbox_html_with_preview(
                state,
                home,
                paths,
                api,
                bot_token,
                &item,
                &bytes,
                outbox_progress,
            ),
        };
        if let OutboxFlow::DeferBatch { retry_after_secs } = flow {
            return OutboxFlow::DeferBatch { retry_after_secs };
        }
        outbox_progress.remove(&item.id);
    }
    OutboxFlow::Continue
}

pub(super) enum OutboxFlow {
    Continue,
    DeferBatch { retry_after_secs: Option<u64> },
}

#[derive(Debug)]
pub(super) enum UploadExecError {
    Rejected(&'static str),
    Api(SlackApiError),
}

impl From<SlackApiError> for UploadExecError {
    fn from(err: SlackApiError) -> Self {
        Self::Api(err)
    }
}

pub(super) fn has_svg_extension(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    lower.ends_with(".svg") || lower.ends_with(".svgz")
}

pub(super) fn is_svg_any_form(name: &str) -> bool {
    if has_svg_extension(name) || has_svg_extension(&files::sanitize_filename(name)) {
        return true;
    }
    if let Some(base) = Path::new(name).file_name().and_then(|n| n.to_str()) {
        if has_svg_extension(base) || has_svg_extension(&files::sanitize_filename(base)) {
            return true;
        }
    }
    false
}

pub(super) fn has_allowed_raster_extension(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    lower.ends_with(".png")
        || lower.ends_with(".jpg")
        || lower.ends_with(".jpeg")
        || lower.ends_with(".webp")
}

pub(super) fn is_allowed_preview_filename(name: &str) -> bool {
    !is_svg_any_form(name)
        && has_allowed_raster_extension(name)
        && has_allowed_raster_extension(&files::sanitize_filename(name))
}

pub(super) fn post_missing_scope_hint(
    paths: &Paths,
    api: &dyn SlackApi,
    bot_token: &str,
    channel: &str,
    thread_ts: Option<&str>,
) {
    let hint = tr!(
        "File uploads aren't enabled for this Slack app yet — reinstall it once in Slack App settings so files can be attached.",
        "这个 Slack 应用还没开通文件上传权限，去 Slack App 设置页点一次重新安装后就能直接发附件了。"
    );
    let req = PostMessageRequest {
        channel: channel.to_string(),
        text: hint.to_string(),
        thread_ts: thread_ts.map(str::to_string),
        blocks: None,
    };
    if let Err(post_err) = api.chat_post_message(bot_token, &req) {
        log_daemon(
            paths,
            &format!("failed to post missing_scope fallback hint: {post_err}"),
        );
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn execute_outbox_file_upload(
    state: &Path,
    home: &Path,
    paths: &Paths,
    api: &dyn SlackApi,
    bot_token: &str,
    item: &OutboxItem,
    bytes: &[u8],
) -> OutboxFlow {
    match execute_outbox_three_step_upload(api, bot_token, item, bytes) {
        Ok(file_id) => {
            set_file_scopes_ready(state, true);
            record_outbox_settlement(
                home,
                paths,
                &item.id,
                OutboxStatus::Sent,
                Some(file_id),
                None,
                None,
            );
            OutboxFlow::Continue
        }
        Err(UploadExecError::Rejected(reason)) => {
            log_daemon(
                paths,
                &format!("rejected outbox upload {}: {reason}", item.id),
            );
            record_outbox_settlement(
                home,
                paths,
                &item.id,
                OutboxStatus::Rejected,
                None,
                None,
                Some(reason),
            );
            OutboxFlow::Continue
        }
        Err(UploadExecError::Api(e)) if e.is_missing_scope() => {
            set_file_scopes_ready(state, false);
            log_daemon(
                paths,
                &format!("outbox upload {} missing files:write scope: {e}", item.id),
            );
            record_outbox_settlement(
                home,
                paths,
                &item.id,
                OutboxStatus::MissingScope,
                None,
                None,
                Some(&e.to_string()),
            );
            post_missing_scope_hint(
                paths,
                api,
                bot_token,
                &item.channel_id,
                item.thread_ts.as_deref(),
            );
            OutboxFlow::Continue
        }
        Err(UploadExecError::Api(SlackApiError::RateLimited { retry_after_secs })) => {
            log_daemon(
                paths,
                &format!(
                    "outbox upload {} rate-limited (retry after {retry_after_secs}s); deferring",
                    item.id
                ),
            );
            OutboxFlow::DeferBatch {
                retry_after_secs: Some(retry_after_secs),
            }
        }
        Err(UploadExecError::Api(e)) => {
            log_daemon(paths, &format!("outbox upload {} failed: {e}", item.id));
            record_outbox_settlement(
                home,
                paths,
                &item.id,
                OutboxStatus::Failed,
                None,
                None,
                Some(&e.to_string()),
            );
            OutboxFlow::Continue
        }
    }
}

/// Resolve the Slack recipient `user_id` (`U...`) for granting Canvas access in a DM (`D...`).
/// Slack's `canvases.access.set` rejects `D...` channel IDs in `channel_ids` with
/// `invalid_arguments` and requires `user_ids` instead.
fn resolve_dm_canvas_recipient_user_id(
    channel_id: &str,
    cfg: &Config,
    owner_dm_cache: Option<&(String, String)>,
) -> Option<String> {
    if !channel_id.starts_with('D') {
        return None;
    }
    if let Some((cached_owner, cached_dm)) = owner_dm_cache {
        let uid = cached_owner.trim();
        if cached_dm == channel_id && is_valid_slack_user_id(uid) {
            return Some(uid.to_string());
        }
        // Cache knows Owner DM is a different channel — do not guess another DM's peer.
        if !cached_dm.is_empty() && cached_dm != channel_id {
            return None;
        }
    }
    cfg.slack
        .owner_user_id
        .as_deref()
        .map(str::trim)
        .filter(|id| is_valid_slack_user_id(id))
        .map(str::to_string)
}

/// Plan A Visual-First Markdown delivery: compiles Markdown to an editorial 2× Retina PNG
/// executive brief and uploads each page via `files.uploadV2`. When headless Chrome is
/// unavailable or rendering fails, logs a clear warning and seamlessly falls back to
/// [`execute_outbox_canvas_or_md`] (Canvas -> `.md` upload) with zero dropped deliveries.
#[allow(clippy::too_many_arguments)]
pub(super) fn execute_outbox_visual_brief(
    state: &Path,
    home: &Path,
    paths: &Paths,
    api: &dyn SlackApi,
    bot_token: &str,
    cfg: &Config,
    owner_dm_cache: Option<&(String, String)>,
    item: &OutboxItem,
    bytes: Vec<u8>,
    outbox_progress: &mut HashMap<String, OutboxPartialProgress>,
) -> OutboxFlow {
    let raw_md = match String::from_utf8(bytes) {
        Ok(s) => s,
        Err(_) => {
            let reason = "visual_brief outbox file is not valid UTF-8";
            log_daemon(
                paths,
                &format!("rejected outbox item {}: {reason}", item.id),
            );
            record_outbox_settlement(
                home,
                paths,
                &item.id,
                OutboxStatus::Rejected,
                None,
                None,
                Some(reason),
            );
            return OutboxFlow::Continue;
        }
    };

    let safe_filename = files::sanitize_filename(&item.filename);
    let title = if item.title.trim().is_empty() {
        safe_filename.clone()
    } else {
        item.title.clone()
    };
    let mut teaser = delivery::build_three_line_teaser(&raw_md, item.teaser.as_deref());
    if teaser.is_empty() {
        teaser = policy::sanitize_outbound(&title);
    }
    let mut safe_md = policy::sanitize_outbound(&raw_md);
    if !item.channel_id.starts_with('D') {
        teaser = policy::scrub_channel_leakage(&teaser);
        safe_md = policy::scrub_channel_leakage(&safe_md);
    }

    let brief_author =
        crate::cmd::web::api_overview_todos::resolve_bot_display_name(state, home, None);
    let png_pages = match moss_core::slack::visual_brief::render_markdown_to_png_pages_with_author(
        &title,
        &safe_md,
        moss_core::slack::visual_brief::RenderOptions::visual_brief(),
        Some(brief_author.as_str()),
    ) {
        Ok(pages) if !pages.is_empty() => pages,
        Ok(_) => {
            log_daemon(
                paths,
                &format!(
                    "visual_brief render returned 0 pages for {}; gracefully falling back to Canvas/Markdown",
                    item.id
                ),
            );
            return execute_outbox_canvas_or_md(
                state,
                home,
                paths,
                api,
                bot_token,
                cfg,
                owner_dm_cache,
                item,
                raw_md.into_bytes(),
                outbox_progress,
            );
        }
        Err(render_err) => {
            log_daemon(
                paths,
                &format!(
                    "visual_brief render unavailable for {} ({render_err}); gracefully falling back to Canvas/Markdown",
                    item.id
                ),
            );
            if moss_core::debug::should_record(moss_core::debug::DebugLevel::Warn, "slack") {
                moss_core::debug::DebugEvent::builder(
                    moss_core::debug::DebugLevel::Warn,
                    "slack",
                    "visual_brief_fallback",
                )
                .decision("fallback")
                .data(serde_json::json!({
                    "item_id": item.id,
                    "reason": render_err,
                }))
                .emit();
            }
            return execute_outbox_canvas_or_md(
                state,
                home,
                paths,
                api,
                bot_token,
                cfg,
                owner_dm_cache,
                item,
                raw_md.into_bytes(),
                outbox_progress,
            );
        }
    };

    let stem = visual_brief_png_stem(&safe_filename);
    let total = png_pages.len();
    let mut uploaded_ids: Vec<String> = Vec::with_capacity(total);

    for (idx, png_bytes) in png_pages.iter().enumerate() {
        let page_num = idx + 1;
        let png_filename = if total == 1 {
            format!("{stem}.png")
        } else {
            format!("{stem}-p{page_num}.png")
        };
        let png_title = if total == 1 {
            title.clone()
        } else {
            format!("{title} ({page_num}/{total})")
        };
        let comment = if idx == 0 {
            if teaser.trim().is_empty() {
                UploadComment::None
            } else {
                UploadComment::InitialComment(teaser.clone())
            }
        } else {
            UploadComment::InitialComment(format!("{title} ({page_num}/{total})"))
        };

        let mut upload_res = execute_three_step_upload_parts(
            api,
            bot_token,
            &item.channel_id,
            item.thread_ts.as_deref(),
            &png_filename,
            &png_title,
            None,
            comment.clone(),
            png_bytes,
        );

        // If a subsequent page in a multi-page brief hits a brief 429, honor Retry-After once
        // in place so page 1 is never duplicated on batch retry.
        if let Err(UploadExecError::Api(SlackApiError::RateLimited { retry_after_secs })) =
            upload_res
        {
            if !uploaded_ids.is_empty() && retry_after_secs <= 10 {
                std::thread::sleep(outbox_retry_delay(retry_after_secs));
                upload_res = execute_three_step_upload_parts(
                    api,
                    bot_token,
                    &item.channel_id,
                    item.thread_ts.as_deref(),
                    &png_filename,
                    &png_title,
                    None,
                    comment,
                    png_bytes,
                );
            }
        }

        match upload_res {
            Ok(fid) => {
                set_file_scopes_ready(state, true);
                uploaded_ids.push(fid);
            }
            Err(UploadExecError::Rejected(reason)) => {
                log_daemon(
                    paths,
                    &format!("rejected visual_brief upload {}: {reason}", item.id),
                );
                let partial = (!uploaded_ids.is_empty()).then(|| uploaded_ids.join(","));
                record_outbox_settlement(
                    home,
                    paths,
                    &item.id,
                    OutboxStatus::Rejected,
                    partial,
                    None,
                    Some(reason),
                );
                return OutboxFlow::Continue;
            }
            Err(UploadExecError::Api(e)) if e.is_missing_scope() => {
                set_file_scopes_ready(state, false);
                log_daemon(
                    paths,
                    &format!(
                        "visual_brief upload {} missing files:write scope: {e}; posting chunked fallback",
                        item.id
                    ),
                );
                if uploaded_ids.is_empty() {
                    for msg in format::render_reply_messages(
                        &safe_md,
                        format::SLACK_MARKDOWN_BLOCK_CHAR_LIMIT,
                    ) {
                        post_rendered_reply_chunk(
                            paths,
                            api,
                            bot_token,
                            &item.channel_id,
                            item.thread_ts.as_deref(),
                            msg,
                        );
                    }
                    post_missing_scope_hint(
                        paths,
                        api,
                        bot_token,
                        &item.channel_id,
                        item.thread_ts.as_deref(),
                    );
                }
                let partial = (!uploaded_ids.is_empty()).then(|| uploaded_ids.join(","));
                record_outbox_settlement(
                    home,
                    paths,
                    &item.id,
                    OutboxStatus::MissingScope,
                    partial,
                    None,
                    Some(&e.to_string()),
                );
                return OutboxFlow::Continue;
            }
            Err(UploadExecError::Api(SlackApiError::RateLimited { retry_after_secs })) => {
                log_daemon(
                    paths,
                    &format!(
                        "visual_brief upload {} rate-limited (retry after {retry_after_secs}s); deferring",
                        item.id
                    ),
                );
                if uploaded_ids.is_empty() {
                    return OutboxFlow::DeferBatch {
                        retry_after_secs: Some(retry_after_secs),
                    };
                }
                record_outbox_settlement(
                    home,
                    paths,
                    &item.id,
                    OutboxStatus::Failed,
                    Some(uploaded_ids.join(",")),
                    None,
                    Some(&format!(
                        "rate limited uploading visual_brief page {page_num}/{total}"
                    )),
                );
                return OutboxFlow::Continue;
            }
            Err(UploadExecError::Api(e)) => {
                log_daemon(
                    paths,
                    &format!("visual_brief upload {} failed: {e}", item.id),
                );
                let partial = (!uploaded_ids.is_empty()).then(|| uploaded_ids.join(","));
                record_outbox_settlement(
                    home,
                    paths,
                    &item.id,
                    OutboxStatus::Failed,
                    partial,
                    None,
                    Some(&e.to_string()),
                );
                return OutboxFlow::Continue;
            }
        }
    }

    record_outbox_settlement(
        home,
        paths,
        &item.id,
        OutboxStatus::Sent,
        Some(uploaded_ids.join(",")),
        None,
        None,
    );
    OutboxFlow::Continue
}

fn visual_brief_png_stem(safe_filename: &str) -> String {
    let trimmed = safe_filename.trim();
    let lower = trimmed.to_ascii_lowercase();
    let stripped = if lower.ends_with(".markdown") {
        &trimmed[..trimmed.len() - ".markdown".len()]
    } else if lower.ends_with(".md") {
        &trimmed[..trimmed.len() - ".md".len()]
    } else if lower.ends_with(".txt") {
        &trimmed[..trimmed.len() - ".txt".len()]
    } else {
        trimmed
    };
    let clean = files::sanitize_filename(stripped);
    let stem = clean.trim_matches(|c: char| c == '.' || c.is_whitespace());
    if stem.is_empty() || stem.eq_ignore_ascii_case("attachment.bin") {
        "brief".to_string()
    } else {
        stem.to_string()
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn execute_outbox_canvas_or_md(
    state: &Path,
    home: &Path,
    paths: &Paths,
    api: &dyn SlackApi,
    bot_token: &str,
    cfg: &Config,
    owner_dm_cache: Option<&(String, String)>,
    item: &OutboxItem,
    bytes: Vec<u8>,
    outbox_progress: &mut HashMap<String, OutboxPartialProgress>,
) -> OutboxFlow {
    let raw_md = match String::from_utf8(bytes) {
        Ok(s) => s,
        Err(_) => {
            let reason = "canvas_or_md outbox file is not valid UTF-8";
            log_daemon(
                paths,
                &format!("rejected outbox item {}: {reason}", item.id),
            );
            record_outbox_settlement(
                home,
                paths,
                &item.id,
                OutboxStatus::Rejected,
                None,
                None,
                Some(reason),
            );
            return OutboxFlow::Continue;
        }
    };

    let safe_filename = files::sanitize_filename(&item.filename);
    let title = if item.title.trim().is_empty() {
        safe_filename.clone()
    } else {
        item.title.clone()
    };
    let mut teaser = delivery::build_three_line_teaser(&raw_md, item.teaser.as_deref());
    if teaser.is_empty() {
        teaser = policy::sanitize_outbound(&title);
    }
    if !item.channel_id.starts_with('D') {
        teaser = policy::scrub_channel_leakage(&teaser);
    }

    let created = if let Some(existing) = outbox_progress
        .get(&item.id)
        .and_then(|p| p.created_canvas.clone())
    {
        existing
    } else {
        let sanitized_canvas = canvas::sanitize_canvas_markdown(&raw_md);
        match api.canvases_create(bot_token, &title, &sanitized_canvas.markdown) {
            Ok(created) => created,
            Err(SlackApiError::RateLimited { retry_after_secs }) => {
                log_daemon(
                    paths,
                    &format!(
                        "canvases.create for {} rate-limited (retry after {retry_after_secs}s); deferring",
                        item.id
                    ),
                );
                return OutboxFlow::DeferBatch {
                    retry_after_secs: Some(retry_after_secs),
                };
            }
            Err(e) if e.should_fallback_canvas_to_file() => {
                log_daemon(
                    paths,
                    &format!(
                        "canvases.create failed for {} ({e}); gracefully falling back to file upload",
                        item.id
                    ),
                );
                if moss_core::debug::should_record(moss_core::debug::DebugLevel::Warn, "slack") {
                    moss_core::debug::DebugEvent::builder(
                        moss_core::debug::DebugLevel::Warn,
                        "slack",
                        "canvas_fallback_to_file",
                    )
                    .decision("fallback")
                    .data(serde_json::json!({
                        "item_id": item.id,
                        "error": e.to_string(),
                        "has_mermaid": sanitized_canvas.has_mermaid,
                    }))
                    .emit();
                }
                return fallback_canvas_to_md_upload(
                    state, home, paths, api, bot_token, item, &raw_md, &title, &teaser,
                );
            }
            Err(e) => {
                log_daemon(paths, &format!("canvases.create {} failed: {e}", item.id));
                record_outbox_settlement(
                    home,
                    paths,
                    &item.id,
                    OutboxStatus::Failed,
                    None,
                    None,
                    Some(&e.to_string()),
                );
                return OutboxFlow::Continue;
            }
        }
    };

    let access_res = if item.channel_id.starts_with('D') {
        match resolve_dm_canvas_recipient_user_id(&item.channel_id, cfg, owner_dm_cache) {
            Some(recipient_uid) => api.canvases_access_set_users(
                bot_token,
                &created.canvas_id,
                std::slice::from_ref(&recipient_uid),
                "read",
            ),
            None => {
                log_daemon(
                    paths,
                    &format!(
                        "cannot resolve DM recipient user_id for canvas {}; falling back to .md upload",
                        item.id
                    ),
                );
                let flow = fallback_canvas_to_md_upload(
                    state, home, paths, api, bot_token, item, &raw_md, &title, &teaser,
                );
                if matches!(flow, OutboxFlow::DeferBatch { .. }) {
                    ensure_outbox_progress_slot(outbox_progress, &item.id).created_canvas =
                        Some(created);
                }
                return flow;
            }
        }
    } else {
        api.canvases_access_set(
            bot_token,
            &created.canvas_id,
            std::slice::from_ref(&item.channel_id),
            "read",
        )
    };

    match access_res {
        Ok(()) => {
            let canvas_ref = match created
                .url
                .as_deref()
                .map(str::trim)
                .filter(|u| !u.is_empty())
            {
                Some(url) => format!("[{title}]({url})"),
                None => tr!(format!("Canvas: **{title}**"), format!("画布：**{title}**")),
            };
            let summary_md = if teaser.is_empty() {
                canvas_ref
            } else {
                format!("{teaser}\n\n{canvas_ref}")
            };
            for msg in
                format::render_reply_messages(&summary_md, format::SLACK_MARKDOWN_BLOCK_CHAR_LIMIT)
            {
                post_rendered_reply_chunk(
                    paths,
                    api,
                    bot_token,
                    &item.channel_id,
                    item.thread_ts.as_deref(),
                    msg,
                );
            }
            record_outbox_settlement(
                home,
                paths,
                &item.id,
                OutboxStatus::Sent,
                None,
                Some(created.canvas_id),
                None,
            );
            OutboxFlow::Continue
        }
        Err(access_err) if access_err.is_canvas_unavailable() => {
            log_daemon(
                paths,
                &format!(
                    "canvases.access.set unavailable for {} ({access_err}); falling back to .md upload",
                    item.id
                ),
            );
            let flow = fallback_canvas_to_md_upload(
                state, home, paths, api, bot_token, item, &raw_md, &title, &teaser,
            );
            if matches!(flow, OutboxFlow::DeferBatch { .. }) {
                ensure_outbox_progress_slot(outbox_progress, &item.id).created_canvas =
                    Some(created);
            }
            flow
        }
        Err(SlackApiError::RateLimited { retry_after_secs }) => {
            log_daemon(
                paths,
                &format!(
                    "canvases.access.set for {} rate-limited (retry after {retry_after_secs}s); deferring without recreating canvas",
                    item.id
                ),
            );
            ensure_outbox_progress_slot(outbox_progress, &item.id).created_canvas = Some(created);
            OutboxFlow::DeferBatch {
                retry_after_secs: Some(retry_after_secs),
            }
        }
        Err(access_err) => {
            log_daemon(
                paths,
                &format!(
                    "canvases.access.set failed for {} ({access_err}); falling back to .md upload",
                    item.id
                ),
            );
            let flow = fallback_canvas_to_md_upload(
                state, home, paths, api, bot_token, item, &raw_md, &title, &teaser,
            );
            if matches!(flow, OutboxFlow::DeferBatch { .. }) {
                ensure_outbox_progress_slot(outbox_progress, &item.id).created_canvas =
                    Some(created);
            }
            flow
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn fallback_canvas_to_md_upload(
    state: &Path,
    home: &Path,
    paths: &Paths,
    api: &dyn SlackApi,
    bot_token: &str,
    item: &OutboxItem,
    raw_md: &str,
    title: &str,
    teaser: &str,
) -> OutboxFlow {
    let safe_md = policy::sanitize_outbound(raw_md);
    let safe_md = if !item.channel_id.starts_with('D') {
        policy::scrub_channel_leakage(&safe_md)
    } else {
        safe_md
    };
    let safe_filename = files::sanitize_filename(&item.filename);
    let snippet_type = item.snippet_type.as_deref().or(Some("markdown"));
    let comment = if teaser.trim().is_empty() {
        UploadComment::None
    } else {
        UploadComment::InitialComment(teaser.to_string())
    };

    match execute_three_step_upload_parts(
        api,
        bot_token,
        &item.channel_id,
        item.thread_ts.as_deref(),
        &safe_filename,
        title,
        snippet_type,
        comment,
        safe_md.as_bytes(),
    ) {
        Ok(file_id) => {
            set_file_scopes_ready(state, true);
            record_outbox_settlement(
                home,
                paths,
                &item.id,
                OutboxStatus::Sent,
                Some(file_id),
                None,
                None,
            );
            OutboxFlow::Continue
        }
        Err(UploadExecError::Rejected(reason)) => {
            log_daemon(
                paths,
                &format!("rejected canvas fallback upload {}: {reason}", item.id),
            );
            record_outbox_settlement(
                home,
                paths,
                &item.id,
                OutboxStatus::Rejected,
                None,
                None,
                Some(reason),
            );
            OutboxFlow::Continue
        }
        Err(UploadExecError::Api(e)) if e.is_missing_scope() => {
            set_file_scopes_ready(state, false);
            log_daemon(
                paths,
                &format!(
                    "canvas fallback .md upload {} missing files:write scope: {e}; posting chunked fallback",
                    item.id
                ),
            );
            for msg in
                format::render_reply_messages(&safe_md, format::SLACK_MARKDOWN_BLOCK_CHAR_LIMIT)
            {
                post_rendered_reply_chunk(
                    paths,
                    api,
                    bot_token,
                    &item.channel_id,
                    item.thread_ts.as_deref(),
                    msg,
                );
            }
            post_missing_scope_hint(
                paths,
                api,
                bot_token,
                &item.channel_id,
                item.thread_ts.as_deref(),
            );
            record_outbox_settlement(
                home,
                paths,
                &item.id,
                OutboxStatus::MissingScope,
                None,
                None,
                Some(&e.to_string()),
            );
            OutboxFlow::Continue
        }
        Err(UploadExecError::Api(SlackApiError::RateLimited { retry_after_secs })) => {
            log_daemon(
                paths,
                &format!(
                    "canvas fallback .md upload {} rate-limited (retry after {retry_after_secs}s); deferring",
                    item.id
                ),
            );
            OutboxFlow::DeferBatch {
                retry_after_secs: Some(retry_after_secs),
            }
        }
        Err(UploadExecError::Api(e)) => {
            log_daemon(
                paths,
                &format!("canvas fallback .md upload {} failed: {e}", item.id),
            );
            record_outbox_settlement(
                home,
                paths,
                &item.id,
                OutboxStatus::Failed,
                None,
                None,
                Some(&e.to_string()),
            );
            OutboxFlow::Continue
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn execute_outbox_html_with_preview(
    state: &Path,
    home: &Path,
    paths: &Paths,
    api: &dyn SlackApi,
    bot_token: &str,
    item: &OutboxItem,
    html_bytes: &[u8],
    outbox_progress: &mut HashMap<String, OutboxPartialProgress>,
) -> OutboxFlow {
    let safe_html_name = files::sanitize_filename(&item.filename);
    let title = if item.title.trim().is_empty() {
        safe_html_name.clone()
    } else {
        item.title.clone()
    };
    let teaser = item
        .teaser
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(policy::sanitize_outbound)
        .unwrap_or_else(|| {
            policy::sanitize_outbound(&tr!(
                format!("Interactive HTML report: {title}"),
                format!("交互式 HTML 页面：{title}")
            ))
        });
    let teaser = if !item.channel_id.starts_with('D') {
        policy::scrub_channel_leakage(&teaser)
    } else {
        teaser
    };
    let browser_hint = tr!(
        "Download the .html file and open it in a browser for the interactive view.",
        "下载 .html 附件并用浏览器打开，可查看完整交互页面。"
    );

    if let Some(ref prev_rel) = item.preview_rel_path {
        let raw_prev_base = Path::new(prev_rel)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(prev_rel);
        if is_svg_any_form(prev_rel) || !is_allowed_preview_filename(raw_prev_base) {
            let reason =
                "preview image must be a raster image (.png/.jpg/.jpeg/.webp); raw .svg is blocked";
            log_daemon(
                paths,
                &format!("rejected outbox item {}: {reason}", item.id),
            );
            record_outbox_settlement(
                home,
                paths,
                &item.id,
                OutboxStatus::Rejected,
                None,
                None,
                Some(reason),
            );
            return OutboxFlow::Continue;
        }

        let preview_fid = if let Some(existing_fid) = outbox_progress
            .get(&item.id)
            .and_then(|p| p.uploaded_preview_id.clone())
        {
            existing_fid
        } else {
            let verified_preview = match files::verify_outbox_file_path(home, prev_rel) {
                Ok(p) => p,
                Err(e) => {
                    let reason = format!("outbox preview path verification failed: {e}");
                    log_daemon(
                        paths,
                        &format!("rejected outbox item {}: {reason}", item.id),
                    );
                    record_outbox_settlement(
                        home,
                        paths,
                        &item.id,
                        OutboxStatus::Rejected,
                        None,
                        None,
                        Some(&reason),
                    );
                    return OutboxFlow::Continue;
                }
            };
            let preview_name = derive_preview_upload_filename(&verified_preview);
            if !is_allowed_preview_filename(&preview_name) {
                let reason =
                    "preview image must be a raster image (.png/.jpg/.jpeg/.webp); raw .svg is blocked";
                log_daemon(
                    paths,
                    &format!("rejected outbox item {}: {reason}", item.id),
                );
                record_outbox_settlement(
                    home,
                    paths,
                    &item.id,
                    OutboxStatus::Rejected,
                    None,
                    None,
                    Some(reason),
                );
                return OutboxFlow::Continue;
            }
            let preview_bytes = match read_verified_outbox_bytes(&verified_preview) {
                Ok(b) => b,
                Err(e) => {
                    let reason = format!("cannot read outbox preview image: {e}");
                    log_daemon(
                        paths,
                        &format!("rejected outbox item {}: {reason}", item.id),
                    );
                    record_outbox_settlement(
                        home,
                        paths,
                        &item.id,
                        OutboxStatus::Rejected,
                        None,
                        None,
                        Some(&reason),
                    );
                    return OutboxFlow::Continue;
                }
            };
            let preview_title = tr!(format!("{title} (preview)"), format!("{title}（预览）"));

            match execute_three_step_upload_parts(
                api,
                bot_token,
                &item.channel_id,
                item.thread_ts.as_deref(),
                &preview_name,
                &preview_title,
                None,
                UploadComment::InitialComment(teaser.clone()),
                &preview_bytes,
            ) {
                Ok(fid) => {
                    set_file_scopes_ready(state, true);
                    fid
                }
                Err(UploadExecError::Rejected(reason)) => {
                    log_daemon(
                        paths,
                        &format!("rejected html preview upload {}: {reason}", item.id),
                    );
                    record_outbox_settlement(
                        home,
                        paths,
                        &item.id,
                        OutboxStatus::Rejected,
                        None,
                        None,
                        Some(reason),
                    );
                    return OutboxFlow::Continue;
                }
                Err(UploadExecError::Api(e)) if e.is_missing_scope() => {
                    set_file_scopes_ready(state, false);
                    log_daemon(
                        paths,
                        &format!(
                            "html preview upload {} missing files:write scope: {e}",
                            item.id
                        ),
                    );
                    record_outbox_settlement(
                        home,
                        paths,
                        &item.id,
                        OutboxStatus::MissingScope,
                        None,
                        None,
                        Some(&e.to_string()),
                    );
                    post_missing_scope_hint(
                        paths,
                        api,
                        bot_token,
                        &item.channel_id,
                        item.thread_ts.as_deref(),
                    );
                    return OutboxFlow::Continue;
                }
                Err(UploadExecError::Api(SlackApiError::RateLimited { retry_after_secs })) => {
                    log_daemon(
                        paths,
                        &format!(
                            "html preview upload {} rate-limited (retry after {retry_after_secs}s); deferring",
                            item.id
                        ),
                    );
                    return OutboxFlow::DeferBatch {
                        retry_after_secs: Some(retry_after_secs),
                    };
                }
                Err(UploadExecError::Api(e)) => {
                    log_daemon(
                        paths,
                        &format!("html preview upload {} failed: {e}", item.id),
                    );
                    record_outbox_settlement(
                        home,
                        paths,
                        &item.id,
                        OutboxStatus::Failed,
                        None,
                        None,
                        Some(&e.to_string()),
                    );
                    return OutboxFlow::Continue;
                }
            }
        };

        match execute_three_step_upload_parts(
            api,
            bot_token,
            &item.channel_id,
            item.thread_ts.as_deref(),
            &safe_html_name,
            &title,
            item.snippet_type.as_deref().or(Some("html")),
            UploadComment::InitialComment(browser_hint.to_string()),
            html_bytes,
        ) {
            Ok(html_fid) => {
                set_file_scopes_ready(state, true);
                record_outbox_settlement(
                    home,
                    paths,
                    &item.id,
                    OutboxStatus::Sent,
                    Some(format!("{preview_fid},{html_fid}")),
                    None,
                    None,
                );
                OutboxFlow::Continue
            }
            Err(UploadExecError::Rejected(reason)) => {
                log_daemon(
                    paths,
                    &format!("rejected html attachment upload {}: {reason}", item.id),
                );
                record_outbox_settlement(
                    home,
                    paths,
                    &item.id,
                    OutboxStatus::Rejected,
                    Some(preview_fid),
                    None,
                    Some(reason),
                );
                OutboxFlow::Continue
            }
            Err(UploadExecError::Api(e)) if e.is_missing_scope() => {
                set_file_scopes_ready(state, false);
                record_outbox_settlement(
                    home,
                    paths,
                    &item.id,
                    OutboxStatus::MissingScope,
                    Some(preview_fid),
                    None,
                    Some(&e.to_string()),
                );
                post_missing_scope_hint(
                    paths,
                    api,
                    bot_token,
                    &item.channel_id,
                    item.thread_ts.as_deref(),
                );
                OutboxFlow::Continue
            }
            Err(UploadExecError::Api(SlackApiError::RateLimited { retry_after_secs })) => {
                log_daemon(
                    paths,
                    &format!(
                        "html attachment upload {} rate-limited (retry after {retry_after_secs}s); deferring without re-uploading preview",
                        item.id
                    ),
                );
                ensure_outbox_progress_slot(outbox_progress, &item.id).uploaded_preview_id =
                    Some(preview_fid);
                OutboxFlow::DeferBatch {
                    retry_after_secs: Some(retry_after_secs),
                }
            }
            Err(UploadExecError::Api(e)) => {
                log_daemon(
                    paths,
                    &format!("html attachment upload {} failed: {e}", item.id),
                );
                record_outbox_settlement(
                    home,
                    paths,
                    &item.id,
                    OutboxStatus::Failed,
                    Some(preview_fid),
                    None,
                    Some(&e.to_string()),
                );
                OutboxFlow::Continue
            }
        }
    } else {
        let combined = format!("{teaser}\n\n{browser_hint}");
        match execute_three_step_upload_parts(
            api,
            bot_token,
            &item.channel_id,
            item.thread_ts.as_deref(),
            &safe_html_name,
            &title,
            item.snippet_type.as_deref().or(Some("html")),
            UploadComment::InitialComment(combined),
            html_bytes,
        ) {
            Ok(html_fid) => {
                set_file_scopes_ready(state, true);
                record_outbox_settlement(
                    home,
                    paths,
                    &item.id,
                    OutboxStatus::Sent,
                    Some(html_fid),
                    None,
                    None,
                );
                OutboxFlow::Continue
            }
            Err(UploadExecError::Rejected(reason)) => {
                log_daemon(
                    paths,
                    &format!("rejected html upload {}: {reason}", item.id),
                );
                record_outbox_settlement(
                    home,
                    paths,
                    &item.id,
                    OutboxStatus::Rejected,
                    None,
                    None,
                    Some(reason),
                );
                OutboxFlow::Continue
            }
            Err(UploadExecError::Api(e)) if e.is_missing_scope() => {
                set_file_scopes_ready(state, false);
                log_daemon(
                    paths,
                    &format!("html upload {} missing files:write scope: {e}", item.id),
                );
                record_outbox_settlement(
                    home,
                    paths,
                    &item.id,
                    OutboxStatus::MissingScope,
                    None,
                    None,
                    Some(&e.to_string()),
                );
                post_missing_scope_hint(
                    paths,
                    api,
                    bot_token,
                    &item.channel_id,
                    item.thread_ts.as_deref(),
                );
                OutboxFlow::Continue
            }
            Err(UploadExecError::Api(SlackApiError::RateLimited { retry_after_secs })) => {
                log_daemon(
                    paths,
                    &format!(
                        "html upload {} rate-limited (retry after {retry_after_secs}s); deferring",
                        item.id
                    ),
                );
                OutboxFlow::DeferBatch {
                    retry_after_secs: Some(retry_after_secs),
                }
            }
            Err(UploadExecError::Api(e)) => {
                log_daemon(paths, &format!("html upload {} failed: {e}", item.id));
                record_outbox_settlement(
                    home,
                    paths,
                    &item.id,
                    OutboxStatus::Failed,
                    None,
                    None,
                    Some(&e.to_string()),
                );
                OutboxFlow::Continue
            }
        }
    }
}

pub(super) fn derive_preview_upload_filename(path: &Path) -> String {
    let raw = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("preview.png");
    let stripped = raw
        .split_once("-preview-")
        .map(|(_, tail)| tail)
        .filter(|tail| !tail.is_empty())
        .unwrap_or(raw);
    files::sanitize_filename(stripped)
}

pub(super) fn read_verified_outbox_bytes(path: &Path) -> Result<Vec<u8>> {
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)?;
    let meta = file.metadata()?;
    if !meta.file_type().is_file() {
        bail!("outbox path is not a regular file");
    }
    if meta.len() == 0 {
        bail!("outbox file is empty");
    }
    if meta.len() > files::OUTBOX_MAX_UPLOAD_BYTES as u64 {
        bail!("outbox file exceeds 25 MiB limit");
    }
    let mut buf = Vec::with_capacity(meta.len() as usize);
    file.take((files::OUTBOX_MAX_UPLOAD_BYTES as u64) + 1)
        .read_to_end(&mut buf)?;
    if buf.is_empty() {
        bail!("outbox file is empty");
    }
    if buf.len() > files::OUTBOX_MAX_UPLOAD_BYTES {
        bail!("outbox file exceeds 25 MiB limit");
    }
    Ok(buf)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn execute_three_step_upload_parts(
    api: &dyn SlackApi,
    bot_token: &str,
    channel_id: &str,
    thread_ts: Option<&str>,
    filename: &str,
    title: &str,
    snippet_type: Option<&str>,
    comment: UploadComment,
    bytes: &[u8],
) -> Result<String, UploadExecError> {
    if is_svg_any_form(filename) {
        return Err(UploadExecError::Rejected("raw .svg/.svgz upload blocked"));
    }
    let safe_filename = files::sanitize_filename(filename);
    if is_svg_any_form(&safe_filename) {
        return Err(UploadExecError::Rejected("raw .svg/.svgz upload blocked"));
    }
    // Step 1: request external presigned upload URL (form-urlencoded + Bearer).
    let url_resp =
        api.files_get_upload_url_external(bot_token, &safe_filename, bytes.len(), snippet_type)?;
    // Step 2: POST raw bytes to presigned URL (ZERO Authorization header).
    api.upload_bytes_to_external_url(&url_resp.upload_url, bytes)?;
    // Step 3: complete upload and share to target channel/thread (JSON + Bearer).
    let resolved_title = if title.trim().is_empty() {
        safe_filename
    } else {
        title.to_string()
    };
    let done = api.files_complete_upload_external(
        bot_token,
        &CompleteUploadRequest {
            files: vec![CompleteUploadFile {
                id: url_resp.file_id.clone(),
                title: resolved_title,
            }],
            channel_id: channel_id.to_string(),
            thread_ts: thread_ts.map(str::to_string),
            comment,
        },
    )?;
    Ok(done.file_ids.into_iter().next().unwrap_or(url_resp.file_id))
}

pub(super) fn execute_outbox_three_step_upload(
    api: &dyn SlackApi,
    bot_token: &str,
    item: &OutboxItem,
    bytes: &[u8],
) -> Result<String, UploadExecError> {
    let comment = item
        .initial_comment
        .as_deref()
        .or(item.teaser.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| UploadComment::InitialComment(s.to_string()))
        .unwrap_or(UploadComment::None);
    execute_three_step_upload_parts(
        api,
        bot_token,
        &item.channel_id,
        item.thread_ts.as_deref(),
        &item.filename,
        &item.title,
        item.snippet_type.as_deref(),
        comment,
        bytes,
    )
}

pub(super) fn record_outbox_settlement(
    home: &Path,
    paths: &Paths,
    id: &str,
    status: OutboxStatus,
    slack_file_id: Option<String>,
    canvas_id: Option<String>,
    error: Option<&str>,
) {
    if let Some(err) = error {
        moss_core::debug::DebugEvent::builder(
            moss_core::debug::DebugLevel::Error,
            "slack",
            "outbox_delivery_failed",
        )
        .trace_id(id)
        .decision("fail")
        .reason(err)
        .emit();
    }
    let res = OutboxResult {
        schema: files::OUTBOX_SCHEMA,
        id: id.to_string(),
        status,
        completed_at: rfc3339(now_ms()),
        slack_file_id,
        canvas_id,
        error: error.map(str::to_string),
    };
    if let Err(e) = files::record_outbox_result(home, &res) {
        log_daemon(
            paths,
            &format!("failed to record outbox result for {id}: {e}"),
        );
    }
}
