use std::cell::RefCell;
use std::collections::VecDeque;
use std::ffi::OsStr;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::Duration;

use anyhow::{anyhow, Result};
use moss_core::event::{Context, Event, StartSource, TmuxLoc};
use moss_core::host::{
    BackendKind, Capabilities, HostBackend, HostCaptureOptions, HostEnv, HostHandle, SendTextMode,
    SendTextOptions, SpawnSpec, TmuxBackend,
};
use moss_core::registry::{NewerSchema, Registry};
use moss_core::slot::{Notes, Slot, Status};
use moss_core::tmux::{NewSessionFailure, Runner, Socket, Tmux};
use rusqlite::Connection;

struct FakeRunner {
    calls: RefCell<Vec<Vec<String>>>,
    replies: RefCell<VecDeque<Result<String>>>,
}

impl FakeRunner {
    fn new(replies: Vec<Result<String>>) -> Self {
        Self {
            calls: RefCell::new(Vec::new()),
            replies: RefCell::new(replies.into()),
        }
    }
}

impl Runner for FakeRunner {
    fn run(&self, args: &[String]) -> Result<String> {
        self.calls.borrow_mut().push(args.to_vec());
        self.replies
            .borrow_mut()
            .pop_front()
            .unwrap_or_else(|| Ok(String::new()))
    }
}

#[test]
fn backend_kind_and_host_handle_roundtrip_and_tmux_loc_conversion() {
    assert_eq!(BackendKind::default(), BackendKind::Tmux);
    assert_eq!(BackendKind::Tmux.as_str(), "tmux");
    assert_eq!(BackendKind::Rex.as_str(), "rex");
    assert_eq!(BackendKind::parse("tmux"), Some(BackendKind::Tmux));
    assert_eq!(BackendKind::parse("rex"), Some(BackendKind::Rex));
    assert_eq!(BackendKind::parse("unknown"), None);
    assert_eq!(BackendKind::parse(""), None);

    // Full TmuxLoc <-> HostHandle lossless roundtrip + JSON encode/decode.
    let full_loc = TmuxLoc {
        socket: "/tmp/tmux-501/default".into(),
        session_id: Some("$3".into()),
        session_name: Some("dev".into()),
        pane_id: "%7".into(),
    };
    let handle = HostHandle::from_tmux_loc(&full_loc);
    assert_eq!(handle.backend, BackendKind::Tmux);
    assert_eq!(handle.to_tmux_loc(), Some(full_loc.clone()));
    let encoded = handle.encode();
    assert_eq!(HostHandle::decode(&encoded), Some(handle.clone()));

    // Partial TmuxLoc with session_id: None / session_name: None.
    let partial_loc = TmuxLoc {
        socket: "/tmp/tmux-501/default".into(),
        session_id: None,
        session_name: None,
        pane_id: "%9".into(),
    };
    let partial_handle = HostHandle::from_tmux_loc(&partial_loc);
    assert_eq!(partial_handle.session_id, None);
    assert_eq!(partial_handle.session_name, None);
    assert_eq!(partial_handle.to_tmux_loc(), Some(partial_loc.clone()));
    assert_eq!(
        HostHandle::decode(&partial_handle.encode()),
        Some(partial_handle)
    );

    // Empty socket or pane_id is filtered to None symmetrically with to_tmux_loc.
    let empty_fields = HostHandle::from_tmux_loc(&TmuxLoc {
        socket: String::new(),
        session_id: Some("$1".into()),
        session_name: Some("dev".into()),
        pane_id: String::new(),
    });
    assert_eq!(empty_fields.endpoint, None);
    assert_eq!(empty_fields.pane_id, None);
    assert_eq!(empty_fields.to_tmux_loc(), None);

    // Foreign backend or missing pane_id/endpoint cannot become a TmuxLoc.
    let rex_handle = HostHandle {
        backend: BackendKind::Rex,
        endpoint: Some("unix:///tmp/rex.sock".into()),
        session_id: Some("rex-1".into()),
        session_name: Some("rex-dev".into()),
        pane_id: Some("p-1".into()),
    };
    assert_eq!(rex_handle.to_tmux_loc(), None);
    assert_eq!(HostHandle::decode("not-json"), None);

    // Slot::resolved_host_handle prefers encoded host_handle and falls back to legacy slot.tmux.
    let mut slot = Slot {
        slot_id: "01J00000000000000000000001".into(),
        agent: "claude".into(),
        session_id: "s-1".into(),
        session_ids: vec!["s-1".into()],
        name: Some("work".into()),
        cwd: "/work".into(),
        pid: Some(1234),
        pid_start: None,
        tmux: Some(full_loc.clone()),
        status: Status::Running,
        end_reason: None,
        notes: Notes::default(),
        launch_args: Vec::new(),
        transcript_path: None,
        busy: false,
        attention: None,
        last_prompt: None,
        restore_started_at_ms: None,
        role: None,
        created_at_ms: 1_000,
        last_active_at_ms: 1_000,
        ended_at_ms: None,
        archived_at_ms: None,
        archived_by: None,
        provider_started: None,
        provider_seen_keys: None,
        osc_state: None,
        osc_updated_at_ms: None,
        backend: BackendKind::Tmux,
        host_handle: None,
        context_usage: None,
        stop_notify_muted: false,
    };
    assert_eq!(slot.resolved_host_handle(), Some(handle.clone()));

    slot.host_handle = Some(rex_handle.encode());
    assert_eq!(slot.resolved_host_handle(), Some(rex_handle.clone()));

    // Corrupted JSON falls back cleanly to slot.tmux only when backend == Tmux.
    slot.host_handle = Some("{bad-json".into());
    assert_eq!(slot.resolved_host_handle(), Some(handle));

    // Non-tmux backend must never fall back to residual slot.tmux when host_handle is None or corrupt.
    slot.backend = BackendKind::Rex;
    slot.host_handle = None;
    assert_eq!(slot.resolved_host_handle(), None);

    slot.host_handle = Some("{bad-json".into());
    assert_eq!(slot.resolved_host_handle(), None);

    slot.host_handle = Some(rex_handle.encode());
    assert_eq!(slot.resolved_host_handle(), Some(rex_handle));

    slot.backend = BackendKind::Tmux;
    slot.host_handle = None;
    slot.tmux = None;
    assert_eq!(slot.resolved_host_handle(), None);
}

#[test]
fn tmux_backend_implements_full_host_backend_contract_with_fake_runner() {
    let dir = tempfile::tempdir().unwrap();
    let socket = Socket::Path("/tmp/tmux-501/default".into());
    let runner = FakeRunner::new(vec![
        // 1. spawn ok
        Ok("4242|:|$3|:|%7|:|claude --name=work\n".into()),
        // 2. spawn DuplicateName
        Err(NewSessionFailure::DuplicateName.into()),
        // 3. spawn Unconfirmed
        Err(NewSessionFailure::Unconfirmed.into()),
        // 4. send_text Literal
        Ok(String::new()),
        // 5. send_text BracketedPaste (load-buffer + paste-buffer)
        Ok(String::new()),
        Ok(String::new()),
        // 6. send_key
        Ok(String::new()),
        // 7. capture (with escape_sequences + tail_lines)
        Ok("line1\nline2\n".into()),
        // 8. kill ok
        Ok(String::new()),
        // 9. kill already-gone -> idempotent Ok(())
        Err(anyhow!("tmux kill-session failed: can't find session: $3")),
        // 10. kill real error (permission denied) -> Err
        Err(anyhow!("tmux kill-session failed: Permission denied")),
        // 11. list ok
        Ok("$3|:|work|:|1700000000|:|1|:|/work\n".into()),
        // 12. list no server -> Ok(vec![])
        Err(anyhow!("tmux list-sessions failed: no server running")),
        // 13. list real error -> Err
        Err(anyhow!("tmux list-sessions did not finish")),
        // 14. locate_from_env ok
        Ok("%7|:|$3|:|work\n".into()),
        // 15. locate_from_env best-effort failure still returns handle with None session meta
        Err(anyhow!("tmux display-message did not finish")),
    ]);
    let backend = TmuxBackend::new(socket.clone(), Tmux::new(runner));

    assert_eq!(backend.kind(), BackendKind::Tmux);
    assert_eq!(
        backend.capabilities(),
        Capabilities {
            respawn_in_place: true,
            sync_name: true,
            osc_status: true,
        }
    );
    assert_eq!(backend.socket(), &socket);

    // 1-3. spawn
    let spawned = backend
        .spawn(&SpawnSpec {
            name: "work",
            cwd: "/work",
            argv: &["claude", "--name=work"],
        })
        .unwrap();
    assert_eq!(spawned.pid, 4242);
    assert_eq!(spawned.start_command, "claude --name=work");
    assert_eq!(spawned.handle.backend, BackendKind::Tmux);
    assert_eq!(
        spawned.handle.endpoint.as_deref(),
        Some("/tmp/tmux-501/default")
    );
    assert_eq!(spawned.handle.session_id.as_deref(), Some("$3"));
    assert_eq!(spawned.handle.session_name.as_deref(), Some("work"));
    assert_eq!(spawned.handle.pane_id.as_deref(), Some("%7"));

    let dup_err = backend
        .spawn(&SpawnSpec {
            name: "work",
            cwd: "/work",
            argv: &["claude"],
        })
        .unwrap_err();
    assert_eq!(
        dup_err.downcast_ref::<NewSessionFailure>(),
        Some(&NewSessionFailure::DuplicateName)
    );
    let unc_err = backend
        .spawn(&SpawnSpec {
            name: "work",
            cwd: "/work",
            argv: &["claude"],
        })
        .unwrap_err();
    assert_eq!(
        unc_err.downcast_ref::<NewSessionFailure>(),
        Some(&NewSessionFailure::Unconfirmed)
    );

    // attach_command
    let attach = backend.attach_command(&spawned.handle).unwrap();
    let attach_args: Vec<&str> = attach.get_args().map(|a| a.to_str().unwrap()).collect();
    assert_eq!(
        attach_args,
        ["-S", "/tmp/tmux-501/default", "attach-session", "-t", "$3"]
    );
    let attach_envs: Vec<(&OsStr, Option<&OsStr>)> = attach.get_envs().collect();
    assert!(attach_envs.contains(&(OsStr::new("TMUX"), None)));
    assert!(attach_envs.contains(&(OsStr::new("TMUX_PANE"), None)));

    // 4-5. send_text Literal & BracketedPaste
    backend
        .send_text(
            &spawned.handle,
            "hello",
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
                scratch_dir: Some(dir.path()),
                buffer_name: Some("test-buf"),
            },
        )
        .unwrap();

    // 6. send_key
    backend.send_key(&spawned.handle, "Enter").unwrap();

    // 7. capture
    let captured = backend
        .capture(
            &spawned.handle,
            HostCaptureOptions {
                escape_sequences: true,
                tail_lines: Some(40),
            },
        )
        .unwrap();
    assert_eq!(captured, "line1\nline2\n");

    // 8-10. kill (ok, already-gone idempotent, real error propagated)
    backend.kill(&spawned.handle).unwrap();
    backend.kill(&spawned.handle).unwrap();
    assert!(backend.kill(&spawned.handle).is_err());

    // 11-13. list (ok, no-server -> empty, real error propagated)
    let sessions = backend.list().unwrap();
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].name, "work");
    assert_eq!(sessions[0].handle.session_id.as_deref(), Some("$3"));
    assert_eq!(sessions[0].activity_ms, 1_700_000_000_000);
    assert!(sessions[0].attached);
    assert_eq!(sessions[0].path, "/work");
    assert!(backend.list().unwrap().is_empty());
    assert!(backend.list().is_err());

    // 14-15. locate_from_env
    let env = HostEnv {
        tmux: Some("/tmp/tmux-501/default,123,0".into()),
        tmux_pane: Some("%7".into()),
        rex_block: None,
        rex_session_id: None,
    };
    let located = backend.locate_from_env(&env).unwrap();
    assert_eq!(located.backend, BackendKind::Tmux);
    assert_eq!(located.endpoint.as_deref(), Some("/tmp/tmux-501/default"));
    assert_eq!(located.session_id.as_deref(), Some("$3"));
    assert_eq!(located.session_name.as_deref(), Some("work"));
    assert_eq!(located.pane_id.as_deref(), Some("%7"));

    let fallback = backend.locate_from_env(&env).unwrap();
    assert_eq!(fallback.session_id, None);
    assert_eq!(fallback.session_name, None);
    assert_eq!(fallback.pane_id.as_deref(), Some("%7"));

    // Missing TMUX or TMUX_PANE returns None without invoking runner.
    assert!(backend.locate_from_env(&HostEnv::default()).is_none());
}

#[test]
fn tmux_backend_rejects_foreign_backend_handle_and_missing_target() {
    let backend = TmuxBackend::new(Socket::Default, Tmux::new(FakeRunner::new(vec![])));

    let rex_handle = HostHandle {
        backend: BackendKind::Rex,
        endpoint: Some("unix:///tmp/rex.sock".into()),
        session_id: Some("rex-1".into()),
        session_name: Some("rex-dev".into()),
        pane_id: Some("%1".into()),
    };
    assert!(TmuxBackend::for_handle(&rex_handle, Duration::from_secs(3)).is_err());
    assert!(backend.attach_command(&rex_handle).is_err());
    assert!(backend
        .send_text(
            &rex_handle,
            "hi",
            &SendTextOptions {
                mode: SendTextMode::Literal,
                scratch_dir: None,
                buffer_name: None,
            },
        )
        .is_err());
    assert!(backend.send_key(&rex_handle, "Enter").is_err());
    assert!(backend
        .capture(&rex_handle, HostCaptureOptions::default())
        .is_err());
    assert!(backend.kill(&rex_handle).is_err());

    // Tmux handles with missing targets must fail closed without touching the runner.
    let no_pane = HostHandle {
        backend: BackendKind::Tmux,
        endpoint: Some("/tmp/tmux-501/default".into()),
        session_id: Some("$1".into()),
        session_name: Some("work".into()),
        pane_id: None,
    };
    assert!(backend
        .send_text(
            &no_pane,
            "hi",
            &SendTextOptions {
                mode: SendTextMode::Literal,
                scratch_dir: None,
                buffer_name: None,
            },
        )
        .is_err());
    assert!(backend.send_key(&no_pane, "Enter").is_err());
    assert!(backend
        .capture(&no_pane, HostCaptureOptions::default())
        .is_err());

    let no_session = HostHandle {
        backend: BackendKind::Tmux,
        endpoint: Some("/tmp/tmux-501/default".into()),
        session_id: None,
        session_name: None,
        pane_id: Some("%1".into()),
    };
    assert!(backend.attach_command(&no_session).is_err());
    assert!(backend.kill(&no_session).is_err());

    // Even if session_name is set, kill requires session_id to avoid prefix-match mis-kills.
    let name_only = HostHandle {
        backend: BackendKind::Tmux,
        endpoint: Some("/tmp/tmux-501/default".into()),
        session_id: None,
        session_name: Some("work".into()),
        pane_id: Some("%1".into()),
    };
    assert!(backend.kill(&name_only).is_err());

    assert!(
        backend.tmux().runner().calls.borrow().is_empty(),
        "fail-closed rejections must never invoke tmux"
    );
}

#[test]
fn registry_adds_backend_and_host_handle_columns_preserving_schema_v2_and_legacy_read_only() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("registry.db");

    let initial_loc = TmuxLoc {
        socket: "/tmp/tmux-501/default".into(),
        session_id: Some("$5".into()),
        session_name: Some("dev".into()),
        pane_id: "%2".into(),
    };
    let start_event = Event::Start {
        source: StartSource::Startup,
        session_id: "sess-host-1".into(),
        cwd: "/work/host".into(),
        title: Some("host-job".into()),
        transcript_path: None,
    };
    let ctx_with_full_tmux = Context {
        pid: Some(4201),
        pid_start: Some("start-4201".into()),
        tmux: Some(initial_loc.clone()),
        launch_args: None,
        provider: None,
        now_ms: 1_000_000,
    };

    // 1. Create a v2 DB with a tmux-backed slot, then drop backend/host_handle to simulate an unmigrated v2 DB.
    let slot_id = {
        let mut reg = Registry::open(&db_path).unwrap();
        reg.apply(&start_event, &ctx_with_full_tmux).unwrap();
        let slots = reg.slots().unwrap();
        assert_eq!(slots.len(), 1);
        assert_eq!(slots[0].backend, BackendKind::Tmux);
        assert_eq!(
            slots[0].resolved_host_handle(),
            Some(HostHandle::from_tmux_loc(&initial_loc))
        );
        slots[0].slot_id.clone()
    };

    {
        let conn = Connection::open(&db_path).unwrap();
        conn.execute_batch(
            "ALTER TABLE slots DROP COLUMN backend;
             ALTER TABLE slots DROP COLUMN host_handle;",
        )
        .unwrap();
        let ver: i64 = conn
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap();
        assert_eq!(ver, 2);
    }

    // 2. Read-only open on unmigrated legacy v2 DB must succeed, default to Tmux/None, and fall back to slot.tmux.
    {
        let ro = Registry::open_read_only(&db_path).unwrap();
        let slots = ro.slots().unwrap();
        assert_eq!(slots.len(), 1);
        assert_eq!(slots[0].backend, BackendKind::Tmux);
        assert_eq!(slots[0].host_handle, None);
        assert_eq!(
            slots[0].resolved_host_handle(),
            Some(HostHandle::from_tmux_loc(&initial_loc))
        );
        assert!(ro.set_host_handle(&slot_id, None).is_err());
    }

    // 3. Opening read-write migrates columns in place without bumping user_version.
    {
        let mut reg = Registry::open(&db_path).unwrap();
        let conn = Connection::open(&db_path).unwrap();
        let ver: i64 = conn
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap();
        assert_eq!(ver, 2, "SCHEMA_VERSION must remain 2");

        // 4. set_tmux with session_id=None / session_name=None on the same (socket, pane)
        // must preserve previously known session_id and session_name in BOTH tmux_* and host_handle.
        let partial_ctx = Context {
            pid: Some(4201),
            pid_start: Some("start-4201".into()),
            tmux: Some(TmuxLoc {
                socket: "/tmp/tmux-501/default".into(),
                session_id: None,
                session_name: None,
                pane_id: "%2".into(),
            }),
            launch_args: None,
            provider: None,
            now_ms: 1_005_000,
        };
        reg.apply(&start_event, &partial_ctx).unwrap();
        let after_partial = &reg.slots().unwrap()[0];
        assert_eq!(after_partial.tmux.as_ref(), Some(&initial_loc));
        let decoded = after_partial
            .host_handle
            .as_deref()
            .and_then(HostHandle::decode)
            .expect("host_handle populated");
        assert_eq!(decoded.session_id.as_deref(), Some("$5"));
        assert_eq!(decoded.session_name.as_deref(), Some("dev"));

        // 5. set_restored_process updates tmux_* and host_handle together.
        let restored_loc = TmuxLoc {
            socket: "/tmp/tmux-501/default".into(),
            session_id: Some("$8".into()),
            session_name: Some("restored".into()),
            pane_id: "%11".into(),
        };
        reg.set_restored_process(&slot_id, 5500, Some("start-5500"), &restored_loc, 1_010_000)
            .unwrap();
        let after_restore = &reg.slots().unwrap()[0];
        assert_eq!(after_restore.backend, BackendKind::Tmux);
        assert_eq!(
            after_restore.resolved_host_handle(),
            Some(HostHandle::from_tmux_loc(&restored_loc))
        );

        // 6. set_host_handle roundtrips a Rex handle and clears host_handle on None.
        let rex_handle = HostHandle {
            backend: BackendKind::Rex,
            endpoint: Some("unix:///tmp/rex.sock".into()),
            session_id: Some("rex-9".into()),
            session_name: Some("rex-work".into()),
            pane_id: Some("pane-9".into()),
        };
        reg.set_host_handle(&slot_id, Some(&rex_handle)).unwrap();
        let after_rex = &reg.slots().unwrap()[0];
        assert_eq!(after_rex.backend, BackendKind::Rex);
        assert_eq!(after_rex.resolved_host_handle(), Some(rex_handle));

        reg.set_host_handle(&slot_id, None).unwrap();
        let after_clear = &reg.slots().unwrap()[0];
        assert_eq!(after_clear.backend, BackendKind::Rex);
        assert_eq!(after_clear.host_handle, None);
        assert_eq!(after_clear.resolved_host_handle(), None);
    }

    // 7. NewerSchema write guard blocks set_host_handle.
    {
        let conn = Connection::open(&db_path).unwrap();
        conn.execute_batch("PRAGMA user_version = 99;").unwrap();
    }
    let newer = Registry::open(&db_path).unwrap();
    let err = newer.set_host_handle(&slot_id, None).unwrap_err();
    assert!(err.downcast_ref::<NewerSchema>().is_some());
}

#[test]
fn set_tmux_session_name_handles_legacy_backfill_tmux_sync_and_rex_protection() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("registry.db");
    let initial_loc = TmuxLoc {
        socket: "/tmp/tmux-501/default".into(),
        session_id: Some("$5".into()),
        session_name: Some("initial".into()),
        pane_id: "%2".into(),
    };
    let start_event = Event::Start {
        source: StartSource::Startup,
        session_id: "sess-rename-1".into(),
        cwd: "/work/rename".into(),
        title: Some("rename-job".into()),
        transcript_path: None,
    };
    let ctx = Context {
        pid: Some(4301),
        pid_start: Some("start-4301".into()),
        tmux: Some(initial_loc.clone()),
        launch_args: None,
        provider: None,
        now_ms: 2_000_000,
    };

    let mut reg = Registry::open(&db_path).unwrap();
    reg.apply(&start_event, &ctx).unwrap();
    let slot_id = reg.slots().unwrap()[0].slot_id.clone();

    // 1. Legacy DB row (host_handle = NULL, backend = 'tmux') backfills host_handle on rename.
    {
        let conn = Connection::open(&db_path).unwrap();
        conn.execute(
            "UPDATE slots SET backend = 'tmux', host_handle = NULL WHERE slot_id = ?1",
            [&slot_id],
        )
        .unwrap();
    }
    reg.set_tmux_session_name(&slot_id, "backfilled").unwrap();
    let after_backfill = &reg.slots().unwrap()[0];
    assert_eq!(after_backfill.backend, BackendKind::Tmux);
    assert_eq!(
        after_backfill
            .tmux
            .as_ref()
            .and_then(|t| t.session_name.as_deref()),
        Some("backfilled")
    );
    let backfilled_handle = after_backfill
        .host_handle
        .as_deref()
        .and_then(HostHandle::decode)
        .expect("legacy tmux row should backfill host_handle");
    assert_eq!(backfilled_handle.backend, BackendKind::Tmux);
    assert_eq!(
        backfilled_handle.endpoint.as_deref(),
        Some("/tmp/tmux-501/default")
    );
    assert_eq!(backfilled_handle.session_id.as_deref(), Some("$5"));
    assert_eq!(
        backfilled_handle.session_name.as_deref(),
        Some("backfilled")
    );
    assert_eq!(backfilled_handle.pane_id.as_deref(), Some("%2"));

    // 2. Existing Tmux host_handle updates session_name in place.
    reg.set_tmux_session_name(&slot_id, "renamed-again")
        .unwrap();
    let after_sync = &reg.slots().unwrap()[0];
    assert_eq!(after_sync.backend, BackendKind::Tmux);
    let synced_handle = after_sync
        .host_handle
        .as_deref()
        .and_then(HostHandle::decode)
        .expect("tmux host_handle stays populated");
    assert_eq!(synced_handle.backend, BackendKind::Tmux);
    assert_eq!(
        synced_handle.endpoint.as_deref(),
        Some("/tmp/tmux-501/default")
    );
    assert_eq!(synced_handle.session_id.as_deref(), Some("$5"));
    assert_eq!(synced_handle.session_name.as_deref(), Some("renamed-again"));
    assert_eq!(synced_handle.pane_id.as_deref(), Some("%2"));

    // 3. Existing Rex host_handle (even with residual tmux_* columns) is never overwritten back to tmux.
    let rex_handle = HostHandle {
        backend: BackendKind::Rex,
        endpoint: Some("unix:///tmp/rex.sock".into()),
        session_id: Some("rex-42".into()),
        session_name: Some("rex-session".into()),
        pane_id: Some("rex-pane-1".into()),
    };
    reg.set_host_handle(&slot_id, Some(&rex_handle)).unwrap();
    reg.set_tmux_session_name(&slot_id, "stale-tmux-rename")
        .unwrap();
    let after_rex_rename = &reg.slots().unwrap()[0];
    assert_eq!(after_rex_rename.backend, BackendKind::Rex);
    assert_eq!(after_rex_rename.resolved_host_handle(), Some(rex_handle));
    assert_eq!(
        after_rex_rename
            .host_handle
            .as_deref()
            .and_then(HostHandle::decode)
            .map(|h| h.backend),
        Some(BackendKind::Rex)
    );

    // Also verify backend = Rex with host_handle = NULL and residual tmux_* stays Rex/None.
    reg.set_host_handle(&slot_id, None).unwrap();
    reg.set_tmux_session_name(&slot_id, "another-tmux-rename")
        .unwrap();
    let after_rex_null = &reg.slots().unwrap()[0];
    assert_eq!(after_rex_null.backend, BackendKind::Rex);
    assert_eq!(after_rex_null.host_handle, None);
    assert_eq!(after_rex_null.resolved_host_handle(), None);
}

#[test]
fn tmux_backend_locate_from_env_rejects_mismatched_socket_without_invoking_runner() {
    let other_env = HostEnv {
        tmux: Some("/tmp/tmux-501/other-server,999,0".into()),
        tmux_pane: Some("%7".into()),
        rex_block: None,
        rex_session_id: None,
    };

    // Different Socket::Path -> fail-closed None without querying tmux.
    let path_backend = TmuxBackend::new(
        Socket::Path("/tmp/tmux-501/default".into()),
        Tmux::new(FakeRunner::new(vec![Ok("%7|:|$9|:|wrong-server\n".into())])),
    );
    assert_eq!(path_backend.locate_from_env(&other_env), None);
    assert!(
        path_backend.tmux().runner().calls.borrow().is_empty(),
        "cross-server locate_from_env must not invoke tmux"
    );

    // Non-path sockets (Default / Name) also fail closed instead of querying the wrong server.
    let default_backend = TmuxBackend::new(
        Socket::Default,
        Tmux::new(FakeRunner::new(vec![Ok("%7|:|$9|:|wrong-server\n".into())])),
    );
    assert_eq!(default_backend.locate_from_env(&other_env), None);
    assert!(default_backend.tmux().runner().calls.borrow().is_empty());

    let named_backend = TmuxBackend::new(
        Socket::Name("work".into()),
        Tmux::new(FakeRunner::new(vec![Ok("%7|:|$9|:|wrong-server\n".into())])),
    );
    assert_eq!(named_backend.locate_from_env(&other_env), None);
    assert!(named_backend.tmux().runner().calls.borrow().is_empty());
}

#[test]
fn tmux_backend_send_text_default_scratch_uses_private_subdir_and_preserves_tmp_mode() {
    struct EnvGuard {
        prev: Option<String>,
    }
    impl Drop for EnvGuard {
        fn drop(&mut self) {
            match &self.prev {
                Some(v) => std::env::set_var("CC_MOSS_STATE_DIR", v),
                None => std::env::remove_var("CC_MOSS_STATE_DIR"),
            }
        }
    }

    struct ScratchInspectRunner {
        observed_paths: RefCell<Vec<std::path::PathBuf>>,
        observed_parent_modes: RefCell<Vec<u32>>,
    }
    impl Runner for ScratchInspectRunner {
        fn run(&self, args: &[String]) -> Result<String> {
            if args.first().map(String::as_str) == Some("load-buffer") {
                let path = std::path::PathBuf::from(args.last().expect("load-buffer file path"));
                let parent = path.parent().expect("scratch file has parent");
                let parent_mode = std::fs::metadata(parent).unwrap().permissions().mode() & 0o777;
                self.observed_paths.borrow_mut().push(path);
                self.observed_parent_modes.borrow_mut().push(parent_mode);
            }
            Ok(String::new())
        }
    }

    let _env_guard = EnvGuard {
        prev: std::env::var("CC_MOSS_STATE_DIR").ok(),
    };
    let tmp_mode_before = std::fs::metadata("/tmp").unwrap().permissions().mode() & 0o7777;
    let temp_dir = std::env::temp_dir();
    let temp_dir_mode_before = std::fs::metadata(&temp_dir).unwrap().permissions().mode() & 0o7777;

    let handle = HostHandle {
        backend: BackendKind::Tmux,
        endpoint: Some("/tmp/tmux-501/default".into()),
        session_id: Some("$3".into()),
        session_name: Some("work".into()),
        pane_id: Some("%7".into()),
    };

    // 1. Absolute state_dir -> scratch file lands inside state_dir (0700), never /tmp.
    let dir = tempfile::tempdir().unwrap();
    let private_state = dir.path().join("state");
    std::env::set_var("CC_MOSS_STATE_DIR", &private_state);
    let backend_state = TmuxBackend::new(
        Socket::Path("/tmp/tmux-501/default".into()),
        Tmux::new(ScratchInspectRunner {
            observed_paths: RefCell::new(Vec::new()),
            observed_parent_modes: RefCell::new(Vec::new()),
        }),
    );
    backend_state
        .send_text(
            &handle,
            "hello\nworld",
            &SendTextOptions {
                mode: SendTextMode::BracketedPaste,
                scratch_dir: None,
                buffer_name: Some("default-scratch-state"),
            },
        )
        .unwrap();
    let state_paths = backend_state.tmux().runner().observed_paths.borrow();
    assert_eq!(state_paths.len(), 1);
    assert_eq!(state_paths[0].parent(), Some(private_state.as_path()));
    assert!(!state_paths[0].exists());
    assert_eq!(
        *backend_state.tmux().runner().observed_parent_modes.borrow(),
        vec![0o700]
    );

    // 2. Relative state_dir -> falls back to private per-uid subdir under temp_dir(), never /tmp root.
    let uid = unsafe { libc::geteuid() };
    let expected_fallback = temp_dir.join(format!("cc-moss-scratch-{uid}"));
    let fallback_existed = expected_fallback.exists();
    std::env::set_var("CC_MOSS_STATE_DIR", "relative/state");
    let backend_fallback = TmuxBackend::new(
        Socket::Path("/tmp/tmux-501/default".into()),
        Tmux::new(ScratchInspectRunner {
            observed_paths: RefCell::new(Vec::new()),
            observed_parent_modes: RefCell::new(Vec::new()),
        }),
    );
    backend_fallback
        .send_text(
            &handle,
            "fallback\npaste",
            &SendTextOptions {
                mode: SendTextMode::BracketedPaste,
                scratch_dir: None,
                buffer_name: Some("default-scratch-fallback"),
            },
        )
        .unwrap();
    let fallback_paths = backend_fallback.tmux().runner().observed_paths.borrow();
    assert_eq!(fallback_paths.len(), 1);
    assert_eq!(
        fallback_paths[0].parent(),
        Some(expected_fallback.as_path())
    );
    assert_ne!(fallback_paths[0].parent(), Some(Path::new("/tmp")));
    assert_ne!(fallback_paths[0].parent(), Some(temp_dir.as_path()));
    assert!(!fallback_paths[0].exists());
    assert_eq!(
        *backend_fallback
            .tmux()
            .runner()
            .observed_parent_modes
            .borrow(),
        vec![0o700]
    );
    if !fallback_existed {
        let _ = std::fs::remove_dir(&expected_fallback);
    }

    // Verify /tmp and temp_dir() permissions were never modified.
    let tmp_mode_after = std::fs::metadata("/tmp").unwrap().permissions().mode() & 0o7777;
    let temp_dir_mode_after = std::fs::metadata(&temp_dir).unwrap().permissions().mode() & 0o7777;
    assert_eq!(tmp_mode_before, tmp_mode_after);
    assert_eq!(temp_dir_mode_before, temp_dir_mode_after);
}
