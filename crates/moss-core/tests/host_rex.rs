use std::cell::RefCell;
use std::collections::VecDeque;
use std::ffi::OsStr;
use std::io::Cursor;
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{anyhow, Result};
use moss_core::event::{AttentionReason, Context, Event, StartSource, TmuxLoc};
use moss_core::host::{
    AnyHostBackend, BackendKind, Capabilities, HostBackend, HostCaptureOptions, HostEnv,
    HostHandle, SendTextMode, SendTextOptions, SpawnSpec,
};
use moss_core::host_rex::{
    ingest_rex_events_reader, is_rex_session_already_gone, is_secret_env_key, normalize_rex_key,
    parse_rex_program_status_event, parse_rex_program_status_record,
    parse_rex_program_status_removed, RexBackend, RexRunner, RexVersion, MAX_REX_EVENT_LINE_BYTES,
};
use moss_core::registry::Registry;
use moss_core::status::ActivityState;
use moss_core::tmux::NewSessionFailure;
use serde_json::json;

struct FakeRexRunner {
    calls: RefCell<Vec<Vec<String>>>,
    replies: RefCell<VecDeque<Result<String>>>,
}

impl FakeRexRunner {
    fn new(replies: Vec<Result<String>>) -> Self {
        Self {
            calls: RefCell::new(Vec::new()),
            replies: RefCell::new(replies.into()),
        }
    }
}

impl RexRunner for FakeRexRunner {
    fn run(&self, args: &[String]) -> Result<String> {
        self.calls.borrow_mut().push(args.to_vec());
        self.replies
            .borrow_mut()
            .pop_front()
            .unwrap_or_else(|| Ok(String::new()))
    }
}

#[test]
fn rex_backend_implements_full_host_backend_contract_with_fake_runner() {
    let runner = FakeRexRunner::new(vec![
        // 1. version
        Ok(r#"{"rex_version":"1.0.1","platform":"darwin/arm64","api_revision":31}"#.into()),
        // 2. spawn: new + block call process (child.pid)
        Ok(
            r#"{"session_id":"session:abc-1","initial_windows":[{"window_id":"window:w-1","block_ids":["block:b-1"],"revision":1}]}"#
                .into(),
        ),
        Ok(r#"{"child":{"pid":4242,"command":"claude"},"foreground":{"pid":4243}}"#.into()),
        // 3. spawn DuplicateName
        Err(NewSessionFailure::DuplicateName.into()),
        // 4. spawn Unconfirmed
        Err(NewSessionFailure::Unconfirmed.into()),
        // 5. send_text Literal (including text with leading '-')
        Ok(String::new()),
        // 6. send_text BracketedPaste
        Ok(String::new()),
        // 7-10. send_key (Enter, C-u, Escape, BSpace)
        Ok(String::new()),
        Ok(String::new()),
        Ok(String::new()),
        Ok(String::new()),
        // 11. capture (vt + tail_lines=2)
        Ok("line1\nline2\nline3\nline4\n".into()),
        // 12. capture (text + no tail limit)
        Ok("alpha\nbeta\n".into()),
        // 13. kill ok
        Ok(String::new()),
        // 14. kill not found -> idempotent Ok
        Err(anyhow!("rex kill failed: session not found")),
        // 15. kill matches nothing -> idempotent Ok
        Err(anyhow!("rex kill failed: matches nothing")),
        // 16. kill real error (permission denied) -> Err
        Err(anyhow!("rex kill failed: Permission denied")),
        // 17. list ok
        Ok(r#"{"sessions":[{"session_id":"session:abc-1","label":"work","attached":true,"cwd":"/work","updated_at":"2026-12-10T02:00:00Z"}]}"#.into()),
        // 18. list null sessions -> empty
        Ok(r#"{"sessions":null}"#.into()),
        // 19. list no server -> empty
        Err(anyhow!("rex ls failed: server is not running")),
        // 20. list real error -> Err
        Err(anyhow!("rex ls did not finish")),
        // 21. locate_from_env with REX_BLOCK only -> calls whoami --json
        Ok(r#"{"session_id":"session:abc-1","endpoint":"lab"}"#.into()),
        // 22. locate_from_env when whoami fails -> still returns handle with block_id
        Err(anyhow!("rex whoami failed: server is not running")),
    ]);

    let backend = RexBackend::with_bin(PathBuf::from("/fake/rex"), Some("lab".into()), runner);

    assert_eq!(backend.kind(), BackendKind::Rex);
    assert_eq!(
        backend.capabilities(),
        Capabilities {
            respawn_in_place: false,
            sync_name: false,
            osc_status: true,
        }
    );

    // 1. version
    assert_eq!(
        backend.version(),
        Some(RexVersion {
            rex_version: "1.0.1".into(),
            platform: Some("darwin/arm64".into()),
            api_revision: Some(31),
        })
    );

    // 2. spawn
    let spawned = backend
        .spawn(&SpawnSpec {
            name: "work",
            cwd: "/work",
            argv: &[
                "/usr/bin/env",
                "HOME=/home/demo",
                "/bin/claude",
                "--name=work",
            ],
        })
        .unwrap();
    assert_eq!(spawned.pid, 4242);
    assert_eq!(
        spawned.start_command,
        "/usr/bin/env HOME=/home/demo /bin/claude --name=work"
    );
    assert_eq!(spawned.handle.backend, BackendKind::Rex);
    assert_eq!(spawned.handle.endpoint.as_deref(), Some("lab"));
    assert_eq!(spawned.handle.session_id.as_deref(), Some("session:abc-1"));
    assert_eq!(spawned.handle.session_name.as_deref(), Some("work"));
    assert_eq!(spawned.handle.pane_id.as_deref(), Some("block:b-1"));

    // 3-4. spawn error propagation
    assert_eq!(
        backend
            .spawn(&SpawnSpec {
                name: "work",
                cwd: "/work",
                argv: &["claude"],
            })
            .unwrap_err()
            .downcast_ref::<NewSessionFailure>(),
        Some(&NewSessionFailure::DuplicateName)
    );
    assert_eq!(
        backend
            .spawn(&SpawnSpec {
                name: "work",
                cwd: "/work",
                argv: &["claude"],
            })
            .unwrap_err()
            .downcast_ref::<NewSessionFailure>(),
        Some(&NewSessionFailure::Unconfirmed)
    );

    // attach_command: `rex --autostart=false -S lab focus -s session:abc-1 -- block:b-1` (NO -b flag!)
    let attach = backend.attach_command(&spawned.handle).unwrap();
    assert_eq!(attach.get_program(), OsStr::new("/fake/rex"));
    let attach_args: Vec<&str> = attach.get_args().map(|a| a.to_str().unwrap()).collect();
    assert_eq!(
        attach_args,
        [
            "--autostart=false",
            "-S",
            "lab",
            "focus",
            "-s",
            "session:abc-1",
            "--",
            "block:b-1"
        ]
    );
    let attach_envs: Vec<(&OsStr, Option<&OsStr>)> = attach.get_envs().collect();
    assert!(attach_envs.contains(&(OsStr::new("REX_SERVER"), None)));

    // events_command (--all vs -s <sid>, always --autostart=false)
    let ev_all = backend.events_command(None).unwrap();
    assert_eq!(
        ev_all
            .get_args()
            .map(|a| a.to_str().unwrap())
            .collect::<Vec<_>>(),
        [
            "--autostart=false",
            "-S",
            "lab",
            "events",
            "--all",
            "--json"
        ]
    );
    let ev_one = backend.events_command(Some("session:abc-1")).unwrap();
    assert_eq!(
        ev_one
            .get_args()
            .map(|a| a.to_str().unwrap())
            .collect::<Vec<_>>(),
        [
            "--autostart=false",
            "-S",
            "lab",
            "events",
            "-s",
            "session:abc-1",
            "--json"
        ]
    );

    // 5-6. send_text
    backend
        .send_text(
            &spawned.handle,
            "--not-a-flag",
            &SendTextOptions {
                mode: SendTextMode::Literal,
                scratch_dir: None,
                buffer_name: None,
            },
        )
        .unwrap();
    backend
        .send_text(
            &spawned.handle,
            "line1\nline2",
            &SendTextOptions {
                mode: SendTextMode::BracketedPaste,
                scratch_dir: None,
                buffer_name: None,
            },
        )
        .unwrap();

    // 7-10. send_key with tmux key normalization
    backend.send_key(&spawned.handle, "Enter").unwrap();
    backend.send_key(&spawned.handle, "C-u").unwrap();
    backend.send_key(&spawned.handle, "Escape").unwrap();
    backend.send_key(&spawned.handle, "BSpace").unwrap();

    // 11-12. capture (vt + tail truncation, and text)
    let cap_vt = backend
        .capture(
            &spawned.handle,
            HostCaptureOptions {
                escape_sequences: true,
                tail_lines: Some(2),
            },
        )
        .unwrap();
    assert_eq!(cap_vt, "line3\nline4\n");
    let cap_text = backend
        .capture(
            &spawned.handle,
            HostCaptureOptions {
                escape_sequences: false,
                tail_lines: None,
            },
        )
        .unwrap();
    assert_eq!(cap_text, "alpha\nbeta\n");

    // 13-16. kill (ok, not found, matches nothing, permission denied)
    backend.kill(&spawned.handle).unwrap();
    backend.kill(&spawned.handle).unwrap();
    backend.kill(&spawned.handle).unwrap();
    assert!(backend.kill(&spawned.handle).is_err());

    // 17-20. list
    let sessions = backend.list().unwrap();
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].name, "work");
    assert_eq!(sessions[0].handle.backend, BackendKind::Rex);
    assert_eq!(
        sessions[0].handle.session_id.as_deref(),
        Some("session:abc-1")
    );
    assert!(sessions[0].attached);
    assert_eq!(sessions[0].path, "/work");
    assert!(sessions[0].activity_ms > 0);
    assert!(backend.list().unwrap().is_empty());
    assert!(backend.list().unwrap().is_empty());
    assert!(backend.list().is_err());

    // 21-22. locate_from_env
    // Both REX_BLOCK and REX_SESSION present -> no runner invocation needed.
    let calls_before = backend.runner().calls.borrow().len();
    let direct = backend
        .locate_from_env(&HostEnv {
            tmux: None,
            tmux_pane: None,
            rex_block: Some("block:b-1".into()),
            rex_session_id: Some("session:abc-1".into()),
        })
        .unwrap();
    assert_eq!(direct.pane_id.as_deref(), Some("block:b-1"));
    assert_eq!(direct.session_id.as_deref(), Some("session:abc-1"));
    assert_eq!(backend.runner().calls.borrow().len(), calls_before);

    // REX_BLOCK only -> backfills session_id via `rex --autostart=false -S lab whoami --json`.
    let via_whoami = backend
        .locate_from_env(&HostEnv {
            tmux: None,
            tmux_pane: None,
            rex_block: Some("block:b-1".into()),
            rex_session_id: None,
        })
        .unwrap();
    assert_eq!(via_whoami.pane_id.as_deref(), Some("block:b-1"));
    assert_eq!(via_whoami.session_id.as_deref(), Some("session:abc-1"));

    // whoami error still returns handle with block_id.
    let fallback = backend
        .locate_from_env(&HostEnv {
            tmux: None,
            tmux_pane: None,
            rex_block: Some("block:b-1".into()),
            rex_session_id: None,
        })
        .unwrap();
    assert_eq!(fallback.pane_id.as_deref(), Some("block:b-1"));
    assert_eq!(fallback.session_id, None);

    // Empty env -> None without runner call.
    let calls_before_empty = backend.runner().calls.borrow().len();
    assert!(backend.locate_from_env(&HostEnv::default()).is_none());
    assert_eq!(backend.runner().calls.borrow().len(), calls_before_empty);

    // Verify exact argument sequences captured by the runner (especially spawn without --env).
    let calls = backend.runner().calls.borrow();
    assert_eq!(calls[0], ["version", "--json"]);
    assert_eq!(
        calls[1],
        [
            "-S",
            "lab",
            "new",
            "--cwd=/work",
            "--shell=none",
            "--json",
            "work",
            "--",
            "/usr/bin/env",
            "HOME=/home/demo",
            "/bin/claude",
            "--name=work"
        ]
    );
    assert!(
        !calls[1]
            .iter()
            .any(|a| a == "--env" || a.starts_with("--env=")),
        "rex new must never pass --env (saved in terminal metadata): {:?}",
        calls[1]
    );
    assert_eq!(
        calls[2],
        [
            "--autostart=false",
            "-S",
            "lab",
            "block",
            "call",
            "-s",
            "session:abc-1",
            "-b",
            "block:b-1",
            "process"
        ]
    );
    assert_eq!(
        calls[5],
        [
            "--autostart=false",
            "-S",
            "lab",
            "send",
            "-s",
            "session:abc-1",
            "-b",
            "block:b-1",
            "--",
            "--not-a-flag"
        ]
    );
    assert_eq!(
        calls[7],
        [
            "--autostart=false",
            "-S",
            "lab",
            "send-key",
            "-s",
            "session:abc-1",
            "-b",
            "block:b-1",
            "--",
            "enter"
        ]
    );
    assert_eq!(
        calls[8],
        [
            "--autostart=false",
            "-S",
            "lab",
            "send-key",
            "-s",
            "session:abc-1",
            "-b",
            "block:b-1",
            "--",
            "ctrl+u"
        ]
    );
    assert_eq!(
        calls[9],
        [
            "--autostart=false",
            "-S",
            "lab",
            "send-key",
            "-s",
            "session:abc-1",
            "-b",
            "block:b-1",
            "--",
            "escape"
        ]
    );
    assert_eq!(
        calls[10],
        [
            "--autostart=false",
            "-S",
            "lab",
            "send-key",
            "-s",
            "session:abc-1",
            "-b",
            "block:b-1",
            "--",
            "backspace"
        ]
    );
    assert_eq!(
        calls[11],
        [
            "--autostart=false",
            "-S",
            "lab",
            "capture",
            "-s",
            "session:abc-1",
            "-b",
            "block:b-1",
            "--format=vt",
            "--trim"
        ]
    );
    assert_eq!(
        calls[12],
        [
            "--autostart=false",
            "-S",
            "lab",
            "capture",
            "-s",
            "session:abc-1",
            "-b",
            "block:b-1",
            "--format=text",
            "--trim"
        ]
    );
    assert_eq!(
        calls[13],
        [
            "--autostart=false",
            "-S",
            "lab",
            "kill",
            "--",
            "session:abc-1"
        ]
    );
    assert_eq!(
        calls[17],
        [
            "--autostart=false",
            "-S",
            "lab",
            "ls",
            "--json",
            "--short=false"
        ]
    );
    assert_eq!(
        calls[21],
        ["--autostart=false", "-S", "lab", "whoami", "--json"]
    );

    // Extra key normalization checks.
    assert_eq!(normalize_rex_key("C-c").unwrap(), "ctrl+c");
    assert_eq!(normalize_rex_key("BTab").unwrap(), "shift+tab");
    assert_eq!(normalize_rex_key("S-Left").unwrap(), "shift+left");
    assert_eq!(normalize_rex_key("M-BSpace").unwrap(), "alt+backspace");
    assert_eq!(normalize_rex_key("Ctrl+Shift+K").unwrap(), "ctrl+shift+k");
    assert_eq!(normalize_rex_key("[Slash]").unwrap(), "[Slash]");

    // is_rex_session_already_gone distinguishes gone vs real errors (including real rex 1.0.1 errors).
    assert!(is_rex_session_already_gone(&anyhow!("session not found")));
    assert!(is_rex_session_already_gone(&anyhow!("matches nothing")));
    assert!(is_rex_session_already_gone(&anyhow!("no server running")));
    assert!(is_rex_session_already_gone(&anyhow!(
        "rex kill failed: Error: no Rex server is running at /tmp/rex.sock, and autostart is disabled"
    )));
    assert!(is_rex_session_already_gone(&anyhow!(
        "rex kill failed: No Rex server was running"
    )));
    assert!(!is_rex_session_already_gone(&anyhow!("Permission denied")));
    assert!(!is_rex_session_already_gone(&anyhow!(
        "rex kill did not finish"
    )));

    // AnyHostBackend routes both Tmux and Rex handles cleanly.
    let any_rex = AnyHostBackend::for_handle(&spawned.handle, Duration::from_secs(3)).unwrap();
    assert_eq!(any_rex.kind(), BackendKind::Rex);
    assert!(!any_rex.capabilities().respawn_in_place);
    let tmux_handle = HostHandle {
        backend: BackendKind::Tmux,
        endpoint: Some("/tmp/tmux-501/default".into()),
        session_id: Some("$1".into()),
        session_name: Some("dev".into()),
        pane_id: Some("%1".into()),
    };
    let any_tmux = AnyHostBackend::for_handle(&tmux_handle, Duration::from_secs(3)).unwrap();
    assert_eq!(any_tmux.kind(), BackendKind::Tmux);
    assert!(any_tmux.capabilities().respawn_in_place);
}

#[test]
fn rex_backend_rejects_foreign_handle_missing_targets_and_injection() {
    let backend = RexBackend::new(None, FakeRexRunner::new(vec![]));

    // 1. Foreign Tmux handle rejected everywhere.
    let tmux_handle = HostHandle {
        backend: BackendKind::Tmux,
        endpoint: Some("/tmp/tmux-501/default".into()),
        session_id: Some("$1".into()),
        session_name: Some("dev".into()),
        pane_id: Some("%1".into()),
    };
    assert!(RexBackend::for_handle(&tmux_handle, Duration::from_secs(3)).is_err());
    assert!(backend.attach_command(&tmux_handle).is_err());
    assert!(backend
        .send_text(
            &tmux_handle,
            "hi",
            &SendTextOptions {
                mode: SendTextMode::Literal,
                scratch_dir: None,
                buffer_name: None,
            },
        )
        .is_err());
    assert!(backend.send_key(&tmux_handle, "Enter").is_err());
    assert!(backend
        .capture(&tmux_handle, HostCaptureOptions::default())
        .is_err());
    assert!(backend.kill(&tmux_handle).is_err());
    assert!(backend.query_program_status(&tmux_handle).is_err());

    // 2. Missing targets fail closed.
    let no_block = HostHandle {
        backend: BackendKind::Rex,
        endpoint: None,
        session_id: Some("session:1".into()),
        session_name: Some("work".into()),
        pane_id: None,
    };
    assert!(backend.attach_command(&no_block).is_err());
    assert!(backend
        .send_text(
            &no_block,
            "hi",
            &SendTextOptions {
                mode: SendTextMode::Literal,
                scratch_dir: None,
                buffer_name: None,
            },
        )
        .is_err());
    assert!(backend.send_key(&no_block, "Enter").is_err());
    assert!(backend
        .capture(&no_block, HostCaptureOptions::default())
        .is_err());
    assert!(backend.query_program_status(&no_block).is_err());

    let no_session = HostHandle {
        backend: BackendKind::Rex,
        endpoint: None,
        session_id: None,
        session_name: Some("work".into()),
        pane_id: Some("block:1".into()),
    };
    assert!(backend.kill(&no_session).is_err());

    // 3. Flag injection (leading '-') & control/BiDi/NUL rejected everywhere.
    let bad_flag_block = HostHandle {
        backend: BackendKind::Rex,
        endpoint: None,
        session_id: Some("session:1".into()),
        session_name: Some("work".into()),
        pane_id: Some("--evil".into()),
    };
    assert!(backend.attach_command(&bad_flag_block).is_err());
    assert!(backend
        .capture(&bad_flag_block, HostCaptureOptions::default())
        .is_err());

    let bad_flag_sid = HostHandle {
        backend: BackendKind::Rex,
        endpoint: None,
        session_id: Some("-s".into()),
        session_name: Some("work".into()),
        pane_id: Some("block:1".into()),
    };
    assert!(backend.kill(&bad_flag_sid).is_err());
    assert!(backend.attach_command(&bad_flag_sid).is_err());

    let bad_bidi_handle = HostHandle {
        backend: BackendKind::Rex,
        endpoint: None,
        session_id: Some("session:1\u{202E}evil".into()),
        session_name: Some("work".into()),
        pane_id: Some("block:1".into()),
    };
    assert!(backend.kill(&bad_bidi_handle).is_err());

    let bad_server_backend = RexBackend::new(Some("-S".into()), FakeRexRunner::new(vec![]));
    assert!(bad_server_backend.list().is_err());
    assert!(bad_server_backend.events_command(None).is_err());
    assert!(backend.events_command(Some("--all")).is_err());

    // Leading whitespace before '-' must also be rejected (A-M2) in for_handle and validate_safe_arg.
    let leading_space_flag_handle = HostHandle {
        backend: BackendKind::Rex,
        endpoint: Some(" -evil".into()),
        session_id: Some("session:1".into()),
        session_name: Some("work".into()),
        pane_id: Some("block:1".into()),
    };
    assert!(RexBackend::for_handle(&leading_space_flag_handle, Duration::from_secs(3)).is_err());
    let whitespace_endpoint_handle = HostHandle {
        backend: BackendKind::Rex,
        endpoint: Some("   ".into()),
        session_id: Some("session:1".into()),
        session_name: Some("work".into()),
        pane_id: Some("block:1".into()),
    };
    assert!(RexBackend::for_handle(&whitespace_endpoint_handle, Duration::from_secs(3)).is_ok());
    assert!(backend
        .spawn(&SpawnSpec {
            name: " -evil",
            cwd: "/work",
            argv: &["claude"],
        })
        .is_err());
    let leading_space_block = HostHandle {
        backend: BackendKind::Rex,
        endpoint: None,
        session_id: Some("session:1".into()),
        session_name: Some("work".into()),
        pane_id: Some(" -b".into()),
    };
    assert!(backend.attach_command(&leading_space_block).is_err());

    // Secret environment assignments in leading `env` wrapper must be rejected by spawn (A-M3).
    assert!(backend
        .spawn(&SpawnSpec {
            name: "ok",
            cwd: "/work",
            argv: &["/usr/bin/env", "API_KEY=sk-secret", "claude"],
        })
        .is_err());
    assert!(backend
        .spawn(&SpawnSpec {
            name: "ok",
            cwd: "/work",
            argv: &["env", "-u", "SSH_TTY", "OPENAI_API_KEY=sk-secret", "claude"],
        })
        .is_err());
    assert!(backend
        .spawn(&SpawnSpec {
            name: "ok",
            cwd: "/work",
            argv: &["/usr/bin/env", "--", "GITHUB_TOKEN=ghp-secret", "claude"],
        })
        .is_err());
    assert!(backend
        .spawn(&SpawnSpec {
            name: "ok",
            cwd: "/work",
            argv: &["/usr/bin/env", "-S", "MY_SECRET=123 claude"],
        })
        .is_err());

    // spawn rejects leading '-', control/BiDi, empty argv, NUL in argv.
    assert!(backend
        .spawn(&SpawnSpec {
            name: "--inject",
            cwd: "/work",
            argv: &["claude"],
        })
        .is_err());
    assert!(backend
        .spawn(&SpawnSpec {
            name: "bad\u{202E}name",
            cwd: "/work",
            argv: &["claude"],
        })
        .is_err());
    assert!(backend
        .spawn(&SpawnSpec {
            name: "ok",
            cwd: "/work\n/evil",
            argv: &["claude"],
        })
        .is_err());
    assert!(backend
        .spawn(&SpawnSpec {
            name: "ok",
            cwd: "/work",
            argv: &[],
        })
        .is_err());
    assert!(backend
        .spawn(&SpawnSpec {
            name: "ok",
            cwd: "/work",
            argv: &["claude", "bad\0arg"],
        })
        .is_err());

    let ok_handle = HostHandle {
        backend: BackendKind::Rex,
        endpoint: None,
        session_id: Some("session:1".into()),
        session_name: Some("work".into()),
        pane_id: Some("block:1".into()),
    };
    assert!(backend
        .send_text(
            &ok_handle,
            "hello\0world",
            &SendTextOptions {
                mode: SendTextMode::Literal,
                scratch_dir: None,
                buffer_name: None,
            },
        )
        .is_err());
    assert!(backend.send_key(&ok_handle, "--flag").is_err());
    assert!(backend.send_key(&ok_handle, "enter\n").is_err());
    assert!(backend.send_key(&ok_handle, "ctrl+c\u{202E}").is_err());

    // locate_from_env rejects flag-like or BiDi env values without calling runner.
    assert!(backend
        .locate_from_env(&HostEnv {
            tmux: None,
            tmux_pane: None,
            rex_block: Some("-b".into()),
            rex_session_id: Some("session:1".into()),
        })
        .is_none());
    assert!(backend
        .locate_from_env(&HostEnv {
            tmux: None,
            tmux_pane: None,
            rex_block: Some("block:1".into()),
            rex_session_id: Some("session:\u{202E}1".into()),
        })
        .is_none());

    assert!(
        backend.runner().calls.borrow().is_empty(),
        "fail-closed rejections must never invoke rex"
    );

    // 4. Secret environment key guard blocks all credential patterns and allows benign keys.
    for secret in [
        "ANTHROPIC_API_KEY",
        "ANTHROPIC_AUTH_TOKEN",
        "OPENAI_API_KEY",
        "GEMINI_API_KEY",
        "AWS_SECRET_ACCESS_KEY",
        "AWS_SESSION_TOKEN",
        "GITHUB_TOKEN",
        "GH_TOKEN",
        "SLACK_BOT_TOKEN",
        "SLACK_SIGNING_SECRET",
        "DB_PASSWORD",
        "DATABASE_URL",
        "JWT_SECRET",
        "PRIVATE_KEY",
        "MY_CUSTOM_KEY",
        "SERVICE_CREDENTIAL",
        "HTTP_COOKIE",
        "AUTHORIZATION",
        "NPM_PAT",
    ] {
        assert!(
            is_secret_env_key(secret),
            "is_secret_env_key must block {secret}"
        );
    }
    for benign in [
        "HOME",
        "PATH",
        "TERM",
        "LANG",
        "CLAUDE_CONFIG_DIR",
        "GEMINI_CONFIG_DIR",
        "CC_MOSS_SLOT_ID",
        "CC_MOSS_SESSION_ID",
        "CC_MOSS_SESSION_NAME",
        "CC_MOSS_HOST_BACKEND",
        "SSH_AUTH_SOCK",
        "EDITOR",
    ] {
        assert!(
            !is_secret_env_key(benign),
            "is_secret_env_key should allow benign env {benign}"
        );
    }
}

#[test]
fn rex_osc7501_event_parsing_and_registry_bridge_enforces_strict_validation() {
    // 1. Direct record parsing: states, kinds, auth->input, error->failed, punctuation in msg.
    let (parsed, ts) = parse_rex_program_status_record(&json!({
        "state": "blocked",
        "kind": "permission",
        "effective_app": "claude",
        "msg": "Allow command: a=1; b=2",
        "updated_at": "2026-12-10T02:00:00.500Z"
    }))
    .expect("valid blocked:permission record");
    assert_eq!(
        parsed.state,
        ActivityState::Blocked(AttentionReason::Permission)
    );
    assert_eq!(parsed.program.as_deref(), Some("claude"));
    assert_eq!(parsed.detail.as_deref(), Some("Allow command: a=1; b=2"));
    assert!(ts.unwrap() > 1_700_000_000_000);

    let (auth_parsed, _) = parse_rex_program_status_record(&json!({
        "state": "blocked",
        "kind": "auth",
        "app": "claude"
    }))
    .expect("blocked:auth maps to Blocked(Input)");
    assert_eq!(
        auth_parsed.state,
        ActivityState::Blocked(AttentionReason::Input)
    );

    let (q_parsed, _) = parse_rex_program_status_record(&json!({
        "state": "blocked",
        "kind": "question"
    }))
    .expect("blocked:question");
    assert_eq!(
        q_parsed.state,
        ActivityState::Blocked(AttentionReason::Question)
    );

    let (err_parsed, _) = parse_rex_program_status_record(&json!({
        "state": "error",
        "title": "build failed"
    }))
    .expect("error maps to Failed");
    assert_eq!(err_parsed.state, ActivityState::Failed);
    assert_eq!(err_parsed.detail.as_deref(), Some("build failed"));

    let (work_parsed, _) = parse_rex_program_status_record(&json!({
        "state": "working",
        "app": "claude"
    }))
    .expect("working");
    assert_eq!(work_parsed.state, ActivityState::Working);

    let (done_parsed, _) = parse_rex_program_status_record(&json!({
        "state": "done"
    }))
    .expect("done");
    assert_eq!(done_parsed.state, ActivityState::Done);

    let (idle_parsed, _) = parse_rex_program_status_record(&json!({
        "state": "idle"
    }))
    .expect("idle");
    assert_eq!(idle_parsed.state, ActivityState::Idle);

    // 2. Strict security rejections (C0/C1/BiDi/too long/unknown state/invalid reason).
    assert!(parse_rex_program_status_record(&json!({
        "state": "working",
        "msg": "spoof\u{202E}evil"
    }))
    .is_none());
    assert!(parse_rex_program_status_record(&json!({
        "state": "working",
        "title": "line1\x1b[31mred"
    }))
    .is_none());
    assert!(parse_rex_program_status_record(&json!({
        "state": "working",
        "msg": "bad\nnewline"
    }))
    .is_none());
    assert!(parse_rex_program_status_record(&json!({
        "state": "working",
        "msg": "bad\u{009B}c1"
    }))
    .is_none());
    assert!(parse_rex_program_status_record(&json!({
        "state": "working",
        "msg": "a".repeat(300)
    }))
    .is_none());
    assert!(parse_rex_program_status_record(&json!({
        "state": "bogus_state"
    }))
    .is_none());
    assert!(parse_rex_program_status_record(&json!({
        "state": "working",
        "kind": "permission"
    }))
    .is_none());

    // 3. Double-wrapped NDJSON event parsing & non-terminal filtering.
    let changed_line = json!({
        "type": "session_event",
        "payload": {
            "session_id": "session:rex-1",
            "event": {
                "type": "block_event",
                "payload": {
                    "block_id": "block:b-1",
                    "creator_name": "com.superlogical.terminal",
                    "name": "program_status_changed",
                    "payload": {
                        "id": "",
                        "record": {
                            "state": "working",
                            "app": "claude",
                            "updated_at_ms": 2_000_000
                        },
                        "reason": "osc7501"
                    }
                }
            }
        }
    })
    .to_string();
    let parsed_ev = parse_rex_program_status_event(&changed_line).expect("valid terminal event");
    assert_eq!(parsed_ev.session_id, "session:rex-1");
    assert_eq!(parsed_ev.block_id, "block:b-1");
    assert_eq!(parsed_ev.record_id.as_deref(), Some(""));
    assert_eq!(parsed_ev.status.state, ActivityState::Working);
    assert_eq!(parsed_ev.updated_at_ms, Some(2_000_000));

    // Non-terminal creator ignored.
    let foreign_creator = changed_line.replace("com.superlogical.terminal", "com.other.plugin");
    assert!(parse_rex_program_status_event(&foreign_creator).is_none());

    // Removed event parsing (both `ids` array and single `id`).
    let removed_root = json!({
        "type": "session_event",
        "payload": {
            "session_id": "session:rex-1",
            "event": {
                "type": "block_event",
                "payload": {
                    "block_id": "block:b-1",
                    "creator_name": "com.superlogical.terminal",
                    "name": "program_status_removed",
                    "payload": {
                        "ids": [""]
                    }
                }
            }
        }
    })
    .to_string();
    assert_eq!(
        parse_rex_program_status_removed(&removed_root),
        Some((
            "session:rex-1".into(),
            "block:b-1".into(),
            vec![String::new()]
        ))
    );

    // 4. query_program_status skips poisoned BiDi records and returns valid ones.
    let q_backend = RexBackend::new(
        None,
        FakeRexRunner::new(vec![
            Ok(json!({
                "records": [
                    { "id": "", "state": "working", "msg": "bad\u{202E}bidi", "updated_at_ms": 9_000_000 },
                    { "id": "", "state": "blocked", "kind": "permission", "app": "claude", "updated_at_ms": 2_500_000 }
                ]
            })
            .to_string()),
            Ok(json!({ "records": [] }).to_string()),
        ]),
    );
    let rex_handle_1 = HostHandle {
        backend: BackendKind::Rex,
        endpoint: None,
        session_id: Some("session:rex-1".into()),
        session_name: Some("rex-one".into()),
        pane_id: Some("block:b-1".into()),
    };
    let (q_status, q_ts) = q_backend
        .query_program_status(&rex_handle_1)
        .unwrap()
        .expect("valid status despite poisoned sibling record");
    assert_eq!(
        q_status.state,
        ActivityState::Blocked(AttentionReason::Permission)
    );
    assert_eq!(q_ts, Some(2_500_000));
    assert!(q_backend
        .query_program_status(&rex_handle_1)
        .unwrap()
        .is_none());

    // 5. Full Registry bridge via ingest_rex_events_reader: exact slot isolation + root clear.
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("registry.db");
    let mut reg = Registry::open(&db_path).unwrap();

    // Seed running Rex slot 1, running Rex slot 2, and running Tmux slot 3.
    let start = |sid: &str, name: &str| Event::Start {
        source: StartSource::Startup,
        session_id: sid.into(),
        cwd: "/work".into(),
        title: Some(name.into()),
        transcript_path: None,
    };
    let ctx_plain = |pid: u32| Context {
        pid: Some(pid),
        pid_start: Some(format!("start-{pid}")),
        tmux: None,
        launch_args: None,
        provider: None,
        now_ms: 1_000_000,
    };
    let ctx_tmux = Context {
        pid: Some(3003),
        pid_start: Some("start-3003".into()),
        tmux: Some(TmuxLoc {
            socket: "/tmp/tmux-501/default".into(),
            session_id: Some("$1".into()),
            session_name: Some("tmux-slot".into()),
            pane_id: "block:b-1".into(), // deliberately colliding pane_id on tmux!
        }),
        launch_args: None,
        provider: None,
        now_ms: 1_000_000,
    };

    reg.apply(&start("s-rex-1", "rex-one"), &ctx_plain(1001))
        .unwrap();
    reg.apply(&start("s-rex-2", "rex-two"), &ctx_plain(2002))
        .unwrap();
    reg.apply(&start("s-tmux-3", "tmux-three"), &ctx_tmux)
        .unwrap();

    let slots = reg.slots().unwrap();
    let id_rex_1 = slots
        .iter()
        .find(|s| s.session_id == "s-rex-1")
        .unwrap()
        .slot_id
        .clone();
    let id_rex_2 = slots
        .iter()
        .find(|s| s.session_id == "s-rex-2")
        .unwrap()
        .slot_id
        .clone();
    let id_tmux_3 = slots
        .iter()
        .find(|s| s.session_id == "s-tmux-3")
        .unwrap()
        .slot_id
        .clone();

    reg.set_host_handle(&id_rex_1, Some(&rex_handle_1)).unwrap();
    reg.set_host_handle(
        &id_rex_2,
        Some(&HostHandle {
            backend: BackendKind::Rex,
            endpoint: None,
            session_id: Some("session:rex-2".into()),
            session_name: Some("rex-two".into()),
            pane_id: Some("block:b-2".into()),
        }),
    )
    .unwrap();

    // Feed NDJSON stream containing:
    // - valid working event for rex-1
    // - spoofed wrong session_id for block:b-1 (must be ignored!)
    // - BiDi-poisoned event for rex-2 (must be ignored!)
    // - non-terminal event for rex-2 (must be ignored!)
    // - non-root removal for rex-1 (must NOT clear root state!)
    let bad_session_line = json!({
        "type": "session_event",
        "payload": {
            "session_id": "session:wrong",
            "event": {
                "type": "block_event",
                "payload": {
                    "block_id": "block:b-1",
                    "creator_name": "com.superlogical.terminal",
                    "name": "program_status_changed",
                    "payload": {
                        "id": "",
                        "record": { "state": "error", "updated_at_ms": 3_000_000 }
                    }
                }
            }
        }
    })
    .to_string();
    let bidi_rex2_line = json!({
        "type": "session_event",
        "payload": {
            "session_id": "session:rex-2",
            "event": {
                "type": "block_event",
                "payload": {
                    "block_id": "block:b-2",
                    "creator_name": "com.superlogical.terminal",
                    "name": "program_status_changed",
                    "payload": {
                        "id": "",
                        "record": { "state": "blocked", "kind": "permission", "msg": "evil\u{202E}", "updated_at_ms": 2_100_000 }
                    }
                }
            }
        }
    })
    .to_string();
    let non_root_removed = json!({
        "type": "session_event",
        "payload": {
            "session_id": "session:rex-1",
            "event": {
                "type": "block_event",
                "payload": {
                    "block_id": "block:b-1",
                    "creator_name": "com.superlogical.terminal",
                    "name": "program_status_removed",
                    "payload": { "ids": ["subtask"] }
                }
            }
        }
    })
    .to_string();

    let stream = format!(
        "{changed_line}\n{bad_session_line}\n{bidi_rex2_line}\n{foreign_creator}\n{non_root_removed}\n"
    );
    let applied = ingest_rex_events_reader(&reg, Cursor::new(stream), || 2_000_000).unwrap();
    assert_eq!(applied, 1, "only the single valid rex-1 event should apply");

    let after = reg.slots().unwrap();
    let s1 = after.iter().find(|s| s.slot_id == id_rex_1).unwrap();
    let s2 = after.iter().find(|s| s.slot_id == id_rex_2).unwrap();
    let s3 = after.iter().find(|s| s.slot_id == id_tmux_3).unwrap();
    assert_eq!(s1.osc_state.as_deref(), Some("working"));
    assert_eq!(s1.osc_updated_at_ms, Some(2_000_000));
    assert_eq!(s2.osc_state, None, "BiDi event must not write to rex-2");
    assert_eq!(s3.osc_state, None, "Rex event must never touch a tmux slot");

    // Root removal clears rex-1 cleanly.
    let cleared =
        ingest_rex_events_reader(&reg, Cursor::new(format!("{removed_root}\n")), || 2_500_000)
            .unwrap();
    assert_eq!(cleared, 1);
    let s1_after = reg
        .slots()
        .unwrap()
        .into_iter()
        .find(|s| s.slot_id == id_rex_1)
        .unwrap();
    assert_eq!(s1_after.osc_state, None);
    assert_eq!(s1_after.osc_updated_at_ms, None);
}

#[test]
fn rex_real_1_0_1_no_server_messages_and_spawn_benign_env_allowlist() {
    // A-I1: real rex 1.0.1 "no server" stderr messages make list() return Ok(vec![])
    // and kill() return idempotent Ok(()).
    let no_server_runner = FakeRexRunner::new(vec![
        Err(anyhow!(
            "rex ls failed: Error: no Rex server is running at /tmp/rex.sock, and autostart is disabled"
        )),
        Err(anyhow!("rex ls failed: No Rex server was running")),
        Err(anyhow!(
            "rex kill failed: Error: no Rex server is running at /tmp/rex.sock, and autostart is disabled"
        )),
        Err(anyhow!("rex kill failed: No Rex server was running")),
        // A-M3: spawn allows benign CC_MOSS_* and unset `-u ANTHROPIC_API_KEY`.
        Ok(
            r#"{"session_id":"session:ok-1","initial_windows":[{"window_id":"window:w-1","block_ids":["block:b-1"],"revision":1}]}"#
                .into(),
        ),
        Ok(r#"{"child":{"pid":5555}}"#.into()),
    ]);
    let backend = RexBackend::new(None, no_server_runner);
    assert_eq!(backend.list().unwrap(), vec![]);
    assert_eq!(backend.list().unwrap(), vec![]);

    let handle = HostHandle {
        backend: BackendKind::Rex,
        endpoint: None,
        session_id: Some("session:gone".into()),
        session_name: Some("gone".into()),
        pane_id: Some("block:gone".into()),
    };
    backend.kill(&handle).unwrap();
    backend.kill(&handle).unwrap();

    let spawned = backend
        .spawn(&SpawnSpec {
            name: "safe-env",
            cwd: "/work",
            argv: &[
                "/usr/bin/env",
                "-u",
                "ANTHROPIC_API_KEY",
                "HOME=/home/demo",
                "CC_MOSS_SLOT_ID=01JTESTSLOT000000000000001",
                "CC_MOSS_HOST_BACKEND=rex",
                "/bin/claude",
                "--name=safe-env",
            ],
        })
        .unwrap();
    assert_eq!(spawned.pid, 5555);
}

#[test]
fn rex_osc7501_bounded_reader_oversized_fields_and_clock_skew_guard() {
    // A-I3: oversized msg/title (> MAX_OSC7501_DETAIL_BYTES) rejected cleanly before base64 encoding.
    let huge = "x".repeat(128 * 1024);
    assert!(parse_rex_program_status_record(&json!({
        "state": "working",
        "msg": huge,
    }))
    .is_none());
    assert!(parse_rex_program_status_record(&json!({
        "state": "working",
        "title": huge,
    }))
    .is_none());

    // A-I3: direct parse_rex_program_status_event rejects > MAX_REX_EVENT_LINE_BYTES lines.
    let oversized_line = format!(
        r#"{{"type":"session_event","payload":{{"session_id":"session:rex-1","event":{{"type":"block_event","payload":{{"block_id":"block:b-1","creator_name":"com.superlogical.terminal","name":"program_status_changed","payload":{{"id":"","record":{{"state":"working","pad":"{}"}}}}}}}}}}}}"#,
        "A".repeat(MAX_REX_EVENT_LINE_BYTES + 1024)
    );
    assert!(oversized_line.len() > MAX_REX_EVENT_LINE_BYTES);
    assert!(parse_rex_program_status_event(&oversized_line).is_none());

    // Seed a running Rex slot to test streaming ingestion.
    let dir = tempfile::tempdir().unwrap();
    let mut reg = Registry::open(&dir.path().join("registry.db")).unwrap();
    let now = 5_000_000i64;
    reg.apply(
        &Event::Start {
            source: StartSource::Startup,
            session_id: "s-bounded".into(),
            cwd: "/work".into(),
            title: Some("bounded".into()),
            transcript_path: None,
        },
        &Context {
            pid: Some(4444),
            pid_start: Some("start-4444".into()),
            tmux: None,
            launch_args: None,
            provider: None,
            now_ms: now - 10_000,
        },
    )
    .unwrap();
    let slot_id = reg.slots().unwrap()[0].slot_id.clone();
    reg.set_host_handle(
        &slot_id,
        Some(&HostHandle {
            backend: BackendKind::Rex,
            endpoint: None,
            session_id: Some("session:rex-b".into()),
            session_name: Some("bounded".into()),
            pane_id: Some("block:b-b".into()),
        }),
    )
    .unwrap();

    let make_event = |state: &str, ts: i64| -> String {
        json!({
            "type": "session_event",
            "payload": {
                "session_id": "session:rex-b",
                "event": {
                    "type": "block_event",
                    "payload": {
                        "block_id": "block:b-b",
                        "creator_name": "com.superlogical.terminal",
                        "name": "program_status_changed",
                        "payload": {
                            "id": "",
                            "record": {
                                "state": state,
                                "updated_at_ms": ts
                            }
                        }
                    }
                }
            }
        })
        .to_string()
    };

    // A-I4 + A-I3 combined stream:
    // 1. Over-64KiB DoS line (must be skipped safely without OOM)
    // 2. Far-future timestamp now + 1h (must be rejected; must not pin osc_updated_at)
    // 3. i64::MAX timestamp (must be rejected; must not pin osc_updated_at)
    // 4. Stale expired timestamp now - 400s (must be rejected)
    // 5. Fresh valid event at `now` (MUST still apply cleanly!)
    let future_1h = make_event("error", now + 3_600_000);
    let future_max = make_event("error", i64::MAX);
    let stale_old = make_event("idle", now - 400_000);
    let valid_fresh = make_event("working", now);

    let stream =
        format!("{oversized_line}\n{future_1h}\n{future_max}\n{stale_old}\n{valid_fresh}\n");
    let applied = ingest_rex_events_reader(&reg, Cursor::new(stream), || now).unwrap();
    assert_eq!(
        applied, 1,
        "oversized, future-skewed, and stale events must be ignored while the following valid event applies"
    );
    let after = reg.slots().unwrap();
    assert_eq!(after[0].osc_state.as_deref(), Some("working"));
    assert_eq!(after[0].osc_updated_at_ms, Some(now));
}
