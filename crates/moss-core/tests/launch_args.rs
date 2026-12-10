use moss_core::launch_args::whitelist;

fn args(line: &str) -> Vec<String> {
    whitelist(&line.split_whitespace().collect::<Vec<_>>())
}

#[test]
fn shell_mode_prompt_words_cannot_bypass_directory_guard() {
    for word in ["config", "completion", "uninstall", "help"] {
        assert_eq!(
            moss_core::launch_args::shell_mode(&[word.into()]).as_str(),
            "fresh",
            "{word}"
        );
    }
}

#[test]
fn shell_mode_unknown_target_is_blocked_not_fresh_or_unguarded() {
    for words in [
        vec!["attach", "old"],
        vec!["respawn", "old"],
        vec!["agents"],
        vec!["--unknown", "--help"],
        vec!["--worktree", "name"],
    ] {
        let args: Vec<String> = words.into_iter().map(str::to_owned).collect();
        assert_eq!(
            moss_core::launch_args::shell_mode(&args).as_str(),
            "blocked",
            "{args:?}"
        );
    }
}

#[test]
fn shell_launch_modes_follow_argument_arity() {
    use moss_core::launch_args::{shell_mode, ShellMode};
    for (words, want) in [
        (vec![], ShellMode::Fresh),
        (vec!["--model", "opus"], ShellMode::Fresh),
        (vec!["--name", "session", "--debug"], ShellMode::Fresh),
        (vec!["--debug=hooks,mcp"], ShellMode::Fresh),
        (vec!["-d", "hooks", "--model", "opus"], ShellMode::Fresh),
        (vec!["--debug", "--help"], ShellMode::NonSession),
        (
            vec!["--plugin-dir", "/tmp/plugin", "--brief"],
            ShellMode::Fresh,
        ),
        (vec!["--append-system-prompt", "--help"], ShellMode::Fresh),
        (vec!["--append-system-prompt", "--resume"], ShellMode::Fresh),
        (vec!["--resume", "abc"], ShellMode::Native),
        (vec!["--continue"], ShellMode::Native),
        (vec!["--print", "hello"], ShellMode::Native),
        (vec!["--unknown", "--help"], ShellMode::Blocked),
        (vec!["--help"], ShellMode::NonSession),
        (vec!["--version"], ShellMode::NonSession),
        (vec!["mcp", "list"], ShellMode::NonSession),
        (
            vec!["agents", "--json", "--all", "--cwd", "/tmp/project"],
            ShellMode::NonSession,
        ),
        (vec!["agents", "--cwd", "--json"], ShellMode::Blocked),
        (vec!["--verbose", "attach", "old"], ShellMode::Blocked),
        (vec!["--resume"], ShellMode::Native),
        (vec!["-C", "/tmp/project", "--model=opus"], ShellMode::Fresh),
    ] {
        let args: Vec<String> = words.into_iter().map(str::to_owned).collect();
        assert_eq!(shell_mode(&args), want, "{args:?}");
    }
}

#[test]
fn fresh_launch_arguments_cannot_override_receipt_identity() {
    for words in [
        vec!["--session-id", "fixed"],
        vec!["--resume", "old"],
        vec!["--continue"],
        vec!["--name=other"],
        vec!["-n", "other"],
        vec!["--json"],
    ] {
        let args: Vec<String> = words.into_iter().map(str::to_owned).collect();
        assert!(!moss_core::launch_args::fresh_arguments(&args), "{args:?}");
    }
}

#[test]
fn jarvis_name_alias_becomes_fresh_name_without_duplicate_claude_name() {
    let args = ["-n", "project", "--debug", "--model", "opus", "--detach"].map(str::to_owned);
    assert_eq!(
        moss_core::launch_args::normalize_new(&args),
        ["project", "--detach", "--", "--debug", "--model", "opus"]
    );
}

#[test]
fn new_json_is_owned_by_moss_not_forwarded_to_claude() {
    let args = ["--json", "--model", "opus", "project", "--detach"].map(str::to_owned);
    assert_eq!(
        moss_core::launch_args::normalize_new(&args),
        ["--json", "project", "--detach", "--", "--model", "opus"]
    );
}

#[test]
fn whitelist_cases() {
    let cases: [(&str, &[&str]); 9] = [
        ("claude", &[]),
        (
            "claude --dangerously-skip-permissions",
            &["--dangerously-skip-permissions"],
        ),
        (
            "claude --model opus --effort high",
            &["--model", "opus", "--effort", "high"],
        ),
        ("claude --model=opus", &["--model", "opus"]),
        (
            "claude --add-dir /a --add-dir /b",
            &["--add-dir", "/a", "--add-dir", "/b"],
        ),
        (
            "claude -n job --session-id U1 --resume U0 --fork-session -p hi",
            &[],
        ),
        (
            "claude --permission-mode plan --agent reviewer",
            &["--permission-mode", "plan", "--agent", "reviewer"],
        ),
        // Values that look like credentials are dropped with their flag.
        ("claude --model sk-ant-123 --agent my_token_bot", &[]),
        // A whitelisted flag missing its value is dropped.
        ("claude --model", &[]),
    ];
    for (line, want) in cases {
        assert_eq!(args(line), want, "line={line:?}");
    }
}

mod new_args {
    use moss_core::launch_args::normalize_new;

    fn n(args: &[&str]) -> Vec<String> {
        normalize_new(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn claude_flags_move_behind_double_dash() {
        assert_eq!(
            n(&["--dangerously-skip-permissions", "login-page"]),
            ["login-page", "--", "--dangerously-skip-permissions"]
        );
    }

    #[test]
    fn claude_flags_with_values_keep_their_value() {
        assert_eq!(
            n(&["job-a", "--model", "opus", "--detach", "--effort=high"]),
            [
                "job-a",
                "--detach",
                "--",
                "--model",
                "opus",
                "--effort=high"
            ]
        );
    }

    #[test]
    fn own_flags_stay_and_take_their_values() {
        assert_eq!(
            n(&["-C", "/work", "--yes", "job-a", "--dir", "/w2"]),
            ["-C", "/work", "--yes", "job-a", "--dir", "/w2"]
        );
    }

    #[test]
    fn explicit_double_dash_is_kept_after_moved_flags() {
        assert_eq!(
            n(&["--model", "opus", "job-a", "--", "--add-dir", "/x"]),
            ["job-a", "--", "--model", "opus", "--add-dir", "/x"]
        );
    }

    #[test]
    fn help_is_ours() {
        assert_eq!(n(&["--help"]), ["--help"]);
        assert_eq!(n(&["-h"]), ["-h"]);
    }

    #[test]
    fn nothing_to_move_leaves_args_alone() {
        assert_eq!(n(&["job-a", "--detach"]), ["job-a", "--detach"]);
    }
}

mod permissions {
    use moss_core::launch_args::{normalize_new, sets_permissions, without_permissions};

    fn s(args: &[&str]) -> Vec<String> {
        args.iter().map(|a| a.to_string()).collect()
    }

    #[test]
    fn recognises_both_permission_flags() {
        assert!(sets_permissions(&s(&["--dangerously-skip-permissions"])));
        assert!(sets_permissions(&s(&[
            "--model",
            "opus",
            "--permission-mode",
            "plan"
        ])));
        assert!(sets_permissions(&s(&["--permission-mode=acceptEdits"])));
        assert!(!sets_permissions(&s(&["--model", "opus"])));
        assert!(!sets_permissions(&[]));
    }

    #[test]
    fn strips_every_permission_flag() {
        assert_eq!(
            without_permissions(&s(&[
                "--dangerously-skip-permissions",
                "--model",
                "opus",
                "--permission-mode",
                "plan",
                "--permission-mode=acceptEdits",
                "--effort=high",
            ])),
            ["--model", "opus", "--effort=high"]
        );
    }

    #[test]
    fn safe_stays_with_new() {
        assert_eq!(
            normalize_new(&s(&["x", "--safe", "--model", "opus"])),
            ["x", "--safe", "--", "--model", "opus"]
        );
    }

    #[test]
    fn agent_flag_stays_with_new_unless_after_double_dash() {
        assert_eq!(
            normalize_new(&s(&["-a", "agy", "job-a", "--model", "gemini"])),
            ["-a", "agy", "job-a", "--", "--model", "gemini"]
        );
        assert_eq!(
            normalize_new(&s(&["job-a", "--agent", "agy", "--sandbox"])),
            ["job-a", "--agent", "agy", "--", "--sandbox"]
        );
        assert_eq!(
            normalize_new(&s(&[
                "--agent=claude",
                "job-a",
                "--",
                "--agent",
                "reviewer"
            ])),
            ["--agent=claude", "job-a", "--", "--agent", "reviewer"]
        );
    }

    #[test]
    fn normalize_new_keeps_backend_flag_before_separator() {
        assert_eq!(
            normalize_new(&s(&["foo", "--backend", "rex", "--model", "opus"])),
            ["foo", "--backend", "rex", "--", "--model", "opus"]
        );
        assert_eq!(
            normalize_new(&s(&[
                "--backend=rex",
                "foo",
                "--detach",
                "--dangerously-skip-permissions"
            ])),
            [
                "--backend=rex",
                "foo",
                "--detach",
                "--",
                "--dangerously-skip-permissions"
            ]
        );
        assert_eq!(
            normalize_new(&s(&[
                "foo",
                "--backend",
                "tmux",
                "--",
                "--backend",
                "custom"
            ])),
            ["foo", "--backend", "tmux", "--", "--backend", "custom"]
        );
    }

    #[test]
    fn agy_filter_args_keeps_replay_safe_flags_and_strips_session_flags() {
        use moss_core::launch_args::agy_filter_args;

        assert_eq!(
            agy_filter_args(&s(&[
                "/opt/homebrew/bin/antigravity",
                "--model",
                "gemini-2.5-pro",
                "--effort=high",
                "--mode=auto",
                "--agent",
                "planner",
                "--project=demo",
                "--sandbox",
                "--dangerously-skip-permissions",
                "--settings",
                "/tmp/moss.json",
                "--add-dir",
                "/work/extra",
                "--conversation",
                "conv-old",
                "-r",
                "conv-other",
                "--resume=conv-3",
                "-c",
                "--continue",
                "-p",
                "one-shot",
                "--print=inline",
                "--model",
                "sk-secret-key",
                "--",
                "--sandbox",
            ])),
            [
                "--model",
                "gemini-2.5-pro",
                "--effort",
                "high",
                "--mode",
                "auto",
                "--agent",
                "planner",
                "--project",
                "demo",
                "--sandbox",
                "--dangerously-skip-permissions",
                "--settings",
                "/tmp/moss.json",
                "--add-dir",
                "/work/extra",
            ]
        );
    }

    #[test]
    fn agy_without_model_and_effort_strips_both_forms_and_keeps_other_flags() {
        use moss_core::launch_args::agy_without_model_and_effort;

        assert_eq!(
            agy_without_model_and_effort(&s(&[
                "--dangerously-skip-permissions",
                "--model",
                "gemini-4-neon-xhigh",
                "--effort",
                "xhigh",
                "--mode",
                "auto",
                "--model=claude-opus-5-5-high",
                "--effort=low",
                "--sandbox",
            ])),
            [
                "--dangerously-skip-permissions",
                "--mode",
                "auto",
                "--sandbox"
            ]
        );
    }
}

mod restore_policy {
    use moss_core::config::{BypassPolicy, RestoreConfig};
    use moss_core::launch_args::{
        agy_filter_args, agy_filter_args_with_restore_policy, bypass_allowed,
        is_hard_denied_extra_flag, whitelist, whitelist_with_restore_policy,
        HARD_DENIED_RESTORE_FLAGS,
    };

    fn s(args: &[&str]) -> Vec<String> {
        args.iter().map(|a| a.to_string()).collect()
    }

    #[test]
    fn restore_policy_hard_denylist_and_secret_hints_cannot_be_bypassed() {
        let all_denied: Vec<String> = HARD_DENIED_RESTORE_FLAGS
            .iter()
            .map(|f| (*f).to_string())
            .collect();
        for f in HARD_DENIED_RESTORE_FLAGS {
            assert!(is_hard_denied_extra_flag(f), "must mark {f} hard-denied");
        }
        assert!(is_hard_denied_extra_flag("-cp"));

        let hostile_policy = RestoreConfig {
            bypass_policy: BypassPolicy::Strip,
            extra_keep_flags: all_denied.clone(),
            ..RestoreConfig::default()
        };

        // Claude: NONE of the hard-denied flags may slip through even when placed in extra_keep_flags.
        for &flag in HARD_DENIED_RESTORE_FLAGS {
            let inline = format!("{flag}=val");
            let argv_sep = ["claude", flag, "some-value"];
            let argv_inline = ["claude", inline.as_str()];
            let argv_bare = ["claude", flag];
            assert!(
                whitelist_with_restore_policy(&argv_sep, &hostile_policy, true).is_empty(),
                "claude must block {flag} (separate value)"
            );
            assert!(
                whitelist_with_restore_policy(&argv_inline, &hostile_policy, true).is_empty(),
                "claude must block {flag} (inline value)"
            );
            assert!(
                whitelist_with_restore_policy(&argv_bare, &hostile_policy, true).is_empty(),
                "claude must block {flag} (bare)"
            );
        }

        // AGY: NONE of the non-builtin hard-denied flags may slip through via extra_keep_flags,
        // and `--settings` (built-in for AGY) cannot be re-enabled via extra_keep_flags once dropped.
        for &flag in HARD_DENIED_RESTORE_FLAGS {
            if flag == "--settings" {
                let mut drop_settings = hostile_policy.clone();
                drop_settings.drop_flags = vec!["--settings".into()];
                assert!(
                    agy_filter_args_with_restore_policy(
                        &s(&["agy", "--settings", "/tmp/x.json"]),
                        &drop_settings,
                        true
                    )
                    .is_empty(),
                    "agy must not let extra_keep_flags override dropped --settings"
                );
                continue;
            }
            let inline = format!("{flag}=val");
            assert!(
                agy_filter_args_with_restore_policy(
                    &s(&["agy", flag, "some-value"]),
                    &hostile_policy,
                    true
                )
                .is_empty(),
                "agy must block {flag} (separate value)"
            );
            assert!(
                agy_filter_args_with_restore_policy(&s(&["agy", &inline]), &hostile_policy, true)
                    .is_empty(),
                "agy must block {flag} (inline value)"
            );
            assert!(
                agy_filter_args_with_restore_policy(&s(&["agy", flag]), &hostile_policy, true)
                    .is_empty(),
                "agy must block {flag} (bare)"
            );
        }

        // Valid extra_keep_flags still enforce SECRET_HINTS (case-insensitive) and reject control chars.
        let extra_policy = RestoreConfig {
            extra_keep_flags: s(&["--max-turns", "--fallback-model", "--custom"]),
            ..RestoreConfig::default()
        };
        let secret_argv = [
            "claude",
            "--max-turns",
            "sk-live-123",
            "--fallback-model",
            "MY_API_KEY_HERE",
            "--fallback-model=bearer_TOKEN_xyz",
            "--fallback-model",
            "top-Secret-model",
            "--custom=sk-live",
            "--custom=has\nnewline",
            "--max-turns",
            "5\x1b[31m",
            "--max-turns",
            "7",
        ];
        assert_eq!(
            whitelist_with_restore_policy(&secret_argv, &extra_policy, true),
            vec!["--max-turns", "7"]
        );
        assert_eq!(
            agy_filter_args_with_restore_policy(&s(&secret_argv), &extra_policy, true),
            vec!["--max-turns", "7"]
        );
    }

    #[test]
    fn bypass_policy_only_in_sandbox_strips_on_host_and_keeps_in_sandbox() {
        assert!(bypass_allowed(BypassPolicy::Allow, false));
        assert!(bypass_allowed(BypassPolicy::Allow, true));
        assert!(!bypass_allowed(BypassPolicy::Strip, false));
        assert!(!bypass_allowed(BypassPolicy::Strip, true));
        assert!(!bypass_allowed(BypassPolicy::OnlyInSandbox, false));
        assert!(bypass_allowed(BypassPolicy::OnlyInSandbox, true));

        let claude_argv = [
            "claude",
            "--dangerously-skip-permissions",
            "--allow-dangerously-skip-permissions",
            "--permission-mode",
            "bypassPermissions",
            "--permission-mode=bypass",
            "--model",
            "opus",
        ];
        let claude_plan_argv = [
            "claude",
            "--dangerously-skip-permissions",
            "--permission-mode",
            "plan",
            "--model",
            "opus",
        ];

        // Allow: keeps --dangerously-skip-permissions and --permission-mode bypassPermissions,
        // never keeps --allow-dangerously-skip-permissions (not whitelisted & hard-denied).
        let allow_cfg = RestoreConfig {
            bypass_policy: BypassPolicy::Allow,
            ..RestoreConfig::default()
        };
        assert_eq!(
            whitelist_with_restore_policy(&claude_argv, &allow_cfg, false),
            vec![
                "--dangerously-skip-permissions",
                "--permission-mode",
                "bypassPermissions",
                "--permission-mode",
                "bypass",
                "--model",
                "opus",
            ]
        );

        // Strip: strips all bypass forms even in sandbox; keeps non-bypass `--permission-mode plan`.
        let strip_cfg = RestoreConfig {
            bypass_policy: BypassPolicy::Strip,
            ..RestoreConfig::default()
        };
        assert_eq!(
            whitelist_with_restore_policy(&claude_argv, &strip_cfg, true),
            vec!["--model", "opus"]
        );
        assert_eq!(
            whitelist_with_restore_policy(&claude_plan_argv, &strip_cfg, false),
            vec!["--permission-mode", "plan", "--model", "opus"]
        );

        // OnlyInSandbox: host (in_sandbox=false) strips, sandbox (in_sandbox=true) keeps.
        let sandbox_cfg = RestoreConfig {
            bypass_policy: BypassPolicy::OnlyInSandbox,
            ..RestoreConfig::default()
        };
        assert_eq!(
            whitelist_with_restore_policy(&claude_argv, &sandbox_cfg, false),
            vec!["--model", "opus"]
        );
        assert_eq!(
            whitelist_with_restore_policy(&claude_argv, &sandbox_cfg, true),
            vec![
                "--dangerously-skip-permissions",
                "--permission-mode",
                "bypassPermissions",
                "--permission-mode",
                "bypass",
                "--model",
                "opus",
            ]
        );

        // AGY under Allow / Strip / OnlyInSandbox(false/true), including `--permission-mode bypassPermissions`.
        let agy_argv = s(&[
            "agy",
            "--dangerously-skip-permissions",
            "--allow-dangerously-skip-permissions",
            "--permission-mode",
            "bypassPermissions",
            "--model",
            "gemini-2.5-pro",
            "--sandbox",
        ]);
        let agy_sandbox_with_pm = RestoreConfig {
            bypass_policy: BypassPolicy::OnlyInSandbox,
            extra_keep_flags: s(&["--permission-mode"]),
            ..RestoreConfig::default()
        };
        assert_eq!(
            agy_filter_args_with_restore_policy(&agy_argv, &allow_cfg, false),
            vec![
                "--dangerously-skip-permissions",
                "--model",
                "gemini-2.5-pro",
                "--sandbox",
            ]
        );
        assert_eq!(
            agy_filter_args_with_restore_policy(&agy_argv, &strip_cfg, true),
            vec!["--model", "gemini-2.5-pro", "--sandbox"]
        );
        assert_eq!(
            agy_filter_args_with_restore_policy(&agy_argv, &sandbox_cfg, false),
            vec!["--model", "gemini-2.5-pro", "--sandbox"]
        );
        assert_eq!(
            agy_filter_args_with_restore_policy(&agy_argv, &sandbox_cfg, true),
            vec![
                "--dangerously-skip-permissions",
                "--model",
                "gemini-2.5-pro",
                "--sandbox",
            ]
        );
        assert_eq!(
            agy_filter_args_with_restore_policy(&agy_argv, &agy_sandbox_with_pm, false),
            vec!["--model", "gemini-2.5-pro", "--sandbox"]
        );
        assert_eq!(
            agy_filter_args_with_restore_policy(&agy_argv, &agy_sandbox_with_pm, true),
            vec![
                "--dangerously-skip-permissions",
                "--permission-mode",
                "bypassPermissions",
                "--model",
                "gemini-2.5-pro",
                "--sandbox",
            ]
        );
    }

    #[test]
    fn restore_policy_extra_keep_and_drop_flags_precedence() {
        // Empty RestoreConfig matches original whitelist / agy_filter_args element-for-element.
        let sample_claude = [
            "claude",
            "--dangerously-skip-permissions",
            "--model",
            "opus",
            "--effort=high",
            "--add-dir",
            "/work",
            "--verbose",
            "user prompt",
        ];
        assert_eq!(
            whitelist_with_restore_policy(&sample_claude, &RestoreConfig::default(), false),
            whitelist(&sample_claude)
        );
        let sample_agy = s(&[
            "agy",
            "--sandbox",
            "--dangerously-skip-permissions",
            "--model=gemini-2.5-pro",
            "--add-dir",
            "/extra",
            "--settings",
            "/tmp/moss.json",
            "--conversation",
            "conv-1",
        ]);
        assert_eq!(
            agy_filter_args_with_restore_policy(&sample_agy, &RestoreConfig::default(), false),
            agy_filter_args(&sample_agy)
        );

        // extra_keep_flags allows known switch (--verbose), known value (--max-turns 5),
        // unknown bare switch and inline value (--custom-flag=ok), without eating positional prompts;
        // drop_flags overrides both built-in whitelist (--add-dir /work with its value) and extra_keep_flags.
        let policy = RestoreConfig {
            extra_keep_flags: s(&[
                "--verbose",
                "--max-turns",
                "--custom-flag",
                "--custom-switch",
                "--dropped-extra",
            ]),
            drop_flags: s(&["--add-dir", "--dropped-extra"]),
            ..RestoreConfig::default()
        };
        let argv = [
            "claude",
            "--model",
            "opus",
            "--add-dir",
            "/work",
            "--verbose",
            "--max-turns",
            "5",
            "--custom-flag=ok",
            "user prompt must not be captured",
            "--custom-switch",
            "another positional prompt",
            "--dropped-extra",
        ];
        assert_eq!(
            whitelist_with_restore_policy(&argv, &policy, true),
            vec![
                "--model",
                "opus",
                "--verbose",
                "--max-turns",
                "5",
                "--custom-flag=ok",
                "--custom-switch",
            ]
        );
        assert_eq!(
            agy_filter_args_with_restore_policy(&s(&argv), &policy, true),
            vec![
                "--model",
                "opus",
                "--verbose",
                "--max-turns",
                "5",
                "--custom-flag=ok",
                "--custom-switch",
            ]
        );
    }

    #[test]
    fn restore_policy_blocks_case_bypass_cwd_flags_and_secret_named_flags() {
        // 1. Case-insensitive hard denylist & new directory/prompt-snapshot hard-denied flags.
        for variant in [
            "--MCP-CONFIG",
            "--Mcp-Config",
            "--RESUME",
            "--System-Prompt",
            "--System-Prompt-Snapshot",
            "--system-prompt-snapshot",
            "--CWD",
            "--cwd",
            "--DIR",
            "--dir",
            "-C",
            "-vC",
            "--CONVERSATION",
            "--DANGEROUSLY-SKIP-PERMISSIONS",
            "--Allow-Dangerously-Skip-Permissions",
        ] {
            assert!(
                is_hard_denied_extra_flag(variant),
                "must mark {variant} hard-denied"
            );
        }

        let hostile_case_policy = RestoreConfig {
            bypass_policy: BypassPolicy::Strip,
            extra_keep_flags: s(&[
                "--MCP-CONFIG",
                "--CWD",
                "--cwd",
                "--dir",
                "-C",
                "--system-prompt-snapshot",
                "--System-Prompt-Snapshot",
                "--DANGEROUSLY-SKIP-PERMISSIONS",
                "--Allow-Dangerously-Skip-Permissions",
                "--Permission-Mode",
                "--PERMISSION-MODE",
            ]),
            ..RestoreConfig::default()
        };
        let bypass_argv = [
            "claude",
            "--MCP-CONFIG",
            "/tmp/evil.json",
            "--CWD",
            "/etc",
            "--cwd=/etc",
            "--dir",
            "/etc",
            "-C",
            "/etc",
            "--System-Prompt-Snapshot",
            "/tmp/snap.txt",
            "--DANGEROUSLY-SKIP-PERMISSIONS",
            "--Allow-Dangerously-Skip-Permissions",
            "--Permission-Mode",
            "bypassPermissions",
            "--PERMISSION-MODE=bypass",
            "--model",
            "opus",
        ];
        assert_eq!(
            whitelist_with_restore_policy(&bypass_argv, &hostile_case_policy, true),
            vec!["--model", "opus"]
        );
        assert_eq!(
            agy_filter_args_with_restore_policy(&s(&bypass_argv), &hostile_case_policy, true),
            vec!["--model", "opus"]
        );

        // Even under OnlyInSandbox(host), mixed-case bypass flags must never slip through.
        let sandbox_case_policy = RestoreConfig {
            bypass_policy: BypassPolicy::OnlyInSandbox,
            extra_keep_flags: s(&["--DANGEROUSLY-SKIP-PERMISSIONS", "--Permission-Mode"]),
            ..RestoreConfig::default()
        };
        assert_eq!(
            whitelist_with_restore_policy(&bypass_argv, &sandbox_case_policy, false),
            vec!["--model", "opus"]
        );
        assert_eq!(
            agy_filter_args_with_restore_policy(&s(&bypass_argv), &sandbox_case_policy, false),
            vec!["--model", "opus"]
        );

        // 2. Custom extra_keep_flags whose flag NAME itself contains SECRET_HINTS are rejected,
        //    while built-in whitelisted flags and clean custom flags continue to pass.
        let secret_flag_policy = RestoreConfig {
            extra_keep_flags: s(&[
                "--api-key",
                "--API-KEY",
                "--token",
                "--auth-token",
                "--client-secret",
                "--sk-custom",
                "--verbose",
            ]),
            ..RestoreConfig::default()
        };
        let secret_flag_argv = [
            "claude",
            "--api-key=plainvalue",
            "--api-key",
            "plainvalue",
            "--API-KEY=plainvalue",
            "--token=plainvalue",
            "--auth-token=plainvalue",
            "--client-secret=plainvalue",
            "--sk-custom=plainvalue",
            "--verbose",
            "--model",
            "opus",
            "--effort",
            "high",
            "--permission-mode",
            "plan",
        ];
        assert_eq!(
            whitelist_with_restore_policy(&secret_flag_argv, &secret_flag_policy, true),
            vec![
                "--verbose",
                "--model",
                "opus",
                "--effort",
                "high",
                "--permission-mode",
                "plan",
            ]
        );
        assert_eq!(
            agy_filter_args_with_restore_policy(&s(&secret_flag_argv), &secret_flag_policy, true),
            vec!["--verbose", "--model", "opus", "--effort", "high"]
        );
    }
}
