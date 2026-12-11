//! `cc-moss team`: Host-mode organization chart (`moss-team`), session hierarchy,
//! lateral peer collaboration links, and shared topology builder for both CLI and Web Console.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use anyhow::{bail, Result};
use moss_core::brain::contacts::list_contacts;
use moss_core::brain::scope::CallerScope;
use moss_core::config::Config;
use moss_core::event::SLOT_ID_ENV;
use moss_core::proactive::read_workers_status;
use moss_core::registry::Registry;
use moss_core::slot::{now_ms, Slot, Status};
use moss_core::team::{LinkKind, OrgCharterContext, OrgRelationSummary, TeamMember, MOSS_ROOT_ID};
use moss_core::{moss, proc, store_dir};
use serde::Serialize;
use serde_json::json;

use super::web::api_knowledge_contacts::{
    compute_initials, detect_member_kind, list_channel_metas,
};
use super::web::api_overview_todos::{resolve_avatar_path, resolve_bot_display_name};

pub const DM_POLICY_OWNER_ONLY_DEFLECT: &str = "owner_only_deflect";
/// Sessions with activity within the last 3 days (72h) count as "active" in topology views.
pub const TOPOLOGY_ACTIVE_WINDOW_MS: i64 = 3 * 24 * 60 * 60 * 1000;

// ---------------------------------------------------------------- Topology Schema

#[derive(Debug, Clone, Serialize)]
pub struct TopologyOwner {
    pub uid: String,
    pub name: String,
    pub initials: String,
    pub avatar_url: Option<String>,
    pub has_avatar: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct TopologyMossKube {
    pub name: String,
    pub avatar_url: String,
    pub has_avatar: bool,
    pub backend: String,
    pub mode: String,
    pub running: bool,
    pub slack_team: String,
    pub active_workers: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct TopologyNode {
    pub slot_id: String,
    pub session_id: String,
    pub name: String,
    pub agent: String,
    pub cwd: String,
    pub status: String,
    pub busy: bool,
    pub attention: Option<String>,
    pub enrolled: bool,
    pub parent_slot_id: Option<String>,
    pub org_role: Option<String>,
    pub team_group: Option<String>,
    pub org_rev: i64,
    pub injected_rev: i64,
    pub prompt_synced: bool,
    pub subordinate_count: usize,
    pub peer_count: usize,
    pub idle_for_secs: u64,
    pub last_active_at_ms: i64,
    pub active_tasks: moss_core::active_tasks::ActiveTasks,
}

#[derive(Debug, Clone, Serialize)]
pub struct TopologyLink {
    pub from_slot_id: String,
    pub to_slot_id: String,
    pub kind: LinkKind,
    pub note: Option<String>,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct TopologySlackChannel {
    pub channel_id: String,
    pub name: String,
    pub worker_active: bool,
    pub confidentiality: String,
    pub bound_colleague_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TopologySlackColleague {
    pub uid: String,
    pub name: String,
    pub initials: String,
    pub member_kind: String,
    pub is_owner: bool,
    pub is_whitelisted: bool,
    pub dm_locked: bool,
    pub avatar_url: Option<String>,
    pub has_avatar: bool,
    pub channels: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct TopologyStats {
    pub total: usize,
    pub managed: usize,
    pub unmanaged: usize,
    pub active: usize,
    pub running: usize,
    pub busy: usize,
    pub waiting: usize,
    pub interrupted: usize,
    pub slack_humans: usize,
    pub slack_agents: usize,
    pub channels: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct TeamTopologyResponse {
    pub host_mode: bool,
    pub auto_enroll: bool,
    pub dm_policy: String,
    pub owner: TopologyOwner,
    pub moss_kube: TopologyMossKube,
    pub nodes: Vec<TopologyNode>,
    pub links: Vec<TopologyLink>,
    pub slack_channels: Vec<TopologySlackChannel>,
    pub slack_colleagues: Vec<TopologySlackColleague>,
    pub stats: TopologyStats,
}

// ---------------------------------------------------------------- Shared Builders

/// Resolve a session reference by exact `slot_id`, exact `session_id`, or `cmd::resolve`
/// (display name, tmux name, or id prefix).
pub fn resolve_slot_by_ref<'a>(slots: &'a [Slot], query: &str) -> Result<&'a Slot> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        bail!(tr!("session reference cannot be empty", "会话标识不能为空"));
    }
    if let Some(exact) = slots.iter().find(|s| s.slot_id == trimmed) {
        return Ok(exact);
    }
    if let Some(exact) = slots
        .iter()
        .find(|s| s.session_id == trimmed || s.session_ids.iter().any(|id| id == trimmed))
    {
        return Ok(exact);
    }
    super::resolve(slots, trimmed)
}

/// Resolve a `--parent` value: `"moss"` (case-insensitive) -> `"moss"`, otherwise a local
/// non-Moss session's `slot_id`.
pub fn resolve_parent_id(slots: &[Slot], raw_parent: &str) -> Result<String> {
    let trimmed = raw_parent.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case(MOSS_ROOT_ID) {
        return Ok(MOSS_ROOT_ID.to_string());
    }
    let parent_slot = resolve_slot_by_ref(slots, trimmed)?;
    if parent_slot.is_moss() {
        return Ok(MOSS_ROOT_ID.to_string());
    }
    Ok(parent_slot.slot_id.clone())
}

fn slot_display_name(slot: &Slot) -> String {
    slot.name
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| {
            Path::new(&slot.cwd)
                .file_name()
                .and_then(|n| n.to_str())
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| slot.slot_id.chars().take(10).collect())
        })
}

fn default_group_from_cwd(cwd: &str) -> Option<String> {
    Path::new(cwd)
        .file_name()
        .and_then(|n| n.to_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// List authorized Slack channel display names (`#name`, falling back to `#<cid>`).
pub fn authorized_slack_channel_labels(state_dir: &Path, cfg: &Config) -> Vec<String> {
    let home = moss::home_dir(state_dir);
    let meta_map: HashMap<String, String> = list_channel_metas(&home)
        .into_iter()
        .map(|m| {
            let clean = m.name.trim().trim_start_matches('#').to_string();
            let label = if clean.is_empty() {
                format!("#{}", m.channel_id)
            } else {
                format!("#{clean}")
            };
            (m.channel_id, label)
        })
        .collect();
    let mut out = Vec::new();
    for cid in &cfg.slack.allowed_channel_ids {
        let label = meta_map
            .get(cid)
            .cloned()
            .unwrap_or_else(|| format!("#{cid}"));
        if !out.contains(&label) {
            out.push(label);
        }
    }
    out
}

/// Build the full `OrgCharterContext` for one enrolled (or inspected) local session.
/// Shared by both `hook.rs` (Claude / AGY charter injection) and `cc-moss team whoami`.
pub fn build_org_charter_context(
    registry: &Registry,
    slot: &Slot,
    member: &TeamMember,
    state_dir: &Path,
    cfg: &Config,
) -> OrgCharterContext {
    let home = moss::home_dir(state_dir);
    let moss_name = resolve_bot_display_name(state_dir, &home, None);
    let slots = registry.slots().unwrap_or_default();
    let members = registry.team_members().unwrap_or_default();
    let links = registry.team_links().unwrap_or_default();

    let slot_map: HashMap<&str, &Slot> = slots.iter().map(|s| (s.slot_id.as_str(), s)).collect();
    let member_map: HashMap<&str, &TeamMember> =
        members.iter().map(|m| (m.slot_id.as_str(), m)).collect();

    let summarize_slot = |sid: &str| -> Option<OrgRelationSummary> {
        let s = slot_map.get(sid)?;
        if s.is_archived() {
            return None;
        }
        let status = crate::reconcile::slot_effective_status(s);
        if status == Status::Closed {
            return None;
        }
        let role = member_map.get(sid).and_then(|m| m.org_role.clone());
        Some(OrgRelationSummary {
            id: s.slot_id.clone(),
            name: slot_display_name(s),
            role,
            status: Some(status.as_str().to_string()),
        })
    };

    let parent_id = member.effective_parent();
    let superior = if parent_id == MOSS_ROOT_ID {
        OrgRelationSummary {
            id: MOSS_ROOT_ID.to_string(),
            name: moss_name.clone(),
            role: Some("moss-kube".to_string()),
            status: Some("running".to_string()),
        }
    } else if let Some(parent_summary) = summarize_slot(parent_id) {
        parent_summary
    } else {
        OrgRelationSummary {
            id: parent_id.to_string(),
            name: parent_id.to_string(),
            role: member_map.get(parent_id).and_then(|m| m.org_role.clone()),
            status: None,
        }
    };

    // Peers = explicit `team_links` + same-parent enrolled active siblings (deduplicated).
    let mut seen_peers: HashSet<String> = HashSet::new();
    let mut peers = Vec::new();
    for link in &links {
        let other = if link.from_slot_id == slot.slot_id {
            Some(link.to_slot_id.as_str())
        } else if link.to_slot_id == slot.slot_id {
            Some(link.from_slot_id.as_str())
        } else {
            None
        };
        if let Some(other_id) = other {
            if other_id != slot.slot_id && seen_peers.insert(other_id.to_string()) {
                if let Some(summary) = summarize_slot(other_id) {
                    peers.push(summary);
                }
            }
        }
    }
    if member.enrolled {
        for other_member in &members {
            if other_member.enrolled
                && other_member.slot_id != slot.slot_id
                && other_member.effective_parent() == parent_id
                && seen_peers.insert(other_member.slot_id.clone())
            {
                if let Some(summary) = summarize_slot(&other_member.slot_id) {
                    peers.push(summary);
                }
            }
        }
    }
    peers.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id)));

    // Subordinates = enrolled active members whose `effective_parent() == slot.slot_id`.
    let mut subordinates = Vec::new();
    for other_member in &members {
        if other_member.enrolled
            && other_member.slot_id != slot.slot_id
            && other_member.effective_parent() == slot.slot_id
        {
            if let Some(summary) = summarize_slot(&other_member.slot_id) {
                subordinates.push(summary);
            }
        }
    }
    subordinates.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id)));

    OrgCharterContext {
        session_name: slot_display_name(slot),
        slot_id: slot.slot_id.clone(),
        org_role: member.org_role.clone(),
        team_group: member
            .team_group
            .clone()
            .or_else(|| default_group_from_cwd(&slot.cwd)),
        moss_name,
        superior,
        peers,
        subordinates,
        slack_channels: authorized_slack_channel_labels(state_dir, cfg),
        org_rev: member.org_rev,
    }
}

/// Build the complete `TeamTopologyResponse` snapshot for both `cc-moss team tree --json`
/// and `GET /api/v1/team/topology`.
pub fn build_topology(state_dir: &Path, cfg_path: &Path) -> Result<TeamTopologyResponse> {
    let cfg = Config::load_from(cfg_path).unwrap_or_default();
    let home = moss::home_dir(state_dir);
    let slack_status = moss_core::slack::read_status(state_dir);
    let workers_status = read_workers_status(state_dir).unwrap_or_default();
    let now = now_ms();

    let db_path = state_dir.join("registry.db");
    let (slots, members, raw_links) = if db_path.exists() {
        match Registry::open_read_only(&db_path) {
            Ok(reg) => (
                reg.slots().unwrap_or_default(),
                reg.team_members().unwrap_or_default(),
                reg.team_links().unwrap_or_default(),
            ),
            Err(_) => (Vec::new(), Vec::new(), Vec::new()),
        }
    } else {
        (Vec::new(), Vec::new(), Vec::new())
    };

    let member_map: HashMap<String, TeamMember> = members
        .into_iter()
        .map(|m| (m.slot_id.clone(), m))
        .collect();

    let moss_running = slots
        .iter()
        .any(|s| s.is_moss() && crate::reconcile::slot_effective_status(s) == Status::Running)
        || moss::read(&moss::status_path(state_dir)).is_some();

    let moss_name = resolve_bot_display_name(state_dir, &home, slack_status.as_ref());
    let moss_has_avatar = resolve_avatar_path(state_dir, slack_status.as_ref()).is_some();
    let slack_team = slack_status
        .as_ref()
        .and_then(|s| s.workspace_name.clone())
        .unwrap_or_default();

    // Filter active/recoverable non-archived, non-closed, non-Moss slots.
    let active_slots: Vec<(&Slot, Status)> = slots
        .iter()
        .filter_map(|s| {
            if s.is_archived() || s.is_moss() {
                return None;
            }
            let st = crate::reconcile::slot_effective_status(s);
            if st == Status::Closed {
                return None;
            }
            Some((s, st))
        })
        .collect();

    let active_slot_ids: HashSet<&str> = active_slots
        .iter()
        .map(|(s, _)| s.slot_id.as_str())
        .collect();

    let probe_rows: Vec<(Status, Slot)> = active_slots
        .iter()
        .map(|(s, st)| (*st, (*s).clone()))
        .collect();
    let active_tasks_map = crate::reconcile::probe_active_tasks(&probe_rows, now);

    // Keep lateral links whose endpoints are both present in the active topology.
    let links: Vec<TopologyLink> = raw_links
        .into_iter()
        .filter(|l| {
            active_slot_ids.contains(l.from_slot_id.as_str())
                && active_slot_ids.contains(l.to_slot_id.as_str())
        })
        .map(|l| TopologyLink {
            from_slot_id: l.from_slot_id,
            to_slot_id: l.to_slot_id,
            kind: l.kind,
            note: l.note,
            created_at_ms: l.created_at_ms,
        })
        .collect();

    // Precompute subordinate_count and peer_count for each active node.
    // Match `whoami` / OrgCharterContext: peers = explicit peer links UNION
    // enrolled active siblings sharing the same effective parent.
    let mut subordinate_counts: HashMap<String, usize> = HashMap::new();
    let mut siblings_by_parent: HashMap<String, Vec<String>> = HashMap::new();
    for (slot, _) in &active_slots {
        if let Some(m) = member_map.get(&slot.slot_id) {
            if m.enrolled {
                let raw_parent = m.effective_parent();
                let effective_parent =
                    if raw_parent != MOSS_ROOT_ID && !active_slot_ids.contains(raw_parent) {
                        MOSS_ROOT_ID
                    } else {
                        raw_parent
                    };
                if effective_parent != MOSS_ROOT_ID {
                    *subordinate_counts
                        .entry(effective_parent.to_string())
                        .or_insert(0) += 1;
                }
                siblings_by_parent
                    .entry(effective_parent.to_string())
                    .or_default()
                    .push(slot.slot_id.clone());
            }
        }
    }

    let mut peer_sets: HashMap<String, HashSet<String>> = HashMap::new();
    for siblings in siblings_by_parent.values() {
        for a in siblings {
            let entry = peer_sets.entry(a.clone()).or_default();
            for b in siblings {
                if a != b {
                    entry.insert(b.clone());
                }
            }
        }
    }
    for link in &links {
        peer_sets
            .entry(link.from_slot_id.clone())
            .or_default()
            .insert(link.to_slot_id.clone());
        peer_sets
            .entry(link.to_slot_id.clone())
            .or_default()
            .insert(link.from_slot_id.clone());
    }

    let mut stats = TopologyStats::default();
    let mut nodes: Vec<TopologyNode> = Vec::with_capacity(active_slots.len());
    for (slot, eff_status) in active_slots {
        let member = member_map.get(&slot.slot_id);
        let enrolled = member.is_some_and(|m| m.enrolled);
        let parent_slot_id = if enrolled {
            let raw_parent = member
                .map(TeamMember::effective_parent)
                .unwrap_or(MOSS_ROOT_ID);
            if raw_parent != MOSS_ROOT_ID && !active_slot_ids.contains(raw_parent) {
                Some(MOSS_ROOT_ID.to_string())
            } else {
                Some(raw_parent.to_string())
            }
        } else {
            None
        };
        let org_role = member.and_then(|m| m.org_role.clone());
        let team_group = member
            .and_then(|m| m.team_group.clone())
            .or_else(|| default_group_from_cwd(&slot.cwd));
        let org_rev = member.map_or(0, |m| m.org_rev);
        let injected_rev = member.map_or(0, |m| m.injected_rev);
        let prompt_synced = enrolled && org_rev > 0 && injected_rev >= org_rev;
        let subordinate_count = subordinate_counts.get(&slot.slot_id).copied().unwrap_or(0);
        let peer_count = peer_sets.get(&slot.slot_id).map_or(0, HashSet::len);
        let idle_for_secs = if eff_status == Status::Running && !slot.busy {
            now.saturating_sub(slot.last_active_at_ms).max(0) as u64 / 1000
        } else {
            0
        };

        let active_tasks = active_tasks_map
            .get(&slot.slot_id)
            .copied()
            .unwrap_or_default();
        let has_live_tasks =
            active_tasks.background > 0 || active_tasks.cron > 0 || active_tasks.subagent > 0;
        let recently_active = (slot.last_active_at_ms > 0
            && now.saturating_sub(slot.last_active_at_ms) <= TOPOLOGY_ACTIVE_WINDOW_MS)
            || (eff_status == Status::Running
                && (slot.busy || slot.attention.is_some() || has_live_tasks));

        stats.total += 1;
        if recently_active {
            stats.active += 1;
        }
        if enrolled {
            stats.managed += 1;
        } else {
            stats.unmanaged += 1;
        }
        match eff_status {
            Status::Running => {
                stats.running += 1;
                if slot.busy {
                    stats.busy += 1;
                }
                if slot.attention.is_some() {
                    stats.waiting += 1;
                }
            }
            Status::Interrupted => {
                stats.interrupted += 1;
            }
            Status::Closed => {}
        }

        nodes.push(TopologyNode {
            slot_id: slot.slot_id.clone(),
            session_id: slot.session_id.clone(),
            name: slot_display_name(slot),
            agent: slot.agent.clone(),
            cwd: slot.cwd.clone(),
            status: eff_status.as_str().to_string(),
            busy: slot.busy && eff_status == Status::Running,
            attention: if eff_status == Status::Running {
                slot.attention.clone()
            } else {
                None
            },
            enrolled,
            parent_slot_id,
            org_role,
            team_group,
            org_rev,
            injected_rev,
            prompt_synced,
            subordinate_count,
            peer_count,
            idle_for_secs,
            last_active_at_ms: slot.last_active_at_ms,
            active_tasks,
        });
    }
    nodes.sort_by(|a, b| {
        b.enrolled
            .cmp(&a.enrolled)
            .then_with(|| (a.status != "running").cmp(&(b.status != "running")))
            .then_with(|| b.last_active_at_ms.cmp(&a.last_active_at_ms))
            .then_with(|| a.name.cmp(&b.name))
    });

    // Slack Owner + Colleagues + Channels
    let owner_uid = cfg
        .slack
        .owner_user_id
        .as_deref()
        .or_else(|| {
            slack_status
                .as_ref()
                .and_then(|s| s.owner_user_id.as_deref())
        })
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let active_worker_cids: HashSet<String> = workers_status
        .workers
        .iter()
        .map(|w| w.channel_id.clone())
        .collect();
    let active_workers_count = workers_status.workers.len();

    let channel_metas = list_channel_metas(&home);
    let meta_by_id: HashMap<String, String> = channel_metas
        .iter()
        .map(|m| {
            let clean = m.name.trim().trim_start_matches('#');
            let label = if clean.is_empty() {
                format!("#{}", m.channel_id)
            } else {
                format!("#{clean}")
            };
            (m.channel_id.clone(), label)
        })
        .collect();

    let mut channel_ids: Vec<String> = cfg.slack.allowed_channel_ids.clone();
    for m in &channel_metas {
        if !channel_ids.contains(&m.channel_id) {
            channel_ids.push(m.channel_id.clone());
        }
    }

    let contacts = list_contacts(&home, &CallerScope::OwnerPrivate).unwrap_or_default();
    let mut owner_contact: Option<&moss_core::brain::ContactCard> = None;
    let mut slack_colleagues: Vec<TopologySlackColleague> = Vec::new();
    let mut whitelisted_uids: Vec<String> = Vec::new();

    for c in &contacts {
        let is_owner = owner_uid.as_deref() == Some(c.user_id.as_str());
        if is_owner {
            owner_contact = Some(c);
        }
        let is_whitelisted = is_owner || cfg.slack.allowed_user_ids.iter().any(|u| u == &c.user_id);
        if is_whitelisted && !whitelisted_uids.contains(&c.user_id) {
            whitelisted_uids.push(c.user_id.clone());
        }
        let name = c
            .display_name
            .clone()
            .or_else(|| c.username.clone())
            .unwrap_or_else(|| c.user_id.clone());
        let initials = compute_initials(&name);
        let member_kind = detect_member_kind(c, is_owner).to_string();
        let has_avatar = moss_core::slack::find_cached_user_avatar(state_dir, &c.user_id).is_some();
        let avatar_url = has_avatar.then(|| format!("/api/v1/contacts/{}/avatar", c.user_id));
        let channels = if is_whitelisted {
            channel_ids.clone()
        } else {
            Vec::new()
        };

        if member_kind == "agent" {
            stats.slack_agents += 1;
        } else {
            stats.slack_humans += 1;
        }

        slack_colleagues.push(TopologySlackColleague {
            uid: c.user_id.clone(),
            name,
            initials,
            member_kind,
            is_owner,
            is_whitelisted,
            dm_locked: !is_owner,
            avatar_url,
            has_avatar,
            channels,
        });
    }
    slack_colleagues.sort_by(|a, b| {
        b.is_owner
            .cmp(&a.is_owner)
            .then_with(|| b.is_whitelisted.cmp(&a.is_whitelisted))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });

    let owner = match (&owner_uid, owner_contact) {
        (Some(uid), Some(card)) => {
            let name = card
                .display_name
                .clone()
                .or_else(|| card.username.clone())
                .unwrap_or_else(|| uid.clone());
            let has_avatar = moss_core::slack::find_cached_user_avatar(state_dir, uid).is_some();
            TopologyOwner {
                uid: uid.clone(),
                initials: compute_initials(&name),
                name,
                avatar_url: has_avatar.then(|| format!("/api/v1/contacts/{uid}/avatar")),
                has_avatar,
            }
        }
        (Some(uid), None) => {
            let has_avatar = moss_core::slack::find_cached_user_avatar(state_dir, uid).is_some();
            TopologyOwner {
                uid: uid.clone(),
                name: "Owner".to_string(),
                initials: "OW".to_string(),
                avatar_url: has_avatar.then(|| format!("/api/v1/contacts/{uid}/avatar")),
                has_avatar,
            }
        }
        (None, _) => TopologyOwner {
            uid: String::new(),
            name: "Owner".to_string(),
            initials: "OW".to_string(),
            avatar_url: None,
            has_avatar: false,
        },
    };

    let slack_channels: Vec<TopologySlackChannel> = channel_ids
        .iter()
        .map(|cid| TopologySlackChannel {
            channel_id: cid.clone(),
            name: meta_by_id
                .get(cid)
                .cloned()
                .unwrap_or_else(|| format!("#{cid}")),
            worker_active: active_worker_cids.contains(cid),
            confidentiality: "strict".to_string(),
            bound_colleague_ids: whitelisted_uids.clone(),
        })
        .collect();
    stats.channels = slack_channels.len();

    Ok(TeamTopologyResponse {
        host_mode: cfg.is_moss_kube_enabled(),
        auto_enroll: cfg.team.auto_enroll,
        dm_policy: DM_POLICY_OWNER_ONLY_DEFLECT.to_string(),
        owner,
        moss_kube: TopologyMossKube {
            name: moss_name,
            avatar_url: "/api/v1/identity/avatar".to_string(),
            has_avatar: moss_has_avatar,
            backend: cfg.moss.backend.as_str().to_string(),
            mode: cfg.moss.mode.as_str().to_string(),
            running: moss_running,
            slack_team,
            active_workers: active_workers_count,
        },
        nodes,
        links,
        slack_channels,
        slack_colleagues,
        stats,
    })
}

// ---------------------------------------------------------------- CLI Entry Point

pub enum Action {
    Tree {
        json: bool,
    },
    Whoami {
        json: bool,
    },
    Enroll {
        session: String,
        parent: Option<String>,
        role: Option<String>,
        group: Option<String>,
        notify: bool,
    },
    Unenroll {
        session: String,
    },
    Parent {
        session: String,
        parent: String,
    },
    Role {
        session: String,
        role: String,
    },
    Link {
        session_a: String,
        session_b: String,
        note: Option<String>,
    },
    Unlink {
        session_a: String,
        session_b: String,
    },
}

pub fn run(action: Action) -> Result<()> {
    match action {
        Action::Tree { json } => run_tree(json),
        Action::Whoami { json } => run_whoami(json),
        Action::Enroll {
            session,
            parent,
            role,
            group,
            notify,
        } => run_enroll(
            &session,
            parent.as_deref(),
            role.as_deref(),
            group.as_deref(),
            notify,
        ),
        Action::Unenroll { session } => run_unenroll(&session),
        Action::Parent { session, parent } => run_parent(&session, &parent),
        Action::Role { session, role } => run_role(&session, &role),
        Action::Link {
            session_a,
            session_b,
            note,
        } => run_link(&session_a, &session_b, note.as_deref()),
        Action::Unlink {
            session_a,
            session_b,
        } => run_unlink(&session_a, &session_b),
    }
}

fn run_tree(json_out: bool) -> Result<()> {
    let state_dir = store_dir::state_dir();
    let cfg_path = moss_core::config::config_path();
    let topo = build_topology(&state_dir, &cfg_path)?;
    if json_out {
        println!("{}", serde_json::to_string_pretty(&topo)?);
        return Ok(());
    }

    let owner_tag = if topo.owner.uid.is_empty() {
        topo.owner.name.clone()
    } else {
        format!("{} ({})", topo.owner.name, topo.owner.uid)
    };
    println!(
        "{}",
        tr!(format!("Owner: {owner_tag}"), format!("Owner：{owner_tag}"))
    );
    let moss_state = if topo.moss_kube.running {
        "running"
    } else {
        "stopped"
    };
    println!(
        "└─ {} [moss-kube · {} · {} · {}]",
        topo.moss_kube.name, topo.moss_kube.backend, topo.moss_kube.mode, moss_state
    );

    let managed: Vec<&TopologyNode> = topo.nodes.iter().filter(|n| n.enrolled).collect();
    let unmanaged: Vec<&TopologyNode> = topo.nodes.iter().filter(|n| !n.enrolled).collect();

    if managed.is_empty() {
        println!(
            "   {}",
            tr!("(no enrolled sessions yet)", "（暂无已入编会话）")
        );
    } else {
        let mut by_parent: HashMap<&str, Vec<&TopologyNode>> = HashMap::new();
        for node in &managed {
            let parent = node.parent_slot_id.as_deref().unwrap_or(MOSS_ROOT_ID);
            by_parent.entry(parent).or_default().push(*node);
        }
        let mut visited = HashSet::new();
        print_tree_children(MOSS_ROOT_ID, "   ", &by_parent, &mut visited);
    }

    if !unmanaged.is_empty() {
        println!();
        println!(
            "{}",
            tr!(
                format!("Unmanaged / orphan sessions ({}):", unmanaged.len()),
                format!("游离待收编会话（{}）：", unmanaged.len())
            )
        );
        for n in unmanaged {
            let group = n.team_group.as_deref().unwrap_or("-");
            println!(
                "  · {} [{} · {} · group:{}] ({})",
                n.name,
                n.agent,
                n.status,
                group,
                &n.slot_id[..n.slot_id.len().min(10)]
            );
        }
    }

    if !topo.slack_channels.is_empty() || !topo.slack_colleagues.is_empty() {
        println!();
        println!(
            "{}",
            tr!(
                format!(
                    "Slack collaboration (DM policy: {}): {} channel(s), {} human(s), {} agent(s)",
                    topo.dm_policy,
                    topo.stats.channels,
                    topo.stats.slack_humans,
                    topo.stats.slack_agents
                ),
                format!(
                    "Slack 外部协作（私信策略：仅 Owner 开放）：{} 个群组 · {} 位真人同事 · {} 位 Agent 同事",
                    topo.stats.channels, topo.stats.slack_humans, topo.stats.slack_agents
                )
            )
        );
        for ch in &topo.slack_channels {
            let w = if ch.worker_active { "warm" } else { "idle" };
            println!("  · {} ({}) [worker:{w} · strict]", ch.name, ch.channel_id);
        }
    }
    Ok(())
}

fn print_tree_children(
    parent_id: &str,
    prefix: &str,
    by_parent: &HashMap<&str, Vec<&TopologyNode>>,
    visited: &mut HashSet<String>,
) {
    let Some(children) = by_parent.get(parent_id) else {
        return;
    };
    let last_idx = children.len().saturating_sub(1);
    for (idx, child) in children.iter().enumerate() {
        if !visited.insert(child.slot_id.clone()) {
            continue;
        }
        let branch = if idx == last_idx { "└─" } else { "├─" };
        let role = child.org_role.as_deref().unwrap_or("member");
        let group = child.team_group.as_deref().unwrap_or("-");
        let state = if child.busy {
            "busy"
        } else if child.attention.is_some() {
            "waiting"
        } else {
            child.status.as_str()
        };
        let mut meta = vec![
            child.agent.as_str().to_string(),
            role.to_string(),
            format!("group:{group}"),
            state.to_string(),
        ];
        if child.peer_count > 0 {
            meta.push(format!("peers:{}", child.peer_count));
        }
        if child.subordinate_count > 0 {
            meta.push(format!("subs:{}", child.subordinate_count));
        }
        println!("{prefix}{branch} {} [{}]", child.name, meta.join(" · "));
        let next_prefix = if idx == last_idx {
            format!("{prefix}   ")
        } else {
            format!("{prefix}│  ")
        };
        print_tree_children(&child.slot_id, &next_prefix, by_parent, visited);
    }
}

fn resolve_calling_slot(slots: &[Slot]) -> Option<&Slot> {
    let probe = super::whoami::probe_current_process();
    if let Some((slot, _)) = super::whoami::resolve_self(slots, &probe, proc::is_alive) {
        return Some(slot);
    }
    // Fallback for scripts/tests where `CC_MOSS_SLOT_ID` is explicitly exported in env.
    if let Ok(env_id) = std::env::var(SLOT_ID_ENV) {
        let trimmed = env_id.trim();
        if !trimmed.is_empty() {
            if let Some(slot) = slots
                .iter()
                .find(|s| s.slot_id == trimmed && !s.is_archived())
            {
                return Some(slot);
            }
        }
    }
    // Fallback for explicit TMUX_PANE match.
    if let Some(ref tmux) = probe.tmux {
        if let Some(slot) = slots.iter().find(|s| {
            !s.is_archived()
                && s.tmux
                    .as_ref()
                    .is_some_and(|t| t.socket == tmux.socket && t.pane_id == tmux.pane_id)
        }) {
            return Some(slot);
        }
    }
    None
}

fn run_whoami(json_out: bool) -> Result<()> {
    let db_path = store_dir::registry_path();
    if !db_path.exists() {
        return print_whoami_unmanaged(json_out);
    }
    let registry = Registry::open_read_only(&db_path)?;
    let slots = registry.slots()?;
    let Some(slot) = resolve_calling_slot(&slots) else {
        return print_whoami_unmanaged(json_out);
    };

    let state_dir = store_dir::state_dir();
    let cfg = Config::load().unwrap_or_default();
    let member = registry
        .team_member(&slot.slot_id)?
        .unwrap_or_else(|| TeamMember {
            slot_id: slot.slot_id.clone(),
            parent_slot_id: None,
            org_role: None,
            team_group: default_group_from_cwd(&slot.cwd),
            enrolled: false,
            org_rev: 0,
            injected_rev: 0,
            updated_at_ms: 0,
        });
    let ctx = build_org_charter_context(&registry, slot, &member, &state_dir, &cfg);

    if json_out {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "slot_id": ctx.slot_id,
                "name": ctx.session_name,
                "org_role": ctx.org_role,
                "team_group": ctx.team_group,
                "enrolled": member.enrolled,
                "org_rev": member.org_rev,
                "injected_rev": member.injected_rev,
                "superior": if member.enrolled { Some(&ctx.superior) } else { None },
                "peers": ctx.peers,
                "subordinates": ctx.subordinates,
                "slack_channels": ctx.slack_channels,
            }))?
        );
        return Ok(());
    }

    println!(
        "{}",
        tr!(
            format!("Session: {} ({})", ctx.session_name, ctx.slot_id),
            format!("当前会话：{}（{}）", ctx.session_name, ctx.slot_id)
        )
    );
    println!("  enrolled:       {}", member.enrolled);
    println!(
        "  org_role:       {}",
        ctx.org_role.as_deref().unwrap_or("-")
    );
    println!(
        "  team_group:     {}",
        ctx.team_group.as_deref().unwrap_or("-")
    );
    if member.enrolled {
        println!(
            "  superior:       {} ({})",
            ctx.superior.name, ctx.superior.id
        );
    } else {
        println!("  superior:       -");
    }
    let peers_list = if ctx.peers.is_empty() {
        "-".to_string()
    } else {
        ctx.peers
            .iter()
            .map(|p| p.name.clone())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let subs_list = if ctx.subordinates.is_empty() {
        "-".to_string()
    } else {
        ctx.subordinates
            .iter()
            .map(|s| s.name.clone())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let channels_list = if ctx.slack_channels.is_empty() {
        "-".to_string()
    } else {
        ctx.slack_channels.join(", ")
    };
    println!("  peers:          {peers_list}");
    println!("  subordinates:   {subs_list}");
    println!("  slack_channels: {channels_list}");
    Ok(())
}

fn print_whoami_unmanaged(json_out: bool) -> Result<()> {
    if json_out {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "slot_id": null,
                "name": null,
                "org_role": null,
                "team_group": null,
                "enrolled": false,
                "superior": null,
                "peers": [],
                "subordinates": [],
                "slack_channels": [],
            }))?
        );
    } else {
        println!(
            "{}",
            tr!(
                "Not inside a managed cc-moss session.",
                "当前不在 cc-moss 托管会话中。"
            )
        );
    }
    Ok(())
}

fn run_enroll(
    session: &str,
    parent: Option<&str>,
    role: Option<&str>,
    group: Option<&str>,
    notify: bool,
) -> Result<()> {
    let registry = Registry::open(&store_dir::registry_path())?;
    let slots = registry.slots()?;
    let slot = resolve_slot_by_ref(&slots, session)?;
    if slot.is_moss() {
        bail!(tr!(
            "moss-kube is the org root and cannot be enrolled as a subordinate session",
            "moss-kube 本身是组织主脑，不能作为下级会话入编"
        ));
    }
    let parent_id = match parent {
        Some(p) => resolve_parent_id(&slots, p)?,
        None => MOSS_ROOT_ID.to_string(),
    };
    let eff_group = group
        .map(str::to_string)
        .or_else(|| default_group_from_cwd(&slot.cwd));
    let member = registry.team_enroll(
        &slot.slot_id,
        Some(&parent_id),
        role,
        eff_group.as_deref(),
        now_ms(),
    )?;
    let name = slot_display_name(slot);
    println!(
        "{}",
        tr!(
            format!(
                "Enrolled `{name}` under `{}` (role: {}, group: {}, rev {}).",
                member.effective_parent(),
                member.org_role.as_deref().unwrap_or("-"),
                member.team_group.as_deref().unwrap_or("-"),
                member.org_rev
            ),
            format!(
                "已收编 `{name}`，直属 `{}`（角色：{} · 分组：{} · rev {}）。",
                member.effective_parent(),
                member.org_role.as_deref().unwrap_or("-"),
                member.team_group.as_deref().unwrap_or("-"),
                member.org_rev
            )
        )
    );
    if notify && crate::reconcile::slot_effective_status(slot) == Status::Running && !slot.busy {
        let note = tr!(
            format!(
                "[moss-team] You have been enrolled under `{}` (role: {}). Run `cc-moss team whoami --json` to view your org context.",
                member.effective_parent(),
                member.org_role.as_deref().unwrap_or("member")
            ),
            format!(
                "[moss-team] 你已被纳入组织架构（上级：{} · 角色：{}）。执行 `cc-moss team whoami --json` 可查看最新上下平级关系。",
                member.effective_parent(),
                member.org_role.as_deref().unwrap_or("执行成员")
            )
        );
        let _ = super::send::send_to_slot(&store_dir::state_dir(), slot, &note);
    }
    Ok(())
}

fn run_unenroll(session: &str) -> Result<()> {
    let registry = Registry::open(&store_dir::registry_path())?;
    let slots = registry.slots()?;
    let slot = resolve_slot_by_ref(&slots, session)?;
    registry.team_unenroll(&slot.slot_id, now_ms())?;
    let name = slot_display_name(slot);
    println!(
        "{}",
        tr!(
            format!("Unenrolled `{name}` (moved to unmanaged pool)."),
            format!("已将 `{name}` 移出组织编队（归入游离池）。")
        )
    );
    Ok(())
}

fn run_parent(session: &str, parent: &str) -> Result<()> {
    let registry = Registry::open(&store_dir::registry_path())?;
    let slots = registry.slots()?;
    let slot = resolve_slot_by_ref(&slots, session)?;
    if slot.is_moss() {
        bail!(tr!(
            "cannot reparent moss-kube",
            "不能修改 moss-kube 主脑的上级"
        ));
    }
    let parent_id = resolve_parent_id(&slots, parent)?;
    let member =
        registry.team_update_member(&slot.slot_id, Some(&parent_id), None, None, now_ms())?;
    let name = slot_display_name(slot);
    println!(
        "{}",
        tr!(
            format!(
                "Updated superior of `{name}` to `{}` (rev {}).",
                member.effective_parent(),
                member.org_rev
            ),
            format!(
                "已调整 `{name}` 的直属上级为 `{}`（rev {}）。",
                member.effective_parent(),
                member.org_rev
            )
        )
    );
    Ok(())
}

fn run_role(session: &str, role: &str) -> Result<()> {
    let registry = Registry::open(&store_dir::registry_path())?;
    let slots = registry.slots()?;
    let slot = resolve_slot_by_ref(&slots, session)?;
    let member = registry.team_update_member(&slot.slot_id, None, Some(role), None, now_ms())?;
    let name = slot_display_name(slot);
    println!(
        "{}",
        tr!(
            format!(
                "Updated role of `{name}` to `{}` (rev {}).",
                member.org_role.as_deref().unwrap_or("-"),
                member.org_rev
            ),
            format!(
                "已设置 `{name}` 的角色为 `{}`（rev {}）。",
                member.org_role.as_deref().unwrap_or("-"),
                member.org_rev
            )
        )
    );
    Ok(())
}

fn run_link(session_a: &str, session_b: &str, note: Option<&str>) -> Result<()> {
    let registry = Registry::open(&store_dir::registry_path())?;
    let slots = registry.slots()?;
    let slot_a = resolve_slot_by_ref(&slots, session_a)?;
    let slot_b = resolve_slot_by_ref(&slots, session_b)?;
    registry.team_add_link(
        &slot_a.slot_id,
        &slot_b.slot_id,
        LinkKind::Peer,
        note,
        now_ms(),
    )?;
    println!(
        "{}",
        tr!(
            format!(
                "Linked `{}` <-> `{}` as peers.",
                slot_display_name(slot_a),
                slot_display_name(slot_b)
            ),
            format!(
                "已建立平级协作连线：`{}` <-> `{}`。",
                slot_display_name(slot_a),
                slot_display_name(slot_b)
            )
        )
    );
    Ok(())
}

fn run_unlink(session_a: &str, session_b: &str) -> Result<()> {
    let registry = Registry::open(&store_dir::registry_path())?;
    let slots = registry.slots()?;
    let slot_a = resolve_slot_by_ref(&slots, session_a)?;
    let slot_b = resolve_slot_by_ref(&slots, session_b)?;
    let removed = registry.team_remove_link(&slot_a.slot_id, &slot_b.slot_id, now_ms())?;
    println!(
        "{}",
        tr!(
            format!(
                "Removed {removed} link(s) between `{}` and `{}`.",
                slot_display_name(slot_a),
                slot_display_name(slot_b)
            ),
            format!(
                "已移除 `{}` 与 `{}` 之间的 {removed} 条协作连线。",
                slot_display_name(slot_a),
                slot_display_name(slot_b)
            )
        )
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use moss_core::agent::AgentKind;
    use moss_core::brain::contacts::{upsert_contact, ContactUpdate};
    use moss_core::event::{Context, Event, StartSource};

    fn seed_slot(reg: &mut Registry, sid: &str, name: &str, cwd: &str, now: i64) -> Slot {
        let ev = Event::Start {
            source: StartSource::Startup,
            session_id: sid.to_string(),
            cwd: cwd.to_string(),
            title: Some(name.to_string()),
            transcript_path: None,
        };
        let ctx = Context {
            pid: None,
            pid_start: None,
            tmux: None,
            launch_args: None,
            provider: None,
            now_ms: now,
        };
        reg.apply_for(AgentKind::Claude, &ev, &ctx).unwrap();
        reg.slots()
            .unwrap()
            .into_iter()
            .find(|s| s.session_id == sid)
            .unwrap()
    }

    #[test]
    fn topology_and_charter_context_reflect_hierarchy_peers_and_slack_colleagues() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path();
        let cfg_path = state.join("config.toml");
        std::fs::write(
            &cfg_path,
            "[moss]\nenabled = true\nmode = \"host\"\nbackend = \"agy\"\n\
             [slack]\nenabled = true\nowner_user_id = \"U0OWNER0001\"\n\
             allowed_user_ids = [\"U0HUMAN0002\", \"U0AGENT0003\"]\n\
             allowed_channel_ids = [\"C0DEV000001\"]\n\
             [team]\nauto_enroll = false\n",
        )
        .unwrap();

        let home = moss::home_dir(state);
        std::fs::create_dir_all(home.join("contacts")).unwrap();
        upsert_contact(
            &home,
            &ContactUpdate {
                user_id: "U0OWNER0001".into(),
                display_name: Some("Alice Owner".into()),
                role: Some("Owner".into()),
                ..Default::default()
            },
        )
        .unwrap();
        upsert_contact(
            &home,
            &ContactUpdate {
                user_id: "U0HUMAN0002".into(),
                display_name: Some("Bob Engineer".into()),
                role: Some("Backend Engineer".into()),
                ..Default::default()
            },
        )
        .unwrap();
        upsert_contact(
            &home,
            &ContactUpdate {
                user_id: "U0AGENT0003".into(),
                display_name: Some("HelperBot".into()),
                role: Some("AI Agent".into()),
                ..Default::default()
            },
        )
        .unwrap();

        let now = now_ms();
        let mut reg = Registry::open(&state.join("registry.db")).unwrap();
        let leader = seed_slot(&mut reg, "sess-leader", "lead-api", "/tmp/work/api", now);
        let worker = seed_slot(&mut reg, "sess-worker", "sub-worker", "/tmp/work/api", now);
        let peer = seed_slot(&mut reg, "sess-peer", "web-ui", "/tmp/work/web", now);
        let orphan = seed_slot(&mut reg, "sess-orphan", "scratch", "/tmp/work/misc", now);

        reg.team_enroll(
            &leader.slot_id,
            Some(MOSS_ROOT_ID),
            Some("leader"),
            Some("core"),
            now,
        )
        .unwrap();
        reg.team_enroll(
            &worker.slot_id,
            Some(&leader.slot_id),
            Some("worker"),
            Some("core"),
            now,
        )
        .unwrap();
        reg.team_enroll(
            &peer.slot_id,
            Some(MOSS_ROOT_ID),
            Some("frontend"),
            Some("web"),
            now,
        )
        .unwrap();
        reg.team_add_link(
            &leader.slot_id,
            &peer.slot_id,
            LinkKind::Peer,
            Some("API contract"),
            now,
        )
        .unwrap();

        // Check OrgCharterContext for leader: superior = moss, peers = [web-ui], subordinates = [sub-worker].
        let leader_member = reg.team_member(&leader.slot_id).unwrap().unwrap();
        let cfg = Config::load_from(&cfg_path).unwrap();
        let charter_ctx = build_org_charter_context(&reg, &leader, &leader_member, state, &cfg);
        assert_eq!(charter_ctx.superior.id, MOSS_ROOT_ID);
        assert_eq!(charter_ctx.peers.len(), 1);
        assert_eq!(charter_ctx.peers[0].id, peer.slot_id);
        assert_eq!(charter_ctx.subordinates.len(), 1);
        assert_eq!(charter_ctx.subordinates[0].id, worker.slot_id);
        assert_eq!(charter_ctx.slack_channels, vec!["#C0DEV000001".to_string()]);

        // Check full topology response schema & stats.
        let topo = build_topology(state, &cfg_path).unwrap();
        assert!(topo.host_mode);
        assert!(!topo.auto_enroll);
        assert_eq!(topo.dm_policy, "owner_only_deflect");
        assert_eq!(topo.owner.uid, "U0OWNER0001");
        assert_eq!(topo.owner.name, "Alice Owner");
        assert_eq!(topo.stats.total, 4);
        assert_eq!(topo.stats.managed, 3);
        assert_eq!(topo.stats.unmanaged, 1);
        assert_eq!(topo.stats.slack_humans, 2);
        assert_eq!(topo.stats.slack_agents, 1);
        assert_eq!(topo.stats.channels, 1);
        assert_eq!(topo.links.len(), 1);

        let orphan_node = topo
            .nodes
            .iter()
            .find(|n| n.slot_id == orphan.slot_id)
            .unwrap();
        assert!(!orphan_node.enrolled);
        assert!(orphan_node.parent_slot_id.is_none());

        let leader_node = topo
            .nodes
            .iter()
            .find(|n| n.slot_id == leader.slot_id)
            .unwrap();
        assert!(leader_node.enrolled);
        assert_eq!(leader_node.subordinate_count, 1);
        assert_eq!(leader_node.peer_count, 1);
        assert!(!leader_node.prompt_synced);

        let agent_col = topo
            .slack_colleagues
            .iter()
            .find(|c| c.uid == "U0AGENT0003")
            .unwrap();
        assert_eq!(agent_col.member_kind, "agent");
        assert!(agent_col.dm_locked);

        let owner_col = topo
            .slack_colleagues
            .iter()
            .find(|c| c.uid == "U0OWNER0001")
            .unwrap();
        assert_eq!(owner_col.member_kind, "human");
        assert!(!owner_col.dm_locked);
    }
}
