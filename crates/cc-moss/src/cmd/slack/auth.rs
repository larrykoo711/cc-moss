#[allow(unused_imports)]
use super::*;

/// Best-effort fetch of the bot's own display name and avatar image via `users.info`.
/// Downloads and caches the avatar under `<state>/daemon/bot-avatar.<ext>` (`0o600`, ≤ 2 MiB)
/// without sending any `Authorization` header to external CDN hosts. Never fails the caller.
pub(super) fn sync_bot_identity(
    state: &Path,
    api: &dyn SlackApi,
    bot_token: &str,
    bot_user_id: &str,
) -> (Option<String>, Option<String>) {
    let existing_avatar = slack::find_cached_bot_avatar(state).map(|(f, _)| f);
    if bot_user_id.trim().is_empty() {
        return (None, existing_avatar);
    }
    let Ok(info) = api.users_info(bot_token, bot_user_id) else {
        return (None, existing_avatar);
    };
    let display_name = info.display_name.or(info.real_name).or(info.username);
    if let Some(ref name) = display_name {
        let _ = crate::cmd::moss::sync_persona_identity_with_slack(
            state,
            &moss::home_dir(state),
            name,
            false,
        );
    }
    let avatar_file = match info.avatar_url.as_deref() {
        Some(url) => {
            match moss_core::slack::api::download_avatar_bytes(
                url,
                moss_core::slack::api::BOT_AVATAR_MAX_BYTES,
            ) {
                Ok((bytes, ext)) => slack::save_bot_avatar(state, ext, &bytes)
                    .ok()
                    .or(existing_avatar),
                Err(_) => existing_avatar,
            }
        }
        None => existing_avatar,
    };
    (display_name, avatar_file)
}

/// Hard cap on Slack member avatars downloaded in a single background refresh pass.
pub(super) const MAX_AVATAR_SYNC_PER_PASS: usize = 64;
/// Refresh cached Slack member avatars at most once every 24 hours.
pub(super) const USER_AVATAR_REFRESH_TTL: Duration = Duration::from_secs(24 * 60 * 60);

static USER_AVATAR_SYNC_IN_FLIGHT: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Best-effort non-blocking background cache of Slack member avatars under
/// `<state>/daemon/avatars/<user_id>.<ext>`. Never sends `Authorization` headers to
/// Slack CDN hosts, skips avatars cached within 24 hours, and guarantees at most one
/// background worker runs at a time.
pub(super) fn spawn_contact_avatar_cache_sync(state: &Path, entries: Vec<(String, String)>) {
    if entries.is_empty() {
        return;
    }
    if USER_AVATAR_SYNC_IN_FLIGHT
        .compare_exchange(
            false,
            true,
            std::sync::atomic::Ordering::AcqRel,
            std::sync::atomic::Ordering::Acquire,
        )
        .is_err()
    {
        return;
    }
    let state_dir = state.to_path_buf();
    let spawned = std::thread::Builder::new()
        .name("moss-avatar-sync".into())
        .spawn(move || {
            for (uid, url) in entries.into_iter().take(MAX_AVATAR_SYNC_PER_PASS) {
                if !slack::user_avatar_needs_refresh(&state_dir, &uid, USER_AVATAR_REFRESH_TTL) {
                    continue;
                }
                if let Ok((bytes, ext)) = moss_core::slack::api::download_avatar_bytes(
                    &url,
                    moss_core::slack::api::BOT_AVATAR_MAX_BYTES,
                ) {
                    let _ = slack::save_user_avatar(&state_dir, &uid, ext, &bytes);
                }
            }
            USER_AVATAR_SYNC_IN_FLIGHT.store(false, std::sync::atomic::Ordering::Release);
        });
    if spawned.is_err() {
        USER_AVATAR_SYNC_IN_FLIGHT.store(false, std::sync::atomic::Ordering::Release);
    }
}

pub(super) fn enrich_slack_status(state: &Path, status: SlackStatus) -> SlackStatus {
    enrich_slack_status_with_scopes(state, status, None)
}

pub(super) fn set_file_scopes_ready(state: &Path, ready: bool) {
    let Some(mut status) = slack::read_status(state) else {
        return;
    };
    if status.file_scopes_ready == ready {
        return;
    }
    status.file_scopes_ready = ready;
    let status = enrich_slack_status_with_scopes(state, status, Some(ready));
    let _ = slack::write_status(state, &status);
}

#[derive(Deserialize)]
pub(super) struct ConnectInput {
    pub(super) bot_token: String,
    pub(super) app_token: String,
    #[serde(default)]
    pub(super) owner_user_id: Option<String>,
}

pub(super) fn cmd_connect(stdin_json: bool) -> Result<()> {
    let state = effective_state_dir();
    crate::cmd::proactive::refuse_any_agent_role(&state, "connect or modify Slack credentials")?;
    if !stdin_json {
        bail!(tr!(
            "pass --stdin-json and pipe {\"bot_token\":\"xoxb-...\",\"app_token\":\"xapp-...\",\"owner_user_id\":\"U...\"} on stdin (tokens are never accepted as command-line arguments)",
            "请加上 --stdin-json 并通过标准输入传入 {\"bot_token\":\"xoxb-...\",\"app_token\":\"xapp-...\",\"owner_user_id\":\"U...\"}（严禁通过命令行参数传 token）"
        ));
    }

    let mut raw = String::new();
    std::io::stdin()
        .take((MAX_CONNECT_STDIN_BYTES + 1) as u64)
        .read_to_string(&mut raw)
        .context("cannot read JSON from stdin")?;
    if raw.len() > MAX_CONNECT_STDIN_BYTES {
        bail!("stdin JSON payload is too large");
    }
    let input: ConnectInput =
        serde_json::from_str(&raw).context("invalid JSON on stdin for `slack connect`")?;

    let bot_token = input.bot_token.trim().to_string();
    let app_token = input.app_token.trim().to_string();
    if !is_valid_bot_token(&bot_token) {
        bail!("invalid bot_token (expected xoxb-... with no whitespace)");
    }
    if !is_valid_app_token(&app_token) {
        bail!("invalid app_token (expected xapp-... with no whitespace)");
    }

    let owner_input = input
        .owner_user_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    if let Some(ref owner) = owner_input {
        if !is_valid_slack_user_id(owner) {
            bail!("invalid owner_user_id `{owner}` (expected U.../W..., 8-16 uppercase alnum)");
        }
    }

    let api = HttpSlackApi::from_env();
    let auth = api
        .auth_test(&bot_token)
        .map_err(|e| anyhow::anyhow!("auth.test failed: {e}"))?;
    let _conn = api
        .apps_connections_open(&app_token)
        .map_err(|e| anyhow::anyhow!("apps.connections.open failed: {e}"))?;

    let cfg_path = effective_config_path();
    let existing_cfg = Config::load_from(&cfg_path).unwrap_or_default();
    let effective_owner = owner_input
        .clone()
        .or(existing_cfg.slack.owner_user_id.clone());

    let (owner_username, owner_display_name) = match effective_owner.as_deref() {
        Some(uid) => match api.users_info(&bot_token, uid) {
            Ok(info) => (info.username, info.display_name),
            Err(SlackApiError::SlackErrorCode(code))
                if moss_core::slack::api::base_slack_error_code(&code) == "user_not_found" =>
            {
                bail!("Slack owner_user_id `{uid}` was not found in workspace");
            }
            Err(_) => (None, None),
        },
        None => (None, None),
    };

    let (bot_display_name, bot_avatar_file) =
        sync_bot_identity(&state, &api, &bot_token, &auth.user_id);

    // Store tokens in Keychain (never in config.toml or status JSON).
    let store = keychain::default_store();
    keychain::save_tokens(
        &*store,
        &SlackTokens {
            bot_token,
            app_token,
        },
    )
    .map_err(|e| anyhow::anyhow!("{e}"))?;

    // Persist non-secret config keys.
    crate::cmd::config::store_at(&cfg_path, "slack.enabled", "true")?;
    if let Some(ref owner) = owner_input {
        crate::cmd::config::store_at(&cfg_path, "slack.owner_user_id", owner)?;
    }

    let status = enrich_slack_status_with_scopes(
        &state,
        SlackStatus {
            schema: STATUS_SCHEMA,
            connected: true,
            workspace_name: Some(auth.team.clone()),
            bot_user_id: Some(auth.user_id.clone()),
            bot_name: Some(auth.user.clone()),
            bot_display_name,
            bot_avatar_file,
            owner_user_id: effective_owner,
            owner_username,
            owner_display_name,
            keychain_locked: false,
            last_error: None,
            ..SlackStatus::default()
        },
        auth_file_scopes_hint(&auth),
    );
    slack::write_status(&state, &status).context("cannot write slack-status.json")?;
    if let Some(name) = status
        .bot_display_name
        .as_deref()
        .or(status.bot_name.as_deref())
    {
        let _ = crate::cmd::moss::sync_persona_identity_with_slack(
            &state,
            &moss::home_dir(&state),
            name,
            false,
        );
    }

    println!(
        "{}",
        tr!(
            format!(
                "Connected to Slack workspace {} (@{}).",
                auth.team, auth.user
            ),
            format!("已连接到 Slack 工作区 {}（@{}）。", auth.team, auth.user)
        )
    );
    Ok(())
}

pub(super) fn cmd_disconnect() -> Result<()> {
    let state = effective_state_dir();
    crate::cmd::proactive::refuse_any_agent_role(&state, "disconnect or delete Slack credentials")?;
    let cfg_path = effective_config_path();
    let store = keychain::default_store();
    keychain::delete_tokens(&*store).map_err(|e| anyhow::anyhow!("{e}"))?;
    crate::cmd::config::store_at(&cfg_path, "slack.enabled", "false")?;
    slack::clear_status(&state)?;
    slack::clear_bot_avatars(&state);
    println!(
        "{}",
        tr!(
            "Disconnected Slack and removed saved tokens.",
            "已断开 Slack 并移除已保存的凭据。"
        )
    );
    Ok(())
}

pub(super) fn cmd_test(as_json: bool) -> ExitCode {
    let state = effective_state_dir();
    let cfg_path = effective_config_path();
    let cfg = Config::load_from(&cfg_path).unwrap_or_default();
    let store = keychain::default_store();

    let tokens = match keychain::load_tokens(&*store) {
        Ok(t) => t,
        Err(SecretError::Locked) => {
            // Preserve existing metadata, mark keychain_locked = true.
            let mut prev = slack::read_status(&state).unwrap_or_default();
            prev.connected = false;
            prev.keychain_locked = true;
            prev.last_error = Some("macOS Keychain is locked (exit 36)".into());
            let prev = enrich_slack_status(&state, prev);
            let _ = slack::write_status(&state, &prev);
            let msg = tr!(
                "macOS Keychain is locked (exit 36); unlock login Keychain and retry.",
                "macOS 钥匙串已锁定（exit 36）；请解锁登录钥匙串后重试。"
            );
            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "schema": STATUS_SCHEMA,
                        "ok": false,
                        "keychain_locked": true,
                        "error": msg,
                    }))
                    .unwrap_or_default()
                );
            } else {
                eprintln!("cc-moss: {msg}");
            }
            return ExitCode::FAILURE;
        }
        Err(e) => {
            let msg = redact_text(&e.to_string());
            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "schema": STATUS_SCHEMA,
                        "ok": false,
                        "keychain_locked": false,
                        "error": msg,
                    }))
                    .unwrap_or_default()
                );
            } else {
                eprintln!("cc-moss: {msg}");
            }
            return ExitCode::FAILURE;
        }
    };

    let api = HttpSlackApi::from_env();
    let auth = match api.auth_test(&tokens.bot_token) {
        Ok(a) => a,
        Err(e) => return report_test_error(&state, as_json, &format!("auth.test failed: {e}")),
    };
    if let Err(e) = api.apps_connections_open(&tokens.app_token) {
        return report_test_error(
            &state,
            as_json,
            &format!("apps.connections.open failed: {e}"),
        );
    }

    let owner_id = cfg.slack.owner_user_id.clone();
    let (owner_username, owner_display_name) = match owner_id.as_deref() {
        Some(uid) => match api.users_info(&tokens.bot_token, uid) {
            Ok(info) => (info.username, info.display_name),
            Err(_) => (None, None),
        },
        None => (None, None),
    };

    let (bot_display_name, bot_avatar_file) =
        sync_bot_identity(&state, &api, &tokens.bot_token, &auth.user_id);

    let status = enrich_slack_status_with_scopes(
        &state,
        SlackStatus {
            schema: STATUS_SCHEMA,
            connected: true,
            workspace_name: Some(auth.team.clone()),
            bot_user_id: Some(auth.user_id.clone()),
            bot_name: Some(auth.user.clone()),
            bot_display_name,
            bot_avatar_file,
            owner_user_id: owner_id.clone(),
            owner_username: owner_username.clone(),
            owner_display_name: owner_display_name.clone(),
            keychain_locked: false,
            last_error: None,
            ..SlackStatus::default()
        },
        auth_file_scopes_hint(&auth),
    );
    let _ = slack::write_status(&state, &status);
    if let Some(name) = status
        .bot_display_name
        .as_deref()
        .or(status.bot_name.as_deref())
    {
        let _ = crate::cmd::moss::sync_persona_identity_with_slack(
            &state,
            &moss::home_dir(&state),
            name,
            false,
        );
    }

    let msg = tr!(
        format!("Connected to {} (@{})", auth.team, auth.user),
        format!("已连接到 {}（@{}）", auth.team, auth.user)
    );
    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "schema": STATUS_SCHEMA,
                "ok": true,
                "workspace_name": auth.team,
                "bot_user_id": auth.user_id,
                "bot_name": auth.user,
                "owner_user_id": owner_id,
                "owner_username": owner_username,
                "owner_display_name": owner_display_name,
                "message": msg,
            }))
            .unwrap_or_default()
        );
    } else {
        println!("{msg}");
    }
    ExitCode::SUCCESS
}

pub(super) fn report_test_error(state: &Path, as_json: bool, err: &str) -> ExitCode {
    let clean = redact_text(err);
    let mut prev = slack::read_status(state).unwrap_or_default();
    prev.connected = false;
    prev.keychain_locked = false;
    prev.last_error = Some(clean.clone());
    let prev = enrich_slack_status(state, prev);
    let _ = slack::write_status(state, &prev);

    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "schema": STATUS_SCHEMA,
                "ok": false,
                "keychain_locked": false,
                "error": clean,
            }))
            .unwrap_or_default()
        );
    } else {
        eprintln!("cc-moss: {clean}");
    }
    ExitCode::FAILURE
}
