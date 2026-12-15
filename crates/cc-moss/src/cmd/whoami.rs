//! `cc-moss whoami [--json]`: strictly read-only self-introspection primitive.
//!
//! Opens the registry read-only (zero writes, never touches `registry.changed`)
//! and resolves the current process to its managed slot in three verified tiers:
//! 1. `env`: `CC_MOSS_SLOT_ID`, verified against either the current tmux pane
//!    or the current process's ancestor PID chain (forged or stale cross-pane
//!    values are rejected and fall through);
//! 2. `tmux_pane`: `tmux::locate(TMUX, TMUX_PANE)` matching a running slot;
//! 3. `ancestor_pid`: walking the ancestor PID chain up to PID 1 (from a single
//!    `ps`) from nearest to farthest with cycle detection.
//!
//! Outside any managed session (including when `registry.db` does not exist),
//! prints unmanaged output and exits 0.

use std::collections::{HashMap, HashSet};

use anyhow::Result;
use moss_core::event::{TmuxLoc, SLOT_ID_ENV};
use moss_core::host::{BackendKind, HostBackend, HostEnv, HostHandle, TmuxBackend};
use moss_core::host_rex::RexBackend;
use moss_core::proc;
use moss_core::registry::Registry;
use moss_core::slot::{Slot, Status};
use moss_core::store_dir;
use serde_json::{json, Value};

/// Which verification tier identified the current managed session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchSource {
    Env,
    TmuxPane,
    RexBlock,
    AncestorPid,
}

impl MatchSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Env => "env",
            Self::TmuxPane => "tmux_pane",
            Self::RexBlock => "rex_block",
            Self::AncestorPid => "ancestor_pid",
        }
    }
}

/// Process-local identity observations fed into [`resolve_self`].
#[derive(Debug, Clone, Default)]
pub struct SelfProbe {
    pub env_slot_id: Option<String>,
    pub tmux: Option<TmuxLoc>,
    pub rex: Option<HostHandle>,
    /// Ancestor PIDs from nearest (parent) to farthest up to PID 1.
    pub ancestor_pids: Vec<u32>,
}

/// Walk `parents` (pid -> ppid) starting from `start_pid` up to PID 1 with a
/// visited-set cycle guard, returning ancestor PIDs ordered from nearest to farthest.
pub fn ancestor_chain(start_pid: u32, parents: &HashMap<u32, u32>) -> Vec<u32> {
    let mut chain = Vec::new();
    let mut visited = HashSet::new();
    visited.insert(start_pid);
    let mut cur = start_pid;
    while let Some(&ppid) = parents.get(&cur) {
        if ppid <= 1 || !visited.insert(ppid) {
            break;
        }
        chain.push(ppid);
        cur = ppid;
    }
    chain
}

/// Pure three-tier resolver for `cc-moss whoami`.
pub fn resolve_self<'a>(
    slots: &'a [Slot],
    probe: &SelfProbe,
    is_alive: impl Fn(u32, Option<&str>) -> bool,
) -> Option<(&'a Slot, MatchSource)> {
    resolve_self_with_boot(slots, probe, is_alive, proc::boot_time_ms())
}

fn resolve_self_with_boot<'a>(
    slots: &'a [Slot],
    probe: &SelfProbe,
    is_alive: impl Fn(u32, Option<&str>) -> bool,
    boot_ms: Option<i64>,
) -> Option<(&'a Slot, MatchSource)> {
    let running: Vec<&Slot> = slots
        .iter()
        .filter(|s| {
            !s.is_archived() && s.effective_status_since(&is_alive, boot_ms) == Status::Running
        })
        .collect();

    let tmux_matches = |slot: &Slot| -> bool {
        match (&probe.tmux, &slot.tmux) {
            (Some(cur), Some(st)) => st.socket == cur.socket && st.pane_id == cur.pane_id,
            _ => false,
        }
    };

    let rex_matches = |slot: &Slot| -> bool {
        if slot.backend != BackendKind::Rex {
            return false;
        }
        let (Some(cur), Some(st)) = (&probe.rex, slot.resolved_host_handle()) else {
            return false;
        };
        if st.backend != BackendKind::Rex {
            return false;
        }
        let block_eq = matches!(
            (cur.pane_id.as_deref(), st.pane_id.as_deref()),
            (Some(a), Some(b)) if !a.is_empty() && a == b
        );
        if !block_eq {
            return false;
        }
        match (cur.session_id.as_deref(), st.session_id.as_deref()) {
            (Some(a), Some(b)) if !a.is_empty() && !b.is_empty() => a == b,
            _ => true,
        }
    };

    let ancestor_pos = |slot: &Slot| -> Option<usize> {
        let pid = slot.pid?;
        probe.ancestor_pids.iter().position(|&p| p == pid)
    };

    // Level 1: CC_MOSS_SLOT_ID with mandatory pane/block OR ancestor-PID ownership check,
    // refusing inherited outer-session env when a closer running inner slot exists
    // in the current process's ancestor chain.
    if let Some(env_id) = probe.env_slot_id.as_deref().filter(|s| !s.is_empty()) {
        if let Some(&slot) = running.iter().find(|s| s.slot_id == env_id) {
            if tmux_matches(slot) || rex_matches(slot) || ancestor_pos(slot).is_some() {
                let slot_anc = ancestor_pos(slot).unwrap_or(usize::MAX);
                let has_closer_running_ancestor = running.iter().any(|other| {
                    other.slot_id != slot.slot_id
                        && ancestor_pos(other).is_some_and(|op| op < slot_anc)
                });
                if !has_closer_running_ancestor {
                    return Some((slot, MatchSource::Env));
                }
            }
        }
    }

    // Level 2a: tmux pane match (prefer nearest ancestor PID hit, then most recently active).
    if probe.tmux.is_some() {
        let mut candidates: Vec<&Slot> = running
            .iter()
            .copied()
            .filter(|s| tmux_matches(s))
            .collect();
        if !candidates.is_empty() {
            candidates.sort_by(|a, b| {
                match (ancestor_pos(a), ancestor_pos(b)) {
                    (Some(ia), Some(ib)) => ia.cmp(&ib),
                    (Some(_), None) => std::cmp::Ordering::Less,
                    (None, Some(_)) => std::cmp::Ordering::Greater,
                    (None, None) => std::cmp::Ordering::Equal,
                }
                .then_with(|| b.last_active_at_ms.cmp(&a.last_active_at_ms))
                .then_with(|| b.created_at_ms.cmp(&a.created_at_ms))
                .then_with(|| b.slot_id.cmp(&a.slot_id))
            });
            return Some((candidates[0], MatchSource::TmuxPane));
        }
    }

    // Level 2b: Rex block match (`REX_BLOCK` / `REX_SESSION`).
    if probe.rex.is_some() {
        let mut candidates: Vec<&Slot> =
            running.iter().copied().filter(|s| rex_matches(s)).collect();
        if !candidates.is_empty() {
            candidates.sort_by(|a, b| {
                match (ancestor_pos(a), ancestor_pos(b)) {
                    (Some(ia), Some(ib)) => ia.cmp(&ib),
                    (Some(_), None) => std::cmp::Ordering::Less,
                    (None, Some(_)) => std::cmp::Ordering::Greater,
                    (None, None) => std::cmp::Ordering::Equal,
                }
                .then_with(|| b.last_active_at_ms.cmp(&a.last_active_at_ms))
                .then_with(|| b.created_at_ms.cmp(&a.created_at_ms))
                .then_with(|| b.slot_id.cmp(&a.slot_id))
            });
            return Some((candidates[0], MatchSource::RexBlock));
        }
    }

    // Level 3: ancestor PID chain (nearest to farthest so inner nested sessions win).
    for &apid in &probe.ancestor_pids {
        let mut matches: Vec<&Slot> = running
            .iter()
            .copied()
            .filter(|s| s.pid == Some(apid))
            .collect();
        if !matches.is_empty() {
            matches.sort_by(|a, b| {
                b.last_active_at_ms
                    .cmp(&a.last_active_at_ms)
                    .then_with(|| b.created_at_ms.cmp(&a.created_at_ms))
                    .then_with(|| b.slot_id.cmp(&a.slot_id))
            });
            return Some((matches[0], MatchSource::AncestorPid));
        }
    }

    None
}

fn env(key: &str) -> Option<String> {
    std::env::var(key).ok().filter(|v| !v.is_empty())
}

fn render_json(matched: Option<(&Slot, MatchSource)>) -> Value {
    match matched {
        Some((slot, source)) => {
            let tmux_json = slot.tmux.as_ref().map(|t| {
                json!({
                    "socket": t.socket,
                    "session_id": t.session_id,
                    "session_name": t.session_name,
                    "pane_id": t.pane_id,
                })
            });
            json!({
                "schema": 1,
                "managed": true,
                "matched_by": source.as_str(),
                "slot_id": slot.slot_id,
                "session_id": slot.session_id,
                "name": slot.name,
                "agent": slot.agent,
                "backend": slot.backend.as_str(),
                "status": Status::Running.as_str(),
                "role": slot.role,
                "cwd": slot.cwd,
                "pid": slot.pid,
                "tmux": tmux_json,
            })
        }
        None => json!({
            "schema": 1,
            "managed": false,
            "matched_by": null,
            "slot_id": null,
            "session_id": null,
            "name": null,
            "agent": null,
            "backend": null,
            "status": null,
            "role": null,
            "cwd": null,
            "pid": null,
            "tmux": null,
        }),
    }
}

fn print_result(matched: Option<(&Slot, MatchSource)>, json_out: bool) -> Result<()> {
    if json_out {
        println!("{}", serde_json::to_string_pretty(&render_json(matched))?);
        return Ok(());
    }
    match matched {
        Some((slot, source)) => {
            let label = slot
                .name
                .as_deref()
                .filter(|n| !n.is_empty())
                .unwrap_or(&slot.slot_id);
            println!(
                "{}",
                tr!(
                    format!("Session: {label} ({})", slot.agent),
                    format!("当前会话：{label}（{}）", slot.agent)
                )
            );
            println!("  slot_id:    {}", slot.slot_id);
            println!("  session_id: {}", slot.session_id);
            println!("  cwd:        {}", slot.cwd);
            if let Some(t) = &slot.tmux {
                let sname = t.session_name.as_deref().unwrap_or("-");
                println!("  tmux:       {sname} ({})", t.pane_id);
            } else if slot.backend == BackendKind::Rex {
                if let Some(h) = slot.resolved_host_handle() {
                    let sname = h
                        .session_name
                        .as_deref()
                        .or(h.session_id.as_deref())
                        .unwrap_or("-");
                    let bid = h.pane_id.as_deref().unwrap_or("-");
                    println!("  rex:        {sname} ({bid})");
                }
            }
            println!("  matched_by: {}", source.as_str());
        }
        None => {
            println!(
                "{}",
                tr!(
                    "Not inside a managed cc-moss session.",
                    "当前不在 cc-moss 托管会话中。"
                )
            );
        }
    }
    Ok(())
}

/// Capture the current process's `SelfProbe` (env slot id, tmux pane, rex block, ancestor PIDs).
pub fn probe_current_process() -> SelfProbe {
    let host_env = HostEnv::from_process();
    let tmux = host_env.tmux_socket().and_then(|socket| {
        TmuxBackend::with_socket(socket)
            .locate_from_env(&host_env)
            .and_then(|handle| handle.to_tmux_loc())
    });
    let rex = if tmux.is_none()
        && (host_env.rex_block.is_some() || host_env.rex_session_id.is_some())
    {
        let config = moss_core::config::Config::load().unwrap_or_default();
        if config.multiplexer.backend == BackendKind::Rex
            || env(moss_core::host::HOST_BACKEND_ENV).as_deref() == Some(BackendKind::Rex.as_str())
        {
            RexBackend::with_timeout(
                config.multiplexer.rex_server,
                std::time::Duration::from_millis(500),
            )
            .locate_from_env(&host_env)
        } else {
            None
        }
    } else {
        None
    };
    SelfProbe {
        env_slot_id: env(SLOT_ID_ENV),
        tmux,
        rex,
        ancestor_pids: ancestor_chain(std::process::id(), &proc::parents()),
    }
}

pub fn run(json_out: bool) -> Result<()> {
    let db_path = store_dir::registry_path();
    if !db_path.exists() {
        return print_result(None, json_out);
    }
    let registry = Registry::open_read_only(&db_path)?;
    let slots = registry.slots()?;
    let probe = probe_current_process();
    let matched = resolve_self(&slots, &probe, proc::is_alive);
    print_result(matched, json_out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Single fixture constructor so future `Slot` field additions touch only one place.
    fn test_slot(slot_id: &str, pid: Option<u32>, tmux: Option<TmuxLoc>, status: Status) -> Slot {
        Slot {
            slot_id: slot_id.into(),
            agent: "claude".into(),
            session_id: format!("sess-{slot_id}"),
            session_ids: vec![format!("sess-{slot_id}")],
            name: Some(format!("name-{slot_id}")),
            cwd: "/work".into(),
            pid,
            pid_start: pid.map(|p| format!("start-{p}")),
            tmux,
            status,
            end_reason: None,
            notes: Default::default(),
            launch_args: Vec::new(),
            transcript_path: None,
            busy: false,
            attention: None,
            last_prompt: None,
            restore_started_at_ms: None,
            role: None,
            created_at_ms: 1000,
            last_active_at_ms: 1000,
            ended_at_ms: None,
            archived_at_ms: None,
            archived_by: None,
            provider_started: None,
            provider_seen_keys: None,
            osc_state: None,
            osc_updated_at_ms: None,
            backend: moss_core::host::BackendKind::Tmux,
            host_handle: None,
            context_usage: None,
            stop_notify_muted: false,
        }
    }

    fn pane(socket: &str, pane_id: &str) -> TmuxLoc {
        TmuxLoc {
            socket: socket.into(),
            session_id: Some("$1".into()),
            session_name: Some("host_demo".into()),
            pane_id: pane_id.into(),
        }
    }

    #[test]
    fn resolve_self_three_tier_and_spoof_rejection() {
        let alive = |pid: u32, _: Option<&str>| matches!(pid, 100 | 200 | 300 | 400);

        let slot_a = test_slot(
            "01JSLOTAAAAAAAAAAAAAAAAAAA",
            Some(100),
            Some(pane("/tmp/tmux/sock", "%0")),
            Status::Running,
        );
        let slot_b = test_slot(
            "01JSLOTBBBBBBBBBBBBBBBBBBB",
            Some(200),
            Some(pane("/tmp/tmux/sock", "%1")),
            Status::Running,
        );
        let closed_on_p1 = test_slot(
            "01JSLOTCCCCCCCCCCCCCCCCCCC",
            Some(999),
            Some(pane("/tmp/tmux/sock", "%1")),
            Status::Closed,
        );
        let interrupted_on_p2 = test_slot(
            "01JSLOTDDDDDDDDDDDDDDDDDDD",
            Some(998),
            Some(pane("/tmp/tmux/sock", "%2")),
            Status::Interrupted,
        );
        let slot_outer = test_slot(
            "01JSLOTOUTEROOOOOOOOOOOOOO",
            Some(300),
            None,
            Status::Running,
        );
        let slot_inner = test_slot(
            "01JSLOTINNERIIIIIIIIIIIIII",
            Some(400),
            None,
            Status::Running,
        );

        let slots = vec![
            slot_a.clone(),
            slot_b.clone(),
            closed_on_p1,
            interrupted_on_p2,
            slot_outer.clone(),
            slot_inner.clone(),
        ];

        // 1a. Level 1 (`env`) verified via matching tmux pane.
        let p_env_pane = SelfProbe {
            env_slot_id: Some(slot_a.slot_id.clone()),
            tmux: Some(pane("/tmp/tmux/sock", "%0")),
            rex: None,
            ancestor_pids: vec![500],
        };
        let (hit, src) = resolve_self_with_boot(&slots, &p_env_pane, alive, Some(0)).unwrap();
        assert_eq!(src, MatchSource::Env);
        assert_eq!(hit.slot_id, slot_a.slot_id);

        // 1b. Level 1 (`env`) verified via ancestor PID (outside tmux).
        let p_env_pid = SelfProbe {
            env_slot_id: Some(slot_outer.slot_id.clone()),
            tmux: None,
            rex: None,
            ancestor_pids: vec![450, 300],
        };
        let (hit, src) = resolve_self_with_boot(&slots, &p_env_pid, alive, Some(0)).unwrap();
        assert_eq!(src, MatchSource::Env);
        assert_eq!(hit.slot_id, slot_outer.slot_id);

        // 1c. Level 1 rejects spoofed/stale CC_MOSS_SLOT_ID (wrong pane AND not an ancestor)
        //     and falls through to Level 2 (`tmux_pane`) for slot_b on pane %1.
        let p_spoof_to_l2 = SelfProbe {
            env_slot_id: Some(slot_a.slot_id.clone()),
            tmux: Some(pane("/tmp/tmux/sock", "%1")),
            rex: None,
            ancestor_pids: vec![777],
        };
        let (hit, src) = resolve_self_with_boot(&slots, &p_spoof_to_l2, alive, Some(0)).unwrap();
        assert_eq!(src, MatchSource::TmuxPane);
        assert_eq!(hit.slot_id, slot_b.slot_id);

        // 1d. Level 1 rejects spoofed/stale CC_MOSS_SLOT_ID on an unmanaged pane (no L2/L3 hit -> None).
        let p_spoof_unmanaged = SelfProbe {
            env_slot_id: Some(slot_a.slot_id.clone()),
            tmux: Some(pane("/tmp/tmux/sock", "%9")),
            rex: None,
            ancestor_pids: vec![777],
        };
        assert!(resolve_self_with_boot(&slots, &p_spoof_unmanaged, alive, Some(0)).is_none());

        // 2. Level 2 ignores Closed & Interrupted slots on pane %2 -> None.
        let p_dead_pane = SelfProbe {
            env_slot_id: None,
            tmux: Some(pane("/tmp/tmux/sock", "%2")),
            rex: None,
            ancestor_pids: vec![777],
        };
        assert!(resolve_self_with_boot(&slots, &p_dead_pane, alive, Some(0)).is_none());

        // 2b. Level 2 tie-breaker prefers ancestor PID match over recency, else most recently active.
        let mut s_older_anc = test_slot(
            "01JSLOTTIE1111111111111111",
            Some(300),
            Some(pane("/tmp/tmux/sock", "%5")),
            Status::Running,
        );
        s_older_anc.last_active_at_ms = 1000;
        let mut s_newer_other = test_slot(
            "01JSLOTTIE2222222222222222",
            Some(100),
            Some(pane("/tmp/tmux/sock", "%5")),
            Status::Running,
        );
        s_newer_other.last_active_at_ms = 5000;
        let tie_slots = vec![s_older_anc.clone(), s_newer_other.clone()];
        let p_tie_anc = SelfProbe {
            env_slot_id: None,
            tmux: Some(pane("/tmp/tmux/sock", "%5")),
            rex: None,
            ancestor_pids: vec![300],
        };
        let (hit, src) = resolve_self_with_boot(&tie_slots, &p_tie_anc, alive, Some(0)).unwrap();
        assert_eq!(src, MatchSource::TmuxPane);
        assert_eq!(hit.slot_id, s_older_anc.slot_id);

        let p_tie_recent = SelfProbe {
            env_slot_id: None,
            tmux: Some(pane("/tmp/tmux/sock", "%5")),
            rex: None,
            ancestor_pids: vec![888],
        };
        let (hit, src) = resolve_self_with_boot(&tie_slots, &p_tie_recent, alive, Some(0)).unwrap();
        assert_eq!(src, MatchSource::TmuxPane);
        assert_eq!(hit.slot_id, s_newer_other.slot_id);

        // 3. Level 3 (`ancestor_pid`) walks nearest-to-farthest so inner nested session wins.
        let p_nested = SelfProbe {
            env_slot_id: None,
            tmux: None,
            rex: None,
            ancestor_pids: vec![450, 400, 350, 300],
        };
        let (hit, src) = resolve_self_with_boot(&slots, &p_nested, alive, Some(0)).unwrap();
        assert_eq!(src, MatchSource::AncestorPid);
        assert_eq!(hit.slot_id, slot_inner.slot_id);

        // 3b. Nested managed session inheriting parent `CC_MOSS_SLOT_ID=slot_outer`
        //     must reject inherited parent env and fall through to closer child `slot_inner`.
        let p_nested_inherited = SelfProbe {
            env_slot_id: Some(slot_outer.slot_id.clone()),
            tmux: None,
            rex: None,
            ancestor_pids: vec![450, 400, 350, 300],
        };
        let (hit, src) =
            resolve_self_with_boot(&slots, &p_nested_inherited, alive, Some(0)).unwrap();
        assert_eq!(src, MatchSource::AncestorPid);
        assert_eq!(hit.slot_id, slot_inner.slot_id);

        // 3c. Nested managed session in the SAME tmux pane inheriting parent
        //     `CC_MOSS_SLOT_ID=slot_parent_pane` must fall through to closer child via Level 2.
        let slot_parent_pane = test_slot(
            "01JSLOTPARENTPANEEEEEEEEEE",
            Some(300),
            Some(pane("/tmp/tmux/sock", "%6")),
            Status::Running,
        );
        let slot_child_pane = test_slot(
            "01JSLOTCHILDPANEEEEEEEEEEE",
            Some(400),
            Some(pane("/tmp/tmux/sock", "%6")),
            Status::Running,
        );
        let nested_pane_slots = vec![slot_parent_pane.clone(), slot_child_pane.clone()];
        let p_nested_pane = SelfProbe {
            env_slot_id: Some(slot_parent_pane.slot_id.clone()),
            tmux: Some(pane("/tmp/tmux/sock", "%6")),
            rex: None,
            ancestor_pids: vec![450, 400, 350, 300],
        };
        let (hit, src) =
            resolve_self_with_boot(&nested_pane_slots, &p_nested_pane, alive, Some(0)).unwrap();
        assert_eq!(src, MatchSource::TmuxPane);
        assert_eq!(hit.slot_id, slot_child_pane.slot_id);

        // 3d. Rex block resolution (Tier 1 env verified by Rex block + Tier 2 rex_block fallback).
        let mut slot_rex = test_slot(
            "01JSLOTREXRRRRRRRRRRRRRRRR",
            Some(100),
            None,
            Status::Running,
        );
        let rex_h = HostHandle {
            backend: BackendKind::Rex,
            endpoint: None,
            session_id: Some("session:rex-1".into()),
            session_name: Some("rex-dev".into()),
            pane_id: Some("block:b-1".into()),
        };
        slot_rex.backend = BackendKind::Rex;
        slot_rex.host_handle = Some(rex_h.encode());
        let rex_slots = vec![slot_rex.clone()];

        let p_rex_env = SelfProbe {
            env_slot_id: Some(slot_rex.slot_id.clone()),
            tmux: None,
            rex: Some(rex_h.clone()),
            ancestor_pids: vec![999],
        };
        let (hit, src) = resolve_self_with_boot(&rex_slots, &p_rex_env, alive, Some(0)).unwrap();
        assert_eq!(src, MatchSource::Env);
        assert_eq!(hit.slot_id, slot_rex.slot_id);

        let p_rex_block = SelfProbe {
            env_slot_id: None,
            tmux: None,
            rex: Some(rex_h),
            ancestor_pids: vec![999],
        };
        let (hit, src) = resolve_self_with_boot(&rex_slots, &p_rex_block, alive, Some(0)).unwrap();
        assert_eq!(src, MatchSource::RexBlock);
        assert_eq!(hit.slot_id, slot_rex.slot_id);

        // 4. Completely unmanaged returns None.
        let p_none = SelfProbe {
            env_slot_id: None,
            tmux: None,
            rex: None,
            ancestor_pids: vec![888, 777],
        };
        assert!(resolve_self_with_boot(&slots, &p_none, alive, Some(0)).is_none());

        // 5. `ancestor_chain` walks past 32 hops to PID 1 and terminates on PID 1 or cycles
        //    (excluding `start_pid` itself on a 2-cycle).
        let mut parents = HashMap::new();
        parents.insert(500, 400);
        parents.insert(400, 300);
        parents.insert(300, 1);
        assert_eq!(ancestor_chain(500, &parents), vec![400, 300]);

        let mut deep = HashMap::new();
        for pid in 2..=60u32 {
            deep.insert(pid, pid - 1);
        }
        let deep_chain = ancestor_chain(60, &deep);
        assert_eq!(
            deep_chain.len(),
            58,
            "must walk deeply nested subshells beyond 32 hops"
        );
        assert_eq!(deep_chain.first().copied(), Some(59));
        assert_eq!(deep_chain.last().copied(), Some(2));

        let mut cycle = HashMap::new();
        cycle.insert(10, 20);
        cycle.insert(20, 10);
        assert_eq!(ancestor_chain(10, &cycle), vec![20]);
    }
}
