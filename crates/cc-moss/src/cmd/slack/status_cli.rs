#[allow(unused_imports)]
use super::*;

pub(super) fn cmd_status(as_json: bool) -> Result<()> {
    let state = effective_state_dir();
    let cfg_path = effective_config_path();
    let cfg = Config::load_from(&cfg_path).unwrap_or_default();
    let store = keychain::default_store();
    let status = compute_status(&state, &cfg, &*store);

    if as_json {
        println!("{}", serde_json::to_string_pretty(&status)?);
        return Ok(());
    }

    if status.keychain_locked {
        println!(
            "{}",
            tr!(
                "Slack: Keychain locked (unlock macOS login Keychain; saved tokens were kept).",
                "Slack：钥匙串已锁定（请在桌面会话解锁登录钥匙串；已保存凭据未被清除）。"
            )
        );
    } else if status.connected {
        let ws = status.workspace_name.as_deref().unwrap_or("-");
        let bot = status.bot_name.as_deref().unwrap_or("moss");
        println!(
            "{}",
            tr!(
                format!("Slack: connected to {ws} (@{bot})"),
                format!("Slack：已连接到 {ws}（@{bot}）")
            )
        );
    } else {
        println!("{}", tr!("Slack: not connected.", "Slack：未连接。"));
    }
    if let Some(owner_id) = &status.owner_user_id {
        let handle = status
            .owner_username
            .as_deref()
            .map(|u| format!("@{u} · {owner_id}"))
            .or_else(|| {
                status
                    .owner_display_name
                    .as_deref()
                    .map(|d| format!("{d} · {owner_id}"))
            })
            .unwrap_or_else(|| owner_id.clone());
        println!("Owner: {handle}");
    }
    if let Some(err) = &status.last_error {
        println!("Error: {err}");
    }
    Ok(())
}

pub(super) fn compute_status(state: &Path, cfg: &Config, store: &dyn SecretStore) -> SlackStatus {
    let mut status = slack::read_status(state).unwrap_or_default();
    status.schema = STATUS_SCHEMA;

    // Reconcile Owner ID with current config.toml; drop cached handle if ID changed or cleared.
    match cfg.slack.owner_user_id.as_deref() {
        Some(cfg_owner) => {
            if status.owner_user_id.as_deref() != Some(cfg_owner) {
                status.owner_user_id = Some(cfg_owner.to_string());
                status.owner_username = None;
                status.owner_display_name = None;
            }
        }
        None => {
            status.owner_user_id = None;
            status.owner_username = None;
            status.owner_display_name = None;
        }
    }

    let daemon_authoritative_connected = cfg.slack.enabled
        && status.connected
        && !status.keychain_locked
        && status
            .daemon_pid
            .is_some_and(|pid| pid > 0 && moss_core::proc::is_alive(pid, None))
        && status
            .updated_at_ms
            .is_some_and(|ts| ts > 0 && now_ms().saturating_sub(ts) <= 5 * 60 * 1000);

    match keychain::load_tokens(store) {
        Ok(_) => {
            status.keychain_locked = false;
            if !cfg.slack.enabled {
                status.connected = false;
            }
        }
        Err(SecretError::Locked) if daemon_authoritative_connected => {
            // Headless SSH CLI sessions on macOS cannot access the Aqua GUI
            // login Keychain (`exit 36`) even when the LaunchAgent daemon
            // running in the Aqua session is live and connected. Trust the
            // live daemon's fresh `slack-status.json` rather than clobbering
            // it with a false Keychain-locked error.
            status.keychain_locked = false;
        }
        Err(SecretError::Locked) => {
            // CRITICAL: preserve saved metadata & tokens; report locked explicitly.
            status.keychain_locked = true;
            status.connected = false;
            if status.last_error.is_none() {
                status.last_error = Some("macOS Keychain is locked (exit 36)".into());
            }
        }
        Err(SecretError::NotFound) => {
            status.keychain_locked = false;
            status.connected = false;
        }
        Err(SecretError::Io(msg)) => {
            status.keychain_locked = false;
            status.connected = false;
            status.last_error = Some(redact_text(&msg));
        }
    }

    enrich_slack_status(state, status)
}

pub(super) fn auth_file_scopes_hint(auth: &AuthTestResponse) -> Option<bool> {
    if auth.oauth_scopes.is_empty() {
        None
    } else {
        Some(auth.has_file_scopes())
    }
}

pub(super) fn enrich_slack_status_with_scopes(
    state: &Path,
    mut status: SlackStatus,
    authoritative_file_scopes: Option<bool>,
) -> SlackStatus {
    let home = moss::home_dir(state);
    status.pending_skill_proposals = skills_user::list_pending_proposals(&home)
        .map(|list| list.len())
        .unwrap_or(0);
    status.pending_step_up_count = StepUpStore::list_pending(state, now_ms())
        .map(|list| list.len())
        .unwrap_or(0);
    match authoritative_file_scopes {
        Some(ready) => {
            status.file_scopes_ready = ready;
        }
        None => {
            if !status.file_scopes_ready && status.bot_user_id.is_some() {
                if let Some(persisted) = slack::read_status(state) {
                    if persisted.bot_user_id.as_deref() == status.bot_user_id.as_deref() {
                        status.file_scopes_ready = persisted.file_scopes_ready;
                    }
                }
            }
        }
    }
    if (status.bot_display_name.is_none() || status.bot_avatar_file.is_none())
        && status.bot_user_id.is_some()
    {
        if let Some(persisted) = slack::read_status(state) {
            if persisted.bot_user_id.as_deref() == status.bot_user_id.as_deref() {
                if status.bot_display_name.is_none() {
                    status.bot_display_name = persisted.bot_display_name;
                }
                if status.bot_avatar_file.is_none() {
                    status.bot_avatar_file = persisted.bot_avatar_file;
                }
            }
        }
    }
    if status.bot_avatar_file.is_none() {
        if let Some((filename, _)) = slack::find_cached_bot_avatar(state) {
            status.bot_avatar_file = Some(filename);
        }
    }
    status.bot_avatar_path =
        slack::resolve_bot_avatar_path(state, status.bot_avatar_file.as_deref())
            .map(|p| p.to_string_lossy().into_owned());

    if let Some(owner_uid) = status.owner_user_id.clone() {
        if status.owner_display_name.is_none() || status.owner_username.is_none() {
            if let Ok(contacts) = moss_core::brain::contacts::list_contacts(
                &home,
                &moss_core::brain::CallerScope::OwnerPrivate,
            ) {
                if let Some(card) = contacts.into_iter().find(|c| c.user_id == owner_uid) {
                    if status.owner_display_name.is_none() {
                        status.owner_display_name = card.display_name;
                    }
                    if status.owner_username.is_none() {
                        status.owner_username = card.username;
                    }
                }
            }
        }
        status.owner_avatar_path = slack::find_cached_user_avatar(state, &owner_uid)
            .map(|(_, p)| p.to_string_lossy().into_owned());
    } else {
        status.owner_avatar_path = None;
    }

    status.sanitized()
}

pub(super) const DIRECTORY_MAX_USERS_PAGES: usize = 5;
pub(super) const DIRECTORY_MAX_CHANNELS_PAGES: usize = 5;
pub(super) const DIRECTORY_MAX_AVATAR_DOWNLOADS: usize = 32;
pub(super) const DIRECTORY_MAX_CONSECUTIVE_AVATAR_ERRORS: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub(super) struct DirectoryMember {
    pub(super) user_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) display_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) username: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) avatar_path: Option<String>,
    pub(super) is_owner: bool,
    pub(super) is_bot: bool,
    pub(super) is_whitelisted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub(super) struct DirectoryChannel {
    pub(super) channel_id: String,
    pub(super) name: String,
    pub(super) is_private: bool,
    pub(super) is_whitelisted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub(super) struct SlackDirectoryOutput {
    pub(super) schema: u32,
    pub(super) connected: bool,
    pub(super) refreshed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) workspace_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) bot_user_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) bot_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) bot_display_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) bot_avatar_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) owner_user_id: Option<String>,
    pub(super) members: Vec<DirectoryMember>,
    pub(super) channels: Vec<DirectoryChannel>,
}

pub(super) fn clean_directory_text(raw: Option<&str>) -> Option<String> {
    let s = raw?;
    let redacted = redact_text(s);
    let stripped: String = redacted.chars().filter(|c| !c.is_ascii_control()).collect();
    let cleaned = redact_text(&stripped);
    let trimmed = cleaned.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

pub(super) fn upsert_contact_lossless_direct(
    moss_home: &Path,
    user: &moss_core::slack::api::WorkspaceUser,
) -> Result<bool> {
    let existing = moss_core::brain::contacts::get_contact(
        moss_home,
        &user.id,
        &moss_core::brain::CallerScope::OwnerPrivate,
    )?;
    let desired_username = clean_directory_text(user.username.as_deref())
        .map(|u| u.trim_start_matches('@').trim().to_string())
        .filter(|u| !u.is_empty());
    let desired_display =
        clean_directory_text(user.display_name.as_deref().or(user.real_name.as_deref()));
    let desired_tz = clean_directory_text(user.timezone.as_deref());
    let desired_tz_offset = user.tz_offset;
    let desired_status_emoji = clean_directory_text(user.status_emoji.as_deref());
    let desired_status_text = clean_directory_text(user.status_text.as_deref());
    let clear_status = desired_status_emoji.is_none() && desired_status_text.is_none();
    let desired_role = if existing.as_ref().and_then(|c| c.role.as_ref()).is_some() {
        None
    } else {
        clean_directory_text(user.title.as_deref())
    };

    if let Some(ref ex) = existing {
        let username_same = desired_username.is_none() || ex.username == desired_username;
        let display_same = desired_display.is_none() || ex.display_name == desired_display;
        let tz_same = desired_tz.is_none() || ex.timezone == desired_tz;
        let tz_offset_same = desired_tz_offset.is_none() || ex.tz_offset_secs == desired_tz_offset;
        let status_same = if clear_status {
            ex.status_emoji.is_none() && ex.status_text.is_none()
        } else {
            (desired_status_emoji.is_none() || ex.status_emoji == desired_status_emoji)
                && (desired_status_text.is_none() || ex.status_text == desired_status_text)
        };
        if username_same
            && display_same
            && tz_same
            && tz_offset_same
            && status_same
            && desired_role.is_none()
        {
            return Ok(false);
        }
    }

    moss_core::brain::contacts::upsert_contact(
        moss_home,
        &moss_core::brain::ContactUpdate {
            user_id: user.id.clone(),
            username: desired_username,
            display_name: desired_display,
            role: desired_role,
            timezone: desired_tz,
            tz_offset_secs: desired_tz_offset,
            status_emoji: desired_status_emoji,
            status_text: desired_status_text,
            clear_status,
            preferences: None,
            last_seen_at: None,
            notes: None,
            private_notes: None,
            followed: None,
            ..Default::default()
        },
    )?;
    Ok(true)
}

pub(super) fn is_channel_active_for_bot_and_owner(
    state: &Path,
    cfg: &Config,
    channel_id: &str,
) -> bool {
    let Some(owner) = cfg
        .slack
        .owner_user_id
        .as_deref()
        .map(str::trim)
        .filter(|id| is_valid_slack_user_id(id))
    else {
        return false;
    };
    let Ok(Some(meta)) = moss_core::brain::channels::get_channel_meta(
        &moss::home_dir(state),
        channel_id,
        &moss_core::brain::CallerScope::OwnerPrivate,
    ) else {
        return false;
    };
    meta.is_member == Some(true) && meta.member_ids.iter().any(|u| u == owner)
}

pub(super) fn is_channel_speaker_authorized(
    state: &Path,
    cfg: &Config,
    channel_id: &str,
    user_id: &str,
) -> bool {
    let Some(owner) = cfg
        .slack
        .owner_user_id
        .as_deref()
        .map(str::trim)
        .filter(|id| is_valid_slack_user_id(id))
    else {
        return false;
    };
    let Ok(Some(meta)) = moss_core::brain::channels::get_channel_meta(
        &moss::home_dir(state),
        channel_id,
        &moss_core::brain::CallerScope::OwnerPrivate,
    ) else {
        return false;
    };
    if meta.is_member != Some(true) || !meta.member_ids.iter().any(|u| u == owner) {
        return false;
    }
    user_id == owner
        || meta.role_members.iter().any(|u| u == user_id)
        || meta.role_reviewers.iter().any(|u| u == user_id)
}

pub(super) fn upsert_channel_meta_if_changed_direct(
    moss_home: &Path,
    meta: &moss_core::brain::ChannelMeta,
) -> Result<bool> {
    let mut merged = meta.clone();
    if let Ok(Some(existing)) = moss_core::brain::channels::get_channel_meta(
        moss_home,
        &meta.channel_id,
        &moss_core::brain::CallerScope::OwnerPrivate,
    ) {
        // Always preserve Owner-configured channel RBAC roles across Slack directory syncs,
        // and preserve previously synced `member_ids` if this sync didn't fetch them.
        merged.role_members = existing.role_members.clone();
        merged.role_reviewers = existing.role_reviewers.clone();
        if merged.member_ids.is_empty() && !existing.member_ids.is_empty() {
            merged.member_ids = existing.member_ids.clone();
        }
        if existing.name == merged.name
            && existing.topic == merged.topic
            && existing.purpose == merged.purpose
            && existing.is_private == merged.is_private
            && existing.is_member == merged.is_member
            && existing.num_members == merged.num_members
            && existing.member_ids == merged.member_ids
        {
            return Ok(false);
        }
    }
    moss_core::brain::channels::upsert_channel_meta(moss_home, &merged)?;
    Ok(true)
}

pub(super) struct DirectoryRefreshResult {
    pub(super) refreshed: bool,
    pub(super) live_bot_ids: HashSet<String>,
}

pub(super) fn refresh_slack_directory_live(
    state: &Path,
    moss_home: &Path,
    cfg: &Config,
    api: &dyn SlackApi,
    bot_token: &str,
    effective_owner_uid: Option<&str>,
    bot_user_id: Option<&str>,
) -> DirectoryRefreshResult {
    let mut refreshed = false;
    let mut brain_dirty = false;
    let mut live_bot_ids = HashSet::new();
    let mut avatar_candidates: Vec<(String, String)> = Vec::new();

    if let Some(buid) = bot_user_id.filter(|s| !s.trim().is_empty()) {
        if slack::resolve_bot_avatar_path(state, None).is_none() {
            let _ = sync_bot_identity(state, api, bot_token, buid);
        }
    }

    // Bounded live `users.list` refresh.
    let mut user_cursor: Option<String> = None;
    for _ in 0..DIRECTORY_MAX_USERS_PAGES {
        let Ok(resp) = api.users_list(bot_token, user_cursor.as_deref()) else {
            break;
        };
        refreshed = true;
        for user in resp.members {
            if user.deleted || user.id.eq_ignore_ascii_case("USLACKBOT") {
                continue;
            }
            if moss_core::brain::validate_user_id(&user.id).is_err() {
                continue;
            }
            if user.is_bot {
                live_bot_ids.insert(user.id.clone());
                continue;
            }
            if let Some(url) = user
                .avatar_url
                .as_deref()
                .map(str::trim)
                .filter(|u| !u.is_empty())
            {
                avatar_candidates.push((user.id.clone(), url.to_string()));
            }
            if upsert_contact_lossless_direct(moss_home, &user).unwrap_or(false) {
                brain_dirty = true;
            }
        }
        match resp.next_cursor {
            Some(next) if user_cursor.as_deref() != Some(next.as_str()) => {
                user_cursor = Some(next);
            }
            _ => break,
        }
    }

    // Bounded live `conversations.list` refresh (public & private channels).
    let mut chan_cursor: Option<String> = None;
    let mut seen_channels = HashSet::new();
    let updated_at = rfc3339(now_ms());
    for _ in 0..DIRECTORY_MAX_CHANNELS_PAGES {
        let Ok(resp) = api.conversations_list(bot_token, chan_cursor.as_deref()) else {
            break;
        };
        refreshed = true;
        for summary in resp.channels {
            if !is_valid_slack_home_channel_id(&summary.id) {
                continue;
            }
            let member_ids = if summary.is_member == Some(true) {
                context::fetch_channel_members_bounded(
                    api,
                    bot_token,
                    &summary.id,
                    context::DEFAULT_CHANNEL_MEMBERS_MAX_PAGES,
                )
            } else {
                Vec::new()
            };
            let meta = moss_core::brain::ChannelMeta {
                channel_id: summary.id.clone(),
                name: summary.name.clone(),
                topic: summary.topic.clone(),
                purpose: summary.purpose.clone(),
                is_private: summary.is_private,
                is_member: summary.is_member,
                num_members: summary.num_members,
                member_ids,
                role_members: Vec::new(),
                role_reviewers: Vec::new(),
                updated_at: updated_at.clone(),
            };
            if upsert_channel_meta_if_changed_direct(moss_home, &meta).unwrap_or(false) {
                brain_dirty = true;
            }
            seen_channels.insert(summary.id);
        }
        match resp.next_cursor {
            Some(next) if chan_cursor.as_deref() != Some(next.as_str()) => {
                chan_cursor = Some(next);
            }
            _ => break,
        }
    }

    // Backfill whitelisted channels missing from `conversations.list` via `conversations.info`.
    for cid in &cfg.slack.allowed_channel_ids {
        if !seen_channels.contains(cid) && is_valid_slack_home_channel_id(cid) {
            if let Ok(info) = api.conversations_info(bot_token, cid) {
                refreshed = true;
                let member_ids = if info.is_member == Some(true) {
                    context::fetch_channel_members_bounded(
                        api,
                        bot_token,
                        &info.id,
                        context::DEFAULT_CHANNEL_MEMBERS_MAX_PAGES,
                    )
                } else {
                    Vec::new()
                };
                let meta = moss_core::brain::ChannelMeta {
                    channel_id: info.id,
                    name: info.name,
                    topic: info.topic,
                    purpose: info.purpose,
                    is_private: info.is_private,
                    is_member: info.is_member,
                    num_members: info.num_members,
                    member_ids,
                    role_members: Vec::new(),
                    role_reviewers: Vec::new(),
                    updated_at: updated_at.clone(),
                };
                if upsert_channel_meta_if_changed_direct(moss_home, &meta).unwrap_or(false) {
                    brain_dirty = true;
                }
            }
        }
    }

    if brain_dirty && moss_home.join("brain.db").is_file() {
        if let Ok(brain) = moss_core::brain::Brain::open(moss_home) {
            let _ = brain.reindex();
        }
    }

    // Prioritize Owner and whitelisted members when downloading missing avatars.
    avatar_candidates.sort_by(|(uid_a, _), (uid_b, _)| {
        let a_owner = effective_owner_uid == Some(uid_a.as_str());
        let b_owner = effective_owner_uid == Some(uid_b.as_str());
        let a_wl = cfg.slack.allowed_user_ids.iter().any(|u| u == uid_a);
        let b_wl = cfg.slack.allowed_user_ids.iter().any(|u| u == uid_b);
        b_owner
            .cmp(&a_owner)
            .then_with(|| b_wl.cmp(&a_wl))
            .then_with(|| uid_a.cmp(uid_b))
    });
    let mut seen_avatar_uids = HashSet::new();
    let mut attempted = 0usize;
    let mut consecutive_errors = 0usize;
    for (uid, url) in avatar_candidates {
        if attempted >= DIRECTORY_MAX_AVATAR_DOWNLOADS
            || consecutive_errors >= DIRECTORY_MAX_CONSECUTIVE_AVATAR_ERRORS
        {
            break;
        }
        if !seen_avatar_uids.insert(uid.clone()) {
            continue;
        }
        if !slack::user_avatar_needs_refresh(state, &uid, USER_AVATAR_REFRESH_TTL) {
            continue;
        }
        attempted += 1;
        match moss_core::slack::api::download_avatar_bytes(
            &url,
            moss_core::slack::api::BOT_AVATAR_MAX_BYTES,
        ) {
            Ok((bytes, ext)) => {
                consecutive_errors = 0;
                let _ = slack::save_user_avatar(state, &uid, ext, &bytes);
            }
            Err(_) => {
                consecutive_errors += 1;
            }
        }
    }

    DirectoryRefreshResult {
        refreshed,
        live_bot_ids,
    }
}

pub(super) fn build_directory(
    state: &Path,
    cfg: &Config,
    store: &dyn SecretStore,
    api_override: Option<&dyn SlackApi>,
    refresh: bool,
) -> SlackDirectoryOutput {
    let initial_status = compute_status(state, cfg, store);
    let moss_home = moss::home_dir(state);
    let cached_contacts = moss_core::brain::contacts::list_contacts(
        &moss_home,
        &moss_core::brain::CallerScope::OwnerPrivate,
    )
    .unwrap_or_default();
    let cached_channels = crate::cmd::web::api_knowledge_contacts::list_channel_metas(&moss_home);

    let effective_owner_initial = cfg
        .slack
        .owner_user_id
        .as_deref()
        .or(initial_status.owner_user_id.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let should_refresh = refresh || (cached_contacts.is_empty() && cached_channels.is_empty());
    let refresh_res = if should_refresh {
        match keychain::load_tokens(store) {
            Ok(tokens) => {
                let default_api;
                let api: &dyn SlackApi = match api_override {
                    Some(a) => a,
                    None => {
                        default_api = HttpSlackApi::from_env();
                        &default_api
                    }
                };
                refresh_slack_directory_live(
                    state,
                    &moss_home,
                    cfg,
                    api,
                    &tokens.bot_token,
                    effective_owner_initial.as_deref(),
                    initial_status.bot_user_id.as_deref(),
                )
            }
            Err(_) => DirectoryRefreshResult {
                refreshed: false,
                live_bot_ids: HashSet::new(),
            },
        }
    } else {
        DirectoryRefreshResult {
            refreshed: false,
            live_bot_ids: HashSet::new(),
        }
    };

    let status = if refresh_res.refreshed {
        compute_status(state, cfg, store)
    } else {
        initial_status
    };
    let effective_owner_uid = cfg
        .slack
        .owner_user_id
        .as_deref()
        .or(status.owner_user_id.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let contacts = if refresh_res.refreshed {
        moss_core::brain::contacts::list_contacts(
            &moss_home,
            &moss_core::brain::CallerScope::OwnerPrivate,
        )
        .unwrap_or_default()
    } else {
        cached_contacts
    };
    let channel_metas = if refresh_res.refreshed {
        crate::cmd::web::api_knowledge_contacts::list_channel_metas(&moss_home)
    } else {
        cached_channels
    };

    let mut members_by_id: HashMap<String, DirectoryMember> = HashMap::new();
    for card in &contacts {
        let is_owner = effective_owner_uid.as_deref() == Some(card.user_id.as_str());
        let is_bot = !is_owner
            && (refresh_res.live_bot_ids.contains(&card.user_id)
                || status.bot_user_id.as_deref() == Some(card.user_id.as_str())
                || crate::cmd::web::api_knowledge_contacts::detect_member_kind(card, is_owner)
                    == "agent");
        let is_whitelisted = is_owner
            || cfg
                .slack
                .allowed_user_ids
                .iter()
                .any(|u| u == &card.user_id);
        let avatar_path = slack::find_cached_user_avatar(state, &card.user_id)
            .map(|(_, p)| p.to_string_lossy().into_owned());
        let display_name = clean_directory_text(card.display_name.as_deref());
        let username = clean_directory_text(card.username.as_deref())
            .map(|u| u.trim_start_matches('@').trim().to_string())
            .filter(|u| !u.is_empty());

        members_by_id.insert(
            card.user_id.clone(),
            DirectoryMember {
                user_id: card.user_id.clone(),
                display_name,
                username,
                avatar_path,
                is_owner,
                is_bot,
                is_whitelisted,
            },
        );
    }

    if let Some(ref owner_uid) = effective_owner_uid {
        if is_valid_slack_user_id(owner_uid) && !members_by_id.contains_key(owner_uid) {
            members_by_id.insert(
                owner_uid.clone(),
                DirectoryMember {
                    user_id: owner_uid.clone(),
                    display_name: clean_directory_text(status.owner_display_name.as_deref()),
                    username: clean_directory_text(status.owner_username.as_deref())
                        .map(|u| u.trim_start_matches('@').trim().to_string())
                        .filter(|u| !u.is_empty()),
                    avatar_path: slack::find_cached_user_avatar(state, owner_uid)
                        .map(|(_, p)| p.to_string_lossy().into_owned()),
                    is_owner: true,
                    is_bot: false,
                    is_whitelisted: true,
                },
            );
        }
    }

    for uid in &cfg.slack.allowed_user_ids {
        if is_valid_slack_user_id(uid) && !members_by_id.contains_key(uid) {
            let is_owner = effective_owner_uid.as_deref() == Some(uid.as_str());
            let is_bot = !is_owner
                && (refresh_res.live_bot_ids.contains(uid)
                    || status.bot_user_id.as_deref() == Some(uid.as_str()));
            members_by_id.insert(
                uid.clone(),
                DirectoryMember {
                    user_id: uid.clone(),
                    display_name: None,
                    username: None,
                    avatar_path: slack::find_cached_user_avatar(state, uid)
                        .map(|(_, p)| p.to_string_lossy().into_owned()),
                    is_owner,
                    is_bot,
                    is_whitelisted: true,
                },
            );
        }
    }

    let mut members: Vec<DirectoryMember> = members_by_id.into_values().collect();
    members.sort_by(|a, b| {
        let label_a = a
            .display_name
            .as_deref()
            .or(a.username.as_deref())
            .unwrap_or(&a.user_id)
            .to_ascii_lowercase();
        let label_b = b
            .display_name
            .as_deref()
            .or(b.username.as_deref())
            .unwrap_or(&b.user_id)
            .to_ascii_lowercase();
        b.is_owner
            .cmp(&a.is_owner)
            .then_with(|| a.is_bot.cmp(&b.is_bot))
            .then_with(|| b.is_whitelisted.cmp(&a.is_whitelisted))
            .then_with(|| label_a.cmp(&label_b))
            .then_with(|| a.user_id.cmp(&b.user_id))
    });

    let mut channels_by_id: HashMap<String, DirectoryChannel> = HashMap::new();
    for meta in &channel_metas {
        if !is_valid_slack_home_channel_id(&meta.channel_id) {
            continue;
        }
        let name = clean_directory_text(Some(meta.name.trim().trim_start_matches('#')))
            .unwrap_or_else(|| meta.channel_id.clone());
        let is_whitelisted = cfg
            .slack
            .allowed_channel_ids
            .iter()
            .any(|c| c == &meta.channel_id);
        channels_by_id.insert(
            meta.channel_id.clone(),
            DirectoryChannel {
                channel_id: meta.channel_id.clone(),
                name,
                is_private: meta.is_private,
                is_whitelisted,
            },
        );
    }

    for cid in &cfg.slack.allowed_channel_ids {
        if is_valid_slack_home_channel_id(cid) && !channels_by_id.contains_key(cid) {
            channels_by_id.insert(
                cid.clone(),
                DirectoryChannel {
                    channel_id: cid.clone(),
                    name: cid.clone(),
                    is_private: cid.starts_with('G'),
                    is_whitelisted: true,
                },
            );
        }
    }

    if let Some(home_cid) = cfg.slack.home_channel_id.as_deref() {
        if is_valid_slack_home_channel_id(home_cid) && !channels_by_id.contains_key(home_cid) {
            channels_by_id.insert(
                home_cid.to_string(),
                DirectoryChannel {
                    channel_id: home_cid.to_string(),
                    name: home_cid.to_string(),
                    is_private: home_cid.starts_with('G'),
                    is_whitelisted: cfg.slack.allowed_channel_ids.iter().any(|c| c == home_cid),
                },
            );
        }
    }

    let mut channels: Vec<DirectoryChannel> = channels_by_id.into_values().collect();
    channels.sort_by(|a, b| {
        b.is_whitelisted
            .cmp(&a.is_whitelisted)
            .then_with(|| {
                a.name
                    .to_ascii_lowercase()
                    .cmp(&b.name.to_ascii_lowercase())
            })
            .then_with(|| a.channel_id.cmp(&b.channel_id))
    });

    SlackDirectoryOutput {
        schema: STATUS_SCHEMA,
        connected: status.connected,
        refreshed: refresh_res.refreshed,
        workspace_name: status.workspace_name,
        bot_user_id: status.bot_user_id,
        bot_name: status.bot_name,
        bot_display_name: status.bot_display_name,
        bot_avatar_path: status.bot_avatar_path,
        owner_user_id: effective_owner_uid,
        members,
        channels,
    }
}

pub(super) fn cmd_directory(refresh: bool, as_json: bool) -> Result<()> {
    let state = effective_state_dir();
    let cfg_path = effective_config_path();
    let cfg = Config::load_from(&cfg_path).unwrap_or_default();
    let store = keychain::default_store();
    let dir = build_directory(&state, &cfg, &*store, None, refresh);

    if as_json {
        println!("{}", serde_json::to_string_pretty(&dir)?);
        return Ok(());
    }

    let ws = dir.workspace_name.as_deref().unwrap_or("-");
    println!(
        "{}",
        tr!(
            format!(
                "Slack directory: {ws} ({} members, {} channels{})",
                dir.members.len(),
                dir.channels.len(),
                if dir.refreshed { ", refreshed" } else { "" }
            ),
            format!(
                "Slack 通讯录：{ws}（{} 名成员，{} 个频道{}）",
                dir.members.len(),
                dir.channels.len(),
                if dir.refreshed {
                    "，已实时刷新"
                } else {
                    ""
                }
            )
        )
    );
    if !dir.members.is_empty() {
        println!("{}", tr!("Members:", "成员："));
        for m in &dir.members {
            let label = match (m.display_name.as_deref(), m.username.as_deref()) {
                (Some(d), Some(u)) => format!("{d} (@{u})"),
                (Some(d), None) => d.to_string(),
                (None, Some(u)) => format!("@{u}"),
                (None, None) => m.user_id.clone(),
            };
            let mut tags = Vec::new();
            if m.is_owner {
                tags.push("owner");
            } else if m.is_whitelisted {
                tags.push("allowed");
            }
            if m.is_bot {
                tags.push("bot");
            }
            let tag_str = if tags.is_empty() {
                String::new()
            } else {
                format!(" [{}]", tags.join(", "))
            };
            println!("  - {label} · {}{tag_str}", m.user_id);
        }
    }
    if !dir.channels.is_empty() {
        println!("{}", tr!("Channels:", "频道："));
        for c in &dir.channels {
            let mut tags = Vec::new();
            if c.is_private {
                tags.push("private");
            }
            if c.is_whitelisted {
                tags.push("allowed");
            }
            let tag_str = if tags.is_empty() {
                String::new()
            } else {
                format!(" [{}]", tags.join(", "))
            };
            println!("  - #{} · {}{tag_str}", c.name, c.channel_id);
        }
    }
    Ok(())
}

#[cfg(test)]
mod status_cli_tests {
    use super::*;

    struct LockedStore;

    impl SecretStore for LockedStore {
        fn get(&self, _account: &str) -> Result<String, SecretError> {
            Err(SecretError::Locked)
        }

        fn set(&self, _account: &str, _secret: &str) -> Result<(), SecretError> {
            Err(SecretError::Locked)
        }

        fn delete(&self, _account: &str) -> Result<(), SecretError> {
            Err(SecretError::Locked)
        }
    }

    #[test]
    fn compute_status_trusts_live_daemon_over_headless_ssh_keychain_lock() {
        let tmp = tempfile::tempdir().unwrap();
        let state = tmp.path();
        let mut cfg = Config::default();
        cfg.slack.enabled = true;

        // 1. Live daemon with fresh `connected=true, keychain_locked=false`:
        // headless SSH `SecretError::Locked` must NOT clobber live connected status.
        let live = SlackStatus {
            connected: true,
            keychain_locked: false,
            daemon_pid: Some(std::process::id()),
            updated_at_ms: Some(now_ms()),
            ..Default::default()
        };
        slack::write_status(state, &live).unwrap();

        let computed = compute_status(state, &cfg, &LockedStore);
        assert!(computed.connected);
        assert!(!computed.keychain_locked);

        // 2. Stale / disconnected daemon: `SecretError::Locked` MUST be surfaced.
        let mut stale = live;
        stale.connected = false;
        slack::write_status(state, &stale).unwrap();

        let computed_stale = compute_status(state, &cfg, &LockedStore);
        assert!(!computed_stale.connected);
        assert!(computed_stale.keychain_locked);
    }
}
