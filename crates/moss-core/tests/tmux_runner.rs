use std::cell::RefCell;
use std::collections::VecDeque;
use std::ffi::OsStr;
use std::os::unix::fs::PermissionsExt;

use anyhow::{anyhow, Result};
use moss_core::tmux::{
    attach_command, is_session_already_gone, parse_pane_pids, parse_role_pane_pids, parse_version,
    CaptureOptions, IsolatedSessionSpec, IsolatedStart, NewSessionFailure, PaneTopology, Runner,
    Socket, Tmux,
};

#[derive(Default)]
struct Recorder {
    calls: RefCell<Vec<Vec<String>>>,
    reply: String,
}

impl Runner for Recorder {
    fn run(&self, args: &[String]) -> Result<String> {
        self.calls.borrow_mut().push(args.to_vec());
        Ok(self.reply.clone())
    }
}

#[test]
fn new_client_switch_requires_same_socket_and_server_pid() {
    let tmux = Tmux::new(Recorder {
        reply: "/tmp/socket|:|42\n".into(),
        ..Recorder::default()
    });
    assert!(tmux.matches_client("/tmp/socket,42,0"));
    assert!(!tmux.matches_client("/tmp/other,42,0"));
    assert!(!tmux.matches_client("/tmp/socket,99,0"));
    assert!(!tmux.matches_client("/tmp/socket"));
}

#[test]
fn new_session_passes_argv_without_a_shell() {
    let t = Tmux::new(Recorder {
        reply: "4242|:|$3|:|%7\n".into(),
        ..Default::default()
    });
    let pane = t
        .new_session("h_job-a", "/work dir", &["claude", "--name=job a"])
        .unwrap();
    assert_eq!(
        (pane.pid, pane.session_id.as_str(), pane.pane_id.as_str()),
        (4242, "$3", "%7")
    );
    let call = &t.runner().calls.borrow()[0];
    assert_eq!(
        call[..5],
        [
            "new-session",
            "-d",
            "-P",
            "-F",
            "#{pane_pid}|:|#{session_id}|:|#{pane_id}|:|#{pane_start_command}"
        ]
    );
    assert_eq!(
        call[5..],
        ["-s", "h_job-a", "-c", "/work dir", "claude", "--name=job a"]
    );
}

#[test]
fn tmux_syntax_in_cwd_and_args_is_escaped() {
    let t = Tmux::new(Recorder {
        reply: "1|:|$0|:|%0\n".into(),
        ..Default::default()
    });
    t.new_session("s", "/a/C#;", &["claude", "--name=wip;"])
        .unwrap();
    let call = &t.runner().calls.borrow()[0];
    assert_eq!(call[8], r"/a/C##\;");
    assert_eq!(call[10], r"--name=wip\;");
}

#[test]
fn rename_targets_session_id_not_name() {
    let t = Tmux::new(Recorder::default());
    t.rename_session("$3", "h_job-b").unwrap();
    assert_eq!(
        t.runner().calls.borrow()[0],
        ["rename-session", "-t", "$3", "--", "h_job-b"]
    );
}

#[test]
fn session_names_parses_lines() {
    let t = Tmux::new(Recorder {
        reply: "a\nb\n".into(),
        ..Default::default()
    });
    assert_eq!(t.session_names().unwrap(), vec!["a", "b"]);
}

#[test]
fn access_probe_command() {
    let t = Tmux::new(Recorder {
        reply: "$0|:|main\n".into(),
        ..Default::default()
    });
    assert_eq!(
        t.probe_access("/a/it's here"),
        moss_core::tmux::Access::Readable
    );
    let calls = t.runner().calls.borrow();
    // The probe runs inside the server, whose macOS privacy grants are what matter.
    assert_eq!(calls[1][0], "run-shell");
    assert_eq!(
        calls[1][1],
        r#"test -r '/a/it'\''s here' && test -x '/a/it'\''s here'"#
    );
}

/// tmux 3.5 replaces control characters (tabs included) in `-F` output with
/// `_`, so fields are split on a printable separator; a tab inside a field
/// must survive as part of that field.
#[test]
fn pane_fields_survive_tmux_sanitising_tabs() {
    let t = Tmux::new(Recorder {
        reply: "77|:|$1|:|%2|:|claude --name=a_b\n".into(),
        ..Default::default()
    });
    let pane = t.new_session("s", "/w", &["claude"]).unwrap();
    assert_eq!(
        (pane.pid, pane.pane_id.as_str(), pane.start_command.as_str()),
        (77, "%2", "claude --name=a_b")
    );
}

#[test]
fn marking_is_per_session() {
    let t = Tmux::new(Recorder::default());
    t.mark_managed("$3").unwrap();
    assert_eq!(
        t.runner().calls.borrow()[0],
        ["set-option", "-t", "$3", "@managed-by", "cc-moss"]
    );
}

#[test]
fn managers_are_read_in_one_call() {
    let t = Tmux::new(Recorder {
        reply: "$1|:|cc-moss\n$2|:|\n".into(),
        ..Default::default()
    });
    let marks = t.managers().unwrap();
    assert_eq!(marks["$1"], "cc-moss");
    assert_eq!(marks["$2"], "");
    assert_eq!(
        t.runner().calls.borrow()[0],
        ["list-sessions", "-F", "#{session_id}|:|#{@managed-by}"]
    );
}

#[test]
fn unmarking_and_unsetting_name_are_per_session() {
    let t = Tmux::new(Recorder::default());
    t.unmark_managed("$3").unwrap();
    t.unset_display_name("$3").unwrap();
    let calls = t.runner().calls.borrow();
    assert_eq!(calls[0], ["set-option", "-u", "-t", "$3", "@managed-by"]);
    assert_eq!(calls[1], ["set-option", "-u", "-t", "$3", "@cc-moss-name"]);
}

#[test]
fn session_marks_are_read_in_one_call() {
    let t = Tmux::new(Recorder {
        reply: "$1|:|api|:|cc-moss\n$2|:||:|\n".into(),
        ..Default::default()
    });
    let marks = t.session_marks().unwrap();
    assert_eq!(marks["$1"], ("api".into(), "cc-moss".into()));
    assert_eq!(marks["$2"], ("".into(), "".into()));
    assert_eq!(
        t.runner().calls.borrow()[0],
        [
            "list-sessions",
            "-F",
            "#{session_id}|:|#{@cc-moss-name}|:|#{@managed-by}"
        ]
    );
}

#[derive(Default)]
struct ScriptedRunner {
    calls: RefCell<Vec<Vec<String>>>,
    replies: RefCell<VecDeque<Result<String>>>,
}

impl ScriptedRunner {
    fn new(replies: Vec<Result<String>>) -> Self {
        Self {
            calls: RefCell::new(Vec::new()),
            replies: RefCell::new(replies.into()),
        }
    }
}

impl Runner for ScriptedRunner {
    fn run(&self, args: &[String]) -> Result<String> {
        self.calls.borrow_mut().push(args.to_vec());
        self.replies
            .borrow_mut()
            .pop_front()
            .unwrap_or_else(|| Ok(String::new()))
    }
}

#[test]
fn isolated_socket_passes_dash_l_and_dev_null() {
    let isolated = Socket::Isolated("cc-moss-moss".into());
    assert_eq!(isolated.args(), ["-L", "cc-moss-moss", "-f", "/dev/null"]);

    let cmd_iso = attach_command(&isolated, "$1");
    let args_iso: Vec<&str> = cmd_iso
        .get_args()
        .map(|a| a.to_str().expect("utf-8 arg"))
        .collect();
    assert_eq!(
        args_iso,
        [
            "-u",
            "-L",
            "cc-moss-moss",
            "-f",
            "/dev/null",
            "attach-session",
            "-t",
            "$1"
        ]
    );
    let envs_iso: Vec<(&OsStr, Option<&OsStr>)> = cmd_iso.get_envs().collect();
    assert!(envs_iso.contains(&(OsStr::new("TMUX"), None)));
    assert!(envs_iso.contains(&(OsStr::new("TMUX_PANE"), None)));

    for (sock, expected_args) in [
        (Socket::Default, vec!["attach-session", "-t", "$2"]),
        (
            Socket::Name("work".into()),
            vec!["-L", "work", "attach-session", "-t", "$2"],
        ),
        (
            Socket::Path("/tmp/tmux-501/default".into()),
            vec!["-S", "/tmp/tmux-501/default", "attach-session", "-t", "$2"],
        ),
    ] {
        let cmd = attach_command(&sock, "$2");
        let args: Vec<&str> = cmd
            .get_args()
            .map(|a| a.to_str().expect("utf-8 arg"))
            .collect();
        assert_eq!(args, expected_args, "socket {sock:?} must not pass -u");
        let envs: Vec<(&OsStr, Option<&OsStr>)> = cmd.get_envs().collect();
        assert!(envs.contains(&(OsStr::new("TMUX"), None)));
        assert!(envs.contains(&(OsStr::new("TMUX_PANE"), None)));
    }
}

#[test]
fn parse_version_handles_suffixes_and_rejects_garbage() {
    assert_eq!(parse_version("tmux 3.5a\n"), Some((3, 5)));
    assert_eq!(parse_version("tmux 3.4\n"), Some((3, 4)));
    assert_eq!(parse_version("tmux 3.10-rc1\n"), Some((3, 10)));
    assert_eq!(parse_version("tmux 3\n"), None);
    assert_eq!(parse_version("tmux 3.\n"), None);
    assert_eq!(parse_version("tmux 3.a\n"), None);
    assert_eq!(parse_version("tmux next\n"), None);
    assert_eq!(parse_version("screen 4.09\n"), None);
    assert_eq!(parse_version(""), None);
    assert_eq!(parse_version("garbage"), None);
}

#[test]
fn capture_pane_options_build_exact_args() {
    let t = Tmux::new(Recorder {
        reply: "hello\n".into(),
        ..Default::default()
    });
    assert_eq!(
        t.capture_pane("%1", CaptureOptions::default()).unwrap(),
        "hello\n"
    );
    t.capture_pane(
        "%1",
        CaptureOptions {
            escape_sequences: true,
            start_line: None,
        },
    )
    .unwrap();
    t.capture_pane(
        "%2",
        CaptureOptions {
            escape_sequences: false,
            start_line: Some(-50),
        },
    )
    .unwrap();
    t.capture_pane(
        "%3",
        CaptureOptions {
            escape_sequences: true,
            start_line: Some(-120),
        },
    )
    .unwrap();

    let calls = t.runner().calls.borrow();
    assert_eq!(calls[0], ["capture-pane", "-p", "-J", "-t", "%1"]);
    assert_eq!(calls[1], ["capture-pane", "-p", "-J", "-e", "-t", "%1"]);
    assert_eq!(
        calls[2],
        ["capture-pane", "-p", "-J", "-S", "-50", "-t", "%2"]
    );
    assert_eq!(
        calls[3],
        ["capture-pane", "-p", "-J", "-e", "-S", "-120", "-t", "%3"]
    );
}

#[test]
fn paste_text_writes_0600_loads_pastes_and_cleans_up_on_error() {
    struct InspectRunner {
        calls: RefCell<Vec<Vec<String>>>,
        observed_mode: RefCell<Option<u32>>,
        observed_content: RefCell<Option<String>>,
        fail_paste: bool,
        fail_load: bool,
    }
    impl Runner for InspectRunner {
        fn run(&self, args: &[String]) -> Result<String> {
            self.calls.borrow_mut().push(args.to_vec());
            if args.first().map(String::as_str) == Some("load-buffer") {
                let path = args.last().expect("load-buffer file arg");
                let meta = std::fs::metadata(path).expect("scratch file exists during load-buffer");
                *self.observed_mode.borrow_mut() = Some(meta.permissions().mode() & 0o777);
                *self.observed_content.borrow_mut() = Some(std::fs::read_to_string(path).unwrap());
                if self.fail_load {
                    return Err(anyhow!("tmux load-buffer failed"));
                }
            }
            if args.first().map(String::as_str) == Some("paste-buffer") && self.fail_paste {
                return Err(anyhow!("tmux paste-buffer failed: can't find pane"));
            }
            Ok(String::new())
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let scratch = dir.path().join("send-test.txt");

    // 1. Success path: writes 0600, passes `--`, removes scratch file.
    let ok_tmux = Tmux::new(InspectRunner {
        calls: RefCell::new(Vec::new()),
        observed_mode: RefCell::new(None),
        observed_content: RefCell::new(None),
        fail_paste: false,
        fail_load: false,
    });
    ok_tmux
        .paste_text("%7", "buf-ok", &scratch, "line1\nline2")
        .unwrap();
    assert_eq!(*ok_tmux.runner().observed_mode.borrow(), Some(0o600));
    assert_eq!(
        ok_tmux.runner().observed_content.borrow().as_deref(),
        Some("line1\nline2")
    );
    assert!(
        !scratch.exists(),
        "scratch file must be removed after paste"
    );
    let ok_calls = ok_tmux.runner().calls.borrow();
    assert_eq!(
        ok_calls[0],
        [
            "load-buffer",
            "-b",
            "buf-ok",
            "--",
            scratch.to_str().unwrap()
        ]
    );
    assert_eq!(
        ok_calls[1],
        ["paste-buffer", "-p", "-d", "-r", "-b", "buf-ok", "-t", "%7"]
    );
    assert_eq!(ok_calls.len(), 2);

    // 2. paste-buffer error: cleans up scratch file AND calls delete-buffer.
    let err_tmux = Tmux::new(InspectRunner {
        calls: RefCell::new(Vec::new()),
        observed_mode: RefCell::new(None),
        observed_content: RefCell::new(None),
        fail_paste: true,
        fail_load: false,
    });
    assert!(err_tmux
        .paste_text("%7", "buf-err", &scratch, "hello")
        .is_err());
    assert!(
        !scratch.exists(),
        "scratch file must be removed on paste error"
    );
    let err_calls = err_tmux.runner().calls.borrow();
    assert_eq!(err_calls.len(), 3);
    assert_eq!(err_calls[2], ["delete-buffer", "-b", "buf-err"]);

    // 3. load-buffer error: still cleans up scratch file and does not paste.
    let load_err_tmux = Tmux::new(InspectRunner {
        calls: RefCell::new(Vec::new()),
        observed_mode: RefCell::new(None),
        observed_content: RefCell::new(None),
        fail_paste: false,
        fail_load: true,
    });
    assert!(load_err_tmux
        .paste_text("%7", "buf-load-err", &scratch, "hello")
        .is_err());
    assert!(
        !scratch.exists(),
        "scratch file must be removed on load-buffer error"
    );
    assert_eq!(load_err_tmux.runner().calls.borrow().len(), 1);

    // 4. Relative scratch_file paths are refused (NOT_ABSOLUTE) without touching the runner.
    let rel_tmux = Tmux::new(Recorder::default());
    for rel in [
        std::path::Path::new("relative-scratch-dir/send-test.txt"),
        std::path::Path::new("bare-send-test.txt"),
    ] {
        let err = rel_tmux
            .paste_text("%7", "buf-rel", rel, "secret")
            .unwrap_err();
        let msg = format!("{err:#}");
        assert!(
            msg.contains("HOME") && msg.contains("CC_MOSS_STATE_DIR"),
            "expected NOT_ABSOLUTE error, got: {msg}"
        );
        assert!(!rel.exists());
    }
    assert!(!std::path::Path::new("relative-scratch-dir").exists());
    assert!(rel_tmux.runner().calls.borrow().is_empty());

    // 5. Shared root directories (/tmp, temp_dir) are refused directly without changing their permissions.
    let tmp_mode_before = std::fs::metadata("/tmp").unwrap().permissions().mode() & 0o7777;
    let temp_dir = std::env::temp_dir();
    let temp_mode_before = std::fs::metadata(&temp_dir).unwrap().permissions().mode() & 0o7777;
    assert!(rel_tmux
        .paste_text(
            "%7",
            "buf-tmp",
            std::path::Path::new("/tmp/send-test.txt"),
            "hi"
        )
        .is_err());
    assert!(rel_tmux
        .paste_text("%7", "buf-tmpdir", &temp_dir.join("send-test.txt"), "hi")
        .is_err());
    assert!(rel_tmux.runner().calls.borrow().is_empty());
    assert_eq!(
        std::fs::metadata("/tmp").unwrap().permissions().mode() & 0o7777,
        tmp_mode_before
    );
    assert_eq!(
        std::fs::metadata(&temp_dir).unwrap().permissions().mode() & 0o7777,
        temp_mode_before
    );

    // 6. A private subdir under temp_dir is tightened to 0700 without touching /tmp or temp_dir.
    let loose_sub = dir.path().join("loose-sub");
    std::fs::create_dir(&loose_sub).unwrap();
    std::fs::set_permissions(&loose_sub, std::fs::Permissions::from_mode(0o755)).unwrap();
    let sub_scratch = loose_sub.join("sub-send.txt");
    let sub_tmux = Tmux::new(Recorder::default());
    sub_tmux
        .paste_text("%7", "buf-sub", &sub_scratch, "private payload")
        .unwrap();
    assert_eq!(
        std::fs::metadata(&loose_sub).unwrap().permissions().mode() & 0o777,
        0o700
    );
    assert!(!sub_scratch.exists());
    assert_eq!(
        std::fs::metadata("/tmp").unwrap().permissions().mode() & 0o7777,
        tmp_mode_before
    );
    assert_eq!(
        std::fs::metadata(&temp_dir).unwrap().permissions().mode() & 0o7777,
        temp_mode_before
    );
}

#[test]
fn resize_window_manual_ignores_window_size_option_error_and_still_resizes() {
    let t = Tmux::new(ScriptedRunner::new(vec![
        Err(anyhow!(
            "tmux set-option failed: invalid option: window-size"
        )),
        Ok(String::new()),
    ]));
    t.resize_window_manual("=moss:", 120, 40).unwrap();
    let calls = t.runner().calls.borrow();
    assert_eq!(calls.len(), 2);
    assert_eq!(
        calls[0],
        ["set-option", "-w", "-t", "=moss:", "window-size", "manual"]
    );
    assert_eq!(
        calls[1],
        ["resize-window", "-t", "=moss:", "-x", "120", "-y", "40"]
    );
}

#[test]
fn send_literal_and_send_key_and_type_line_delegate_cleanly() {
    let t = Tmux::new(Recorder::default());
    t.send_literal("%4", "-leading-dash").unwrap();
    t.send_key("%4", "Escape").unwrap();
    t.type_line("%4", "hello world").unwrap();

    let calls = t.runner().calls.borrow();
    assert_eq!(
        calls[0],
        ["send-keys", "-t", "%4", "-l", "--", "-leading-dash"]
    );
    assert_eq!(calls[1], ["send-keys", "-t", "%4", "Escape"]);
    assert_eq!(
        calls[2],
        ["send-keys", "-t", "%4", "-l", "--", "hello world"]
    );
    assert_eq!(calls[3], ["send-keys", "-t", "%4", "Enter"]);
}

#[test]
fn pane_pids_and_role_pane_pids_parse_and_filter() {
    let me = std::process::id();
    let raw_pids = format!("0\n1\n-7\n{me}\n4242\n 9001 \n4242\nnope\n");
    assert_eq!(parse_pane_pids(&raw_pids), vec![4242, 9001]);

    let raw_roles =
        format!("moss|4242\nmoss-worker|9001\n|7777\nmoss|{me}\nmoss|4243\nmoss|4242\n");
    assert_eq!(parse_role_pane_pids(&raw_roles, "moss"), vec![4242, 4243]);

    let t = Tmux::new(ScriptedRunner::new(vec![Ok(raw_pids), Ok(raw_roles)]));
    assert_eq!(t.pane_pids("$1"), vec![4242, 9001]);
    assert_eq!(t.role_pane_pids("@cc-moss-role", "moss"), vec![4242, 4243]);

    let calls = t.runner().calls.borrow();
    assert_eq!(
        calls[0],
        ["list-panes", "-s", "-t", "$1", "-F", "#{pane_pid}"]
    );
    assert_eq!(
        calls[1],
        ["list-panes", "-a", "-F", "#{@cc-moss-role}|#{pane_pid}"]
    );
}

#[test]
fn sessions_checked_distinguishes_no_server_from_timeout_or_error() {
    let ok = Tmux::new(ScriptedRunner::new(vec![Ok(
        "$1|:|alpha\n$2|:|beta\n".into()
    )]));
    let map = ok.sessions_checked().expect("live sessions");
    assert_eq!(map.get("$1").map(String::as_str), Some("alpha"));
    assert_eq!(map.get("$2").map(String::as_str), Some("beta"));

    let no_server = Tmux::new(ScriptedRunner::new(vec![Err(anyhow!(
        "tmux list-sessions failed: no server running on /tmp/tmux-501/default"
    ))]));
    assert_eq!(no_server.sessions_checked(), Some(Default::default()));

    let no_file = Tmux::new(ScriptedRunner::new(vec![Err(anyhow!(
        "tmux list-sessions failed: error connecting to /tmp/sock (No such file or directory)"
    ))]));
    assert_eq!(no_file.sessions_checked(), Some(Default::default()));

    let timed_out = Tmux::new(ScriptedRunner::new(vec![Err(anyhow!(
        "tmux list-sessions did not finish"
    ))]));
    assert_eq!(timed_out.sessions_checked(), None);

    let perm_denied = Tmux::new(ScriptedRunner::new(vec![Err(anyhow!(
        "tmux list-sessions failed: Permission denied"
    ))]));
    assert_eq!(perm_denied.sessions_checked(), None);

    // Also verify is_session_already_gone error classification.
    assert!(is_session_already_gone(&anyhow!(
        "tmux kill-session failed: can't find session: $9"
    )));
    assert!(is_session_already_gone(&anyhow!(
        "tmux kill-session failed: cannot find session: $9"
    )));
    assert!(is_session_already_gone(&anyhow!(
        "tmux kill-session failed: no server running"
    )));
    assert!(is_session_already_gone(&anyhow!(
        "tmux kill-session failed: error connecting to /tmp/s (No such file or directory)"
    )));
    assert!(!is_session_already_gone(&anyhow!(
        "tmux kill-session failed: Permission denied"
    )));
    assert!(!is_session_already_gone(&anyhow!(
        "tmux kill-session did not finish"
    )));
}

#[test]
fn pane_dead_or_gone_topology_probe_and_current_path_verify_target_id() {
    // 1. pane_dead_or_gone: alive match -> false; dead -> true; fallback wrong pane_id -> true; err -> true.
    let t = Tmux::new(ScriptedRunner::new(vec![
        Ok("%5|:|0\n".into()),
        Ok("%5|:|1\n".into()),
        Ok("%9|:|0\n".into()),
        Err(anyhow!("can't find pane: %5")),
    ]));
    assert!(!t.pane_dead_or_gone("%5"));
    assert!(t.pane_dead_or_gone("%5"));
    assert!(
        t.pane_dead_or_gone("%5"),
        "fallback pane_id must count as gone"
    );
    assert!(t.pane_dead_or_gone("%5"));

    // 2. PaneTopology strict parser & pane_topology method.
    let topo = PaneTopology::parse("%1|$2|@3|10|20|0\n", "%1").unwrap();
    assert_eq!(topo.pane_id, "%1");
    assert_eq!(topo.session_id, "$2");
    assert_eq!(topo.window_id, "@3");
    assert_eq!(topo.server_pid, 10);
    assert_eq!(topo.root_pid, Some(20));
    assert!(!topo.dead);
    assert!(PaneTopology::parse("%9|$2|@3|10|20|0\n", "%1").is_none());
    assert!(PaneTopology::parse("%1|$2|@3|10||0\n", "%1").is_none());
    let dead_topo = PaneTopology::parse("%1|$2|@3|10||1\n", "%1").unwrap();
    assert!(dead_topo.dead && dead_topo.root_pid.is_none());

    let t_topo = Tmux::new(ScriptedRunner::new(vec![
        Ok("%1|$2|@3|10|20|0\n".into()),
        Ok("%9|$2|@3|10|20|0\n".into()),
    ]));
    assert_eq!(t_topo.pane_topology("%1"), Some(topo));
    assert_eq!(t_topo.pane_topology("%1"), None);

    // 3. pane_probe 9-field parsing + target verification.
    let t_probe = Tmux::new(ScriptedRunner::new(vec![
        Ok("%7|:|1|:|137|:|SIGKILL|:|$2|:|1700000100|:|1700000000|:|4321|:|zsh\n".into()),
        Ok("%9|:|0|:||:||:|$2|:|1700000100|:|1700000000|:|4321|:|zsh\n".into()),
    ]));
    let probe = t_probe.pane_probe("%7").unwrap();
    assert_eq!(probe.pane_id, "%7");
    assert!(probe.dead);
    assert_eq!(probe.dead_status, "137");
    assert_eq!(probe.dead_signal, "SIGKILL");
    assert_eq!(probe.session_id, "$2");
    assert_eq!(probe.session_created_secs, Some(1_700_000_100));
    assert_eq!(probe.server_start_secs, Some(1_700_000_000));
    assert_eq!(probe.pane_pid, Some(4321));
    assert_eq!(probe.pane_current_command, "zsh");
    assert_eq!(
        t_probe.pane_probe("%7"),
        None,
        "fallback pane_id must be rejected"
    );

    // 4. pane_current_path: strips whitespace, rejects empty & wrong pane_id.
    let t_path = Tmux::new(ScriptedRunner::new(vec![
        Ok("%4|:|/work/repo \n".into()),
        Ok("%4|:|   \n".into()),
        Ok("%8|:|/work/wrong\n".into()),
    ]));
    assert_eq!(
        t_path.pane_current_path("%4").as_deref(),
        Some("/work/repo")
    );
    assert_eq!(t_path.pane_current_path("%4"), None);
    assert_eq!(t_path.pane_current_path("%4"), None);
}

#[test]
fn new_isolated_session_builds_atomic_chain_and_maps_duplicate() {
    let env = vec!["CC_MOSS_ROLE=moss".to_string(), "FOO=bar;".to_string()];

    // 1. Moss configuration (display_name + lock_keys + `#`/`;` escaping).
    let moss_tmux = Tmux::new(ScriptedRunner::new(vec![Ok(String::new())]));
    let moss_start = moss_tmux
        .new_isolated_session(&IsolatedSessionSpec {
            session_name: "moss",
            cwd: "/work/C#;",
            columns: 100,
            rows: 50,
            env: &env,
            argv: &["claude", "--prompt=hi;"],
            role_option: "@cc-moss-role",
            role_value: "moss",
            display_name: Some("Moss"),
            lock_keys: true,
        })
        .unwrap();
    assert_eq!(moss_start, IsolatedStart::Started);
    let call = &moss_tmux.runner().calls.borrow()[0];
    assert_eq!(
        &call[..10],
        [
            "new-session",
            "-d",
            "-x",
            "100",
            "-y",
            "50",
            "-s",
            "moss",
            "-c",
            r"/work/C##\;",
        ]
    );
    assert_eq!(
        &call[10..16],
        [
            "-e",
            "CC_MOSS_ROLE=moss",
            "-e",
            r"FOO=bar\;",
            "claude",
            r"--prompt=hi\;",
        ]
    );
    // Unescaped command separator `;` must begin the atomic option chain.
    assert_eq!(call[16], ";");
    assert!(call
        .windows(4)
        .any(|w| w == ["set-option", "-p", "-t", "=moss:"]));
    assert!(call.windows(3).any(|w| w == ["@cc-moss-name", "Moss", ";"]));
    assert!(call.windows(3).any(|w| w == ["set-titles", "on", ";"]));
    assert!(call.windows(3).any(|w| w == ["unbind-key", "-a", "-T"]));
    assert!(call
        .windows(4)
        .any(|w| w == ["bind-key", "-T", "prefix", "d"]));

    // 2. Worker configuration (no display_name, no lock_keys) + DuplicateName mapping.
    let worker_tmux = Tmux::new(ScriptedRunner::new(vec![
        Ok(String::new()),
        Err(NewSessionFailure::DuplicateName.into()),
        Err(anyhow!("tmux new-session failed: duplicate session: w-1")),
    ]));
    let worker_spec = IsolatedSessionSpec {
        session_name: "w-1",
        cwd: "/work/worker",
        columns: 100,
        rows: 50,
        env: &[],
        argv: &["claude"],
        role_option: "@cc-moss-role",
        role_value: "moss-worker",
        display_name: None,
        lock_keys: false,
    };
    assert_eq!(
        worker_tmux.new_isolated_session(&worker_spec).unwrap(),
        IsolatedStart::Started
    );
    {
        let calls = worker_tmux.runner().calls.borrow();
        let wcall = &calls[0];
        assert!(!wcall.iter().any(|a| a == "@cc-moss-name"));
        assert!(!wcall.iter().any(|a| a == "unbind-key"));
        assert!(wcall.ends_with(&["window-size".to_string(), "manual".to_string()]));
    }
    assert_eq!(
        worker_tmux.new_isolated_session(&worker_spec).unwrap(),
        IsolatedStart::DuplicateSession
    );
    assert_eq!(
        worker_tmux.new_isolated_session(&worker_spec).unwrap(),
        IsolatedStart::DuplicateSession
    );
}
