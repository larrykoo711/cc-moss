//! `cc-moss end <name>… [--archive] [--json]`: cleanly stop running sessions
//! (Claude Code or Antigravity) without triggering false "session stopped"
//! alerts or leaving SIGHUP-ignoring orphan processes behind.

use std::time::Duration;

use anyhow::{bail, Result};
use moss_core::host::{AnyHostBackend, BackendKind, HostBackend, HostHandle, TmuxBackend};
use moss_core::proc;
use moss_core::registry::Registry;
use moss_core::slot::{now_ms, Slot, Status};
use moss_core::store_dir;
use moss_core::tmux::{Socket, Tmux};
use serde::Serialize;

const PANE_LIST_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Serialize)]
struct Report {
    schema: u32,
    results: Vec<Outcome>,
}

#[derive(Serialize)]
struct Outcome {
    target: String,
    id: Option<String>,
    name: Option<String>,
    agent: Option<String>,
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    archived: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<&'static str>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    candidates: Vec<String>,
    message: String,
}

fn refused(
    target: &str,
    slot: Option<&Slot>,
    reason: &'static str,
    candidates: Vec<String>,
    message: String,
) -> Outcome {
    Outcome {
        target: target.to_string(),
        id: slot.map(|s| s.slot_id.clone()),
        name: slot.and_then(|s| s.name.clone()),
        agent: slot.map(|s| s.agent.clone()),
        ok: false,
        result: None,
        archived: None,
        reason: Some(reason),
        candidates,
        message,
    }
}

/// Collect pane leader PIDs for a single tmux session before tearing it down.
fn collect_session_pane_pids(socket: &Socket, session_id: &str) -> Vec<i32> {
    Tmux::with_timeout(socket.clone(), PANE_LIST_TIMEOUT).pane_pids(session_id)
}

/// Tear down a tmux session and reap any SIGHUP-ignoring pane processes (such as
/// Antigravity CLI) that would otherwise linger as `PPID=1` orphans.
pub fn kill_tmux_session_cleanly(
    socket: &Socket,
    session_id: &str,
    extra_pid: Option<(u32, Option<&str>)>,
) -> Result<()> {
    let mut pids = collect_session_pane_pids(socket, session_id);
    if let Some((pid, pid_start)) = extra_pid {
        let pid_i32 = pid as i32;
        let self_pid = std::process::id() as i32;
        if pid_i32 > 1
            && pid_i32 != self_pid
            && !pids.contains(&pid_i32)
            && proc::liveness(pid, pid_start) == proc::Liveness::Alive
        {
            pids.push(pid_i32);
        }
    }
    let handle = HostHandle {
        backend: BackendKind::Tmux,
        endpoint: None,
        session_id: Some(session_id.to_string()),
        session_name: None,
        pane_id: None,
    };
    TmuxBackend::with_socket(socket.clone()).kill(&handle)?;
    super::moss::terminate_pane_pids(&pids);
    Ok(())
}

/// Cleanly end a managed session: mark it `closed-by-user` in the registry FIRST
/// so neither Claude Code's `SessionEnd(other)` hook nor daemon reconcile can
/// emit a false `interrupted` alert, then kill its tmux session and reap any
/// SIGHUP-ignoring process.
pub fn end_slot(registry: &Registry, slot: &Slot) -> Result<()> {
    if slot.is_moss() {
        bail!(super::moss::protected_hint());
    }
    registry.close_by_user(&slot.slot_id, now_ms())?;
    let _ = moss_core::moss::grants::GrantStore::revoke_all_for_slot(
        &store_dir::state_dir(),
        &slot.slot_id,
    );
    let extra_pid = slot.pid.map(|p| (p, slot.pid_start.as_deref()));
    if let Some(handle) = slot.resolved_host_handle() {
        match handle.backend {
            BackendKind::Tmux => {
                if let Some(loc) = slot.tmux.as_ref() {
                    if let Some(id) = loc.session_id.as_deref() {
                        kill_tmux_session_cleanly(
                            &Socket::Path(loc.socket.clone()),
                            id,
                            extra_pid,
                        )?;
                        return Ok(());
                    }
                }
            }
            BackendKind::Rex => {
                let backend = AnyHostBackend::for_handle(&handle, PANE_LIST_TIMEOUT)?;
                backend.kill(&handle)?;
                if let Some((pid, pid_start)) = extra_pid {
                    let pid_i32 = pid as i32;
                    let self_pid = std::process::id() as i32;
                    if pid_i32 > 1
                        && pid_i32 != self_pid
                        && proc::liveness(pid, pid_start) == proc::Liveness::Alive
                    {
                        super::moss::terminate_pane_pids(&[pid_i32]);
                    }
                }
                return Ok(());
            }
        }
    }
    if let Some((pid, pid_start)) = extra_pid {
        let pid_i32 = pid as i32;
        let self_pid = std::process::id() as i32;
        if pid_i32 > 1
            && pid_i32 != self_pid
            && proc::liveness(pid, pid_start) == proc::Liveness::Alive
        {
            super::moss::terminate_pane_pids(&[pid_i32]);
        }
    }
    Ok(())
}

/// `cc-moss end <name>… [--archive] [--json]`. Returns `Ok(false)` when any
/// target could not be ended.
pub fn run(names: &[String], archive: bool, as_json: bool) -> Result<bool> {
    let registry = Registry::open(&store_dir::registry_path())?;
    let slots = registry.slots()?;
    let mut outcomes = Vec::with_capacity(names.len());

    for name in names {
        let slot = match super::resolve_item(&slots, name) {
            Ok(s) => s,
            Err(u) => {
                outcomes.push(refused(name, None, u.code(false), u.candidates, u.message));
                continue;
            }
        };
        if slot.is_moss() {
            outcomes.push(refused(
                name,
                Some(slot),
                "protected",
                Vec::new(),
                super::moss::protected_hint(),
            ));
            continue;
        }
        let status = crate::reconcile::slot_effective_status(slot);
        let outcome = match status {
            Status::Running => match end_slot(&registry, slot) {
                Ok(()) => {
                    let archived = maybe_archive(&registry, slot, archive);
                    match archived {
                        Ok(did_archive) => Outcome {
                            target: name.to_string(),
                            id: Some(slot.slot_id.clone()),
                            name: slot.name.clone(),
                            agent: Some(slot.agent.clone()),
                            ok: true,
                            result: Some("ended"),
                            archived: Some(did_archive),
                            reason: None,
                            candidates: Vec::new(),
                            message: if did_archive {
                                tr!(
                                    format!("Ended and archived {name}."),
                                    format!("已安全结束并归档 {name}。")
                                )
                            } else {
                                tr!(format!("Ended {name}."), format!("已安全结束 {name}。"))
                            },
                        },
                        Err(e) => refused(
                            name,
                            Some(slot),
                            "archive-failed",
                            Vec::new(),
                            tr!(
                                format!("Ended {name}, but could not archive it: {e:#}"),
                                format!("已结束 {name}，但归档失败：{e:#}")
                            ),
                        ),
                    }
                }
                Err(e) => refused(
                    name,
                    Some(slot),
                    "failed",
                    Vec::new(),
                    tr!(
                        format!("Could not end {name}: {e:#}"),
                        format!("没能结束 {name}：{e:#}")
                    ),
                ),
            },
            Status::Interrupted => match registry.close_by_user(&slot.slot_id, now_ms()) {
                Ok(()) => {
                    let _ = moss_core::moss::grants::GrantStore::revoke_all_for_slot(
                        &store_dir::state_dir(),
                        &slot.slot_id,
                    );
                    match maybe_archive(&registry, slot, archive) {
                        Ok(did_archive) => Outcome {
                            target: name.to_string(),
                            id: Some(slot.slot_id.clone()),
                            name: slot.name.clone(),
                            agent: Some(slot.agent.clone()),
                            ok: true,
                            result: Some("closed"),
                            archived: Some(did_archive),
                            reason: None,
                            candidates: Vec::new(),
                            message: if did_archive {
                                tr!(
                                    format!("{name} was already stopped; closed and archived it."),
                                    format!("{name} 已不在运行；已关闭并归档。")
                                )
                            } else {
                                tr!(
                                    format!("{name} was already stopped; closed it."),
                                    format!("{name} 已不在运行；已关闭，不再提示恢复。")
                                )
                            },
                        },
                        Err(e) => refused(
                            name,
                            Some(slot),
                            "archive-failed",
                            Vec::new(),
                            tr!(
                                format!("Closed {name}, but could not archive it: {e:#}"),
                                format!("已关闭 {name}，但归档失败：{e:#}")
                            ),
                        ),
                    }
                }
                Err(e) => refused(
                    name,
                    Some(slot),
                    "failed",
                    Vec::new(),
                    tr!(
                        format!("Could not close {name}: {e:#}"),
                        format!("没能关闭 {name}：{e:#}")
                    ),
                ),
            },
            Status::Closed => {
                let _ = moss_core::moss::grants::GrantStore::revoke_all_for_slot(
                    &store_dir::state_dir(),
                    &slot.slot_id,
                );
                match maybe_archive(&registry, slot, archive) {
                    Ok(did_archive) => Outcome {
                        target: name.to_string(),
                        id: Some(slot.slot_id.clone()),
                        name: slot.name.clone(),
                        agent: Some(slot.agent.clone()),
                        ok: true,
                        result: Some(if did_archive && !slot.is_archived() {
                            "archived"
                        } else {
                            "already-closed"
                        }),
                        archived: Some(slot.is_archived() || did_archive),
                        reason: None,
                        candidates: Vec::new(),
                        message: if did_archive && !slot.is_archived() {
                            tr!(
                                format!("{name} was already closed; archived it."),
                                format!("{name} 已经关闭；已收进归档。")
                            )
                        } else {
                            tr!(
                                format!("{name} is already closed."),
                                format!("{name} 已经关闭了。")
                            )
                        },
                    },
                    Err(e) => refused(
                        name,
                        Some(slot),
                        "archive-failed",
                        Vec::new(),
                        tr!(
                            format!("Could not archive {name}: {e:#}"),
                            format!("没能归档 {name}：{e:#}")
                        ),
                    ),
                }
            }
        };
        outcomes.push(outcome);
    }

    let all_ok = outcomes.iter().all(|o| o.ok);
    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&Report {
                schema: 1,
                results: outcomes,
            })?
        );
    } else {
        for o in &outcomes {
            if o.ok {
                println!("{}", o.message);
            } else {
                eprintln!("{}", o.message);
            }
        }
    }
    Ok(all_ok)
}

fn maybe_archive(registry: &Registry, slot: &Slot, archive: bool) -> Result<bool> {
    if !archive {
        return Ok(false);
    }
    if slot.is_archived() {
        return Ok(true);
    }
    registry.archive(
        std::slice::from_ref(&slot.slot_id),
        "you",
        &|_| false,
        now_ms(),
    )?;
    let _ = moss_core::moss::grants::GrantStore::revoke_all_for_slot(
        &store_dir::state_dir(),
        &slot.slot_id,
    );
    Ok(true)
}
