use moss_core::config::Config;

#[test]
fn missing_file_defaults() {
    let dir = tempfile::tempdir().unwrap();
    let c = Config::load_from(&dir.path().join("nope.toml")).unwrap();
    assert!(c.claude.default_args.is_empty());
    assert!(c.naming.host_prefix);
    assert_eq!(c.tmux.socket, None);
    // F44: what Moss finds in conversations goes to the model; off until the user says.
    assert!(!c.moss.search_history);
}

#[test]
fn partial_fields() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("config.toml");
    std::fs::write(
        &p,
        "[claude]\ndefault_args = [\"--dangerously-skip-permissions\"]\n",
    )
    .unwrap();
    let c = Config::load_from(&p).unwrap();
    assert_eq!(
        c.claude.default_args,
        vec!["--dangerously-skip-permissions"]
    );
    assert!(c.naming.host_prefix);
}

#[test]
fn invalid_toml_error_has_path() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("config.toml");
    std::fs::write(&p, "[claude\n").unwrap();
    let err = format!("{:#}", Config::load_from(&p).unwrap_err());
    assert!(err.contains("config.toml"), "{err}");
}

#[test]
fn permission_mode_defaults_to_bypass() {
    use moss_core::config::PermissionMode;
    let dir = tempfile::tempdir().unwrap();
    let c = Config::load_from(&dir.path().join("nope.toml")).unwrap();
    assert_eq!(c.claude.permission_mode, PermissionMode::Bypass);
    assert_eq!(
        moss_core::config::get_setting(&c, "claude.permission_mode"),
        Ok("bypass".into())
    );
}

#[test]
fn permission_mode_default_parses() {
    use moss_core::config::PermissionMode;
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("config.toml");
    std::fs::write(&p, "[claude]\npermission_mode = \"default\"\n").unwrap();
    let c = Config::load_from(&p).unwrap();
    assert_eq!(c.claude.permission_mode, PermissionMode::Default);
}

#[test]
fn permission_mode_rejects_unknown_value_by_key() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("config.toml");
    std::fs::write(&p, "[claude]\npermission_mode = \"yolo\"\n").unwrap();
    let err = format!("{:#}", Config::load_from(&p).unwrap_err());
    assert!(err.contains("permission_mode"), "{err}");
    assert!(err.contains("bypass"), "{err}");
}

#[test]
fn icons_follow_starship_unless_set() {
    use moss_core::config::Icons;
    let dir = tempfile::tempdir().unwrap();
    let c = Config::load_from(&dir.path().join("nope.toml")).unwrap();
    assert_eq!(c.ui.icons, Icons::Auto);
    assert!(Icons::Auto.enabled(Some("zsh")));
    assert!(!Icons::Auto.enabled(None));
    assert!(!Icons::Auto.enabled(Some("")));
    let p = dir.path().join("config.toml");
    std::fs::write(&p, "[ui]\nicons = \"text\"\n").unwrap();
    let c = Config::load_from(&p).unwrap();
    assert!(!c.ui.icons.enabled(Some("zsh")));
    assert!(Icons::Nerd.enabled(None));
}

mod setting {
    use moss_core::config::{self, Config, SettingError};

    #[test]
    fn only_known_keys_and_values() {
        assert_eq!(
            config::check_setting("ui.language", " ZH "),
            Ok("zh".into())
        );
        assert_eq!(
            config::check_setting("ui.language", "auto"),
            Ok("auto".into())
        );
        assert_eq!(
            config::check_setting("ui.icons", "nerd"),
            Err(SettingError::UnknownKey)
        );
        assert_eq!(
            config::check_setting("ui.language", "fr"),
            Err(SettingError::BadValue(&["auto", "zh", "en"]))
        );
        assert_eq!(
            config::KEYS,
            &[
                "ui.language",
                "claude.permission_mode",
                "agy.permission_mode",
                "ask.enabled",
                "moss.enabled",
                "moss.backend",
                "moss.mode",
                "moss.digest",
                "moss.actions",
                "moss.daily_checkup",
                "moss.daily_brief",
                "moss.search_history",
                "host.prevent_sleep",
                "host.auto_restore_on_boot",
                "host.auto_restore_limit",
                "sessions.default_agent",
                "sessions.archive_after_days",
                "slack.enabled",
                "slack.owner_user_id",
                "slack.allow_dm",
                "slack.allowed_user_ids",
                "slack.allowed_channel_ids",
                "slack.alert_target",
                "slack.home_channel_id",
                "slack.quiet_hours",
                "slack.presence_route",
                "slack.away_after_minutes",
                "slack.forward_ask",
                "slack.allow_host_commands",
                "slack.join_intro",
                "web.enabled",
                "web.port",
                "web.auto_open",
                "update.check"
            ]
        );
        assert_eq!(
            config::check_setting("update.check", "false"),
            Err(SettingError::ReadOnly)
        );
        assert_eq!(
            config::check_setting("claude.permission_mode", " Default "),
            Ok("default".into())
        );
        assert_eq!(
            config::check_setting("sessions.archive_after_days", " 45 "),
            Ok("45".into())
        );
        assert_eq!(
            config::check_setting("sessions.archive_after_days", "0"),
            Ok("0".into())
        );
        for bad in ["-1", "thirty", "99999"] {
            assert_eq!(
                config::check_setting("sessions.archive_after_days", bad),
                Err(SettingError::BadValue(config::DAYS))
            );
        }
        let text = config::set_in_text("", "sessions.archive_after_days", "45").unwrap();
        assert!(text.contains("archive_after_days = 45"), "{text}");
        let c: config::Config = toml::from_str(&text).unwrap();
        assert_eq!(c.sessions.archive_after_days, 45);
        assert_eq!(config::Config::default().sessions.archive_after_days, 30);
        assert_eq!(
            config::check_setting("claude.permission_mode", "yolo"),
            Err(SettingError::BadValue(&["bypass", "default"]))
        );
    }

    #[test]
    fn get_defaults_to_auto() {
        let mut c = Config::default();
        assert_eq!(config::get_setting(&c, "ui.language"), Ok("auto".into()));
        c.ui.language = Some("En".into());
        assert_eq!(config::get_setting(&c, "ui.language"), Ok("en".into()));
        c.ui.language = Some(String::new());
        assert_eq!(config::get_setting(&c, "ui.language"), Ok("auto".into()));
        assert_eq!(config::get_setting(&c, "update.check"), Ok("true".into()));
        c.update.check = false;
        assert_eq!(config::get_setting(&c, "update.check"), Ok("false".into()));
        assert_eq!(
            config::get_setting(&c, "nope"),
            Err(SettingError::UnknownKey)
        );
    }

    #[test]
    fn set_in_empty_text_adds_the_table() {
        let text = config::set_in_text("", "ui.language", "zh").unwrap();
        assert_eq!(text, "[ui]\nlanguage = \"zh\"\n");
    }

    #[test]
    fn set_keeps_comments_order_and_other_keys() {
        let before = "# top\n[ui]\nicons = \"text\" # plain\nlanguage = \"en\" # mine\n\n[aliases]\nt = \"pick\"\n";
        let after = config::set_in_text(before, "ui.language", "zh").unwrap();
        assert_eq!(after, before.replace("\"en\"", "\"zh\""));
        let added = config::set_in_text("[tmux]\nsocket = \"x\"\n", "ui.language", "en").unwrap();
        assert_eq!(added, "[tmux]\nsocket = \"x\"\n\n[ui]\nlanguage = \"en\"\n");
    }

    #[test]
    fn set_refuses_broken_text() {
        assert!(config::set_in_text("[ui\n", "ui.language", "zh").is_err());
        assert!(config::set_in_text("ui = 3\n", "ui.language", "zh").is_err());
    }

    #[test]
    fn ask_defaults_on_with_five_minutes() {
        let c = Config::default();
        assert!(c.ask.enabled);
        assert_eq!(c.ask.wait_secs, 300);
        assert_eq!(config::get_setting(&c, "ask.enabled"), Ok("true".into()));
    }

    #[test]
    fn ask_enabled_is_written_as_a_boolean() {
        assert_eq!(
            config::check_setting("ask.enabled", " FALSE "),
            Ok("false".into())
        );
        assert!(config::check_setting("ask.enabled", "no").is_err());
        let text = config::set_in_text("", "ask.enabled", "false").unwrap();
        assert_eq!(text, "[ask]\nenabled = false\n");
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, format!("{text}wait_secs = 30\n")).unwrap();
        let c = Config::load_from(&path).unwrap();
        assert!(!c.ask.enabled);
        assert_eq!(c.ask.wait_secs, 30);
    }

    #[test]
    fn moss_defaults_on_and_turns_off_as_a_boolean() {
        let c = Config::default();
        assert!(c.moss.enabled);
        assert_eq!(config::get_setting(&c, "moss.enabled"), Ok("true".into()));
        let text = config::set_in_text("", "moss.enabled", "false").unwrap();
        assert_eq!(text, "[moss]\nenabled = false\n");
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, &text).unwrap();
        assert!(!Config::load_from(&path).unwrap().moss.enabled);
    }

    #[test]
    fn multi_agent_keys_defaults_validation_and_backwards_compat() {
        use moss_core::agent::AgentKind;
        use moss_core::config::{MossMode, PermissionMode};

        // Legacy config without [agy], default_agent, moss.backend, moss.mode loads safely.
        let legacy: Config =
            toml::from_str("[claude]\npermission_mode = \"default\"\n[moss]\nenabled = true\n")
                .unwrap();
        assert_eq!(legacy.sessions.default_agent, AgentKind::Claude);
        assert_eq!(legacy.agy.permission_mode, PermissionMode::Bypass);
        assert!(legacy.agy.default_args.is_empty());
        assert_eq!(legacy.agy.config_dir, None);
        assert_eq!(legacy.moss.backend, AgentKind::Claude);
        assert_eq!(legacy.moss.mode, MossMode::Steward);

        assert_eq!(
            config::get_setting(&legacy, "sessions.default_agent"),
            Ok("claude".into())
        );
        assert_eq!(
            config::get_setting(&legacy, "agy.permission_mode"),
            Ok("bypass".into())
        );
        assert_eq!(
            config::get_setting(&legacy, "moss.backend"),
            Ok("claude".into())
        );
        assert_eq!(
            config::get_setting(&legacy, "moss.mode"),
            Ok("steward".into())
        );

        // Validation accepts valid values (case-insensitive) and rejects unknown ones.
        assert_eq!(
            config::check_setting("sessions.default_agent", " AGY "),
            Ok("agy".into())
        );
        assert_eq!(
            config::check_setting("sessions.default_agent", "codex"),
            Err(SettingError::BadValue(config::AGENTS))
        );
        assert_eq!(
            config::check_setting("agy.permission_mode", "default"),
            Ok("default".into())
        );
        assert_eq!(
            config::check_setting("agy.permission_mode", "yolo"),
            Err(SettingError::BadValue(config::PERMISSION_MODES))
        );
        assert_eq!(
            config::check_setting("moss.backend", "agy"),
            Ok("agy".into())
        );
        assert_eq!(
            config::check_setting("moss.backend", "other"),
            Err(SettingError::BadValue(config::AGENTS))
        );
        assert_eq!(
            config::check_setting("moss.mode", "HOST"),
            Ok("host".into())
        );
        assert_eq!(
            config::check_setting("moss.mode", "admin"),
            Err(SettingError::BadValue(config::MOSS_MODES))
        );

        // Round-trip through set_in_text + TOML deserialization.
        let mut text = String::new();
        for (k, v) in [
            ("sessions.default_agent", "agy"),
            ("agy.permission_mode", "default"),
            ("moss.backend", "agy"),
            ("moss.mode", "host"),
        ] {
            text = config::set_in_text(&text, k, v).unwrap();
        }
        let parsed: Config = toml::from_str(&text).unwrap();
        assert_eq!(parsed.sessions.default_agent, AgentKind::Agy);
        assert_eq!(parsed.agy.permission_mode, PermissionMode::Default);
        assert_eq!(parsed.moss.backend, AgentKind::Agy);
        assert_eq!(parsed.moss.mode, MossMode::Host);

        // `[moss] agent = "agy"` alias also deserializes into `backend`.
        let aliased: Config = toml::from_str("[moss]\nagent = \"agy\"\n").unwrap();
        assert_eq!(aliased.moss.backend, AgentKind::Agy);
    }

    #[test]
    fn slack_keys_defaults_validation_and_roundtrip() {
        let def = Config::default();
        assert!(!def.slack.enabled);
        assert_eq!(def.slack.owner_user_id, None);
        assert!(def.slack.allow_dm);
        assert!(def.slack.allowed_user_ids.is_empty());
        assert!(def.slack.allowed_channel_ids.is_empty());
        assert_eq!(def.slack.alert_target, None);
        assert!(def.slack.presence_route);
        assert_eq!(def.slack.away_after_minutes, 10);
        assert!(def.slack.forward_ask);
        assert!(!def.slack.allow_host_commands);

        // Validation accepts valid Slack IDs, lists, booleans, and 1..=240 minutes.
        assert_eq!(
            config::check_setting("slack.owner_user_id", " U0123456789 "),
            Ok("U0123456789".into())
        );
        assert_eq!(
            config::check_setting("slack.owner_user_id", ""),
            Ok(String::new())
        );
        assert!(config::check_setting("slack.owner_user_id", "C0123456789").is_err());
        assert!(config::check_setting("slack.owner_user_id", "u0123456789").is_err());
        assert!(config::check_setting("slack.owner_user_id", "alice").is_err());

        assert_eq!(
            config::check_setting("slack.alert_target", "C0123456789"),
            Ok("C0123456789".into())
        );
        assert_eq!(
            config::check_setting("slack.alert_target", ""),
            Ok(String::new())
        );
        assert!(config::check_setting("slack.alert_target", "U0123456789").is_err());

        assert_eq!(
            config::check_setting(
                "slack.allowed_user_ids",
                "U0123456789, W9876543210, U0123456789"
            ),
            Ok("U0123456789,W9876543210".into())
        );
        assert!(config::check_setting("slack.allowed_user_ids", "U0123456789,bad").is_err());

        assert_eq!(
            config::check_setting("slack.allowed_channel_ids", "C0123456789, G0123456789"),
            Ok("C0123456789,G0123456789".into())
        );
        assert!(config::check_setting("slack.allowed_channel_ids", "U0123456789").is_err());

        assert_eq!(
            config::check_setting("slack.away_after_minutes", "15"),
            Ok("15".into())
        );
        for bad in ["0", "241", "-5", "abc"] {
            assert_eq!(
                config::check_setting("slack.away_after_minutes", bad),
                Err(SettingError::BadValue(config::AWAY_MINUTES))
            );
        }

        // Round-trip all 10 keys via set_in_text + toml::from_str + get_setting.
        let mut text = String::new();
        for (k, v) in [
            ("slack.enabled", "true"),
            ("slack.owner_user_id", "U0123456789"),
            ("slack.allow_dm", "false"),
            ("slack.allowed_user_ids", "U0123456789,W9876543210"),
            ("slack.allowed_channel_ids", "C0123456789,G0987654321"),
            ("slack.alert_target", "C0123456789"),
            ("slack.presence_route", "false"),
            ("slack.away_after_minutes", "30"),
            ("slack.forward_ask", "false"),
            ("slack.allow_host_commands", "true"),
        ] {
            let checked = config::check_setting(k, v).unwrap();
            text = config::set_in_text(&text, k, &checked).unwrap();
        }
        assert!(text.contains("away_after_minutes = 30"), "{text}");
        assert!(
            text.contains(r#"allowed_user_ids = ["U0123456789", "W9876543210"]"#),
            "{text}"
        );
        let parsed: Config = toml::from_str(&text).unwrap();
        assert!(parsed.slack.enabled);
        assert_eq!(parsed.slack.owner_user_id.as_deref(), Some("U0123456789"));
        assert!(!parsed.slack.allow_dm);
        assert_eq!(
            parsed.slack.allowed_user_ids,
            ["U0123456789", "W9876543210"]
        );
        assert_eq!(
            parsed.slack.allowed_channel_ids,
            ["C0123456789", "G0987654321"]
        );
        assert_eq!(parsed.slack.alert_target.as_deref(), Some("C0123456789"));
        assert!(!parsed.slack.presence_route);
        assert_eq!(parsed.slack.away_after_minutes, 30);
        assert!(!parsed.slack.forward_ask);
        assert!(parsed.slack.allow_host_commands);

        assert_eq!(
            config::get_setting(&parsed, "slack.allowed_user_ids"),
            Ok("U0123456789,W9876543210".into())
        );
        assert_eq!(
            config::get_setting(&parsed, "slack.away_after_minutes"),
            Ok("30".into())
        );

        // Clearing owner_user_id writes empty string and deserializes back to None.
        let cleared = config::set_in_text(&text, "slack.owner_user_id", "").unwrap();
        let parsed_cleared: Config = toml::from_str(&cleared).unwrap();
        assert_eq!(parsed_cleared.slack.owner_user_id, None);
        assert_eq!(
            config::get_setting(&parsed_cleared, "slack.owner_user_id"),
            Ok(String::new())
        );
    }
}
