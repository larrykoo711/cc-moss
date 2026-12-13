//! `cc-moss new`: a fresh named Claude Code session in its own tmux session.

use std::collections::HashSet;
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{bail, Context as _, Result};
use moss_core::agent::AgentKind;
use moss_core::config::{Config, PermissionMode};
use moss_core::host::{BackendKind, HostBackend, SpawnSpec, TmuxBackend};
use moss_core::host_rex::RexBackend;
use moss_core::launch_args::{sets_permissions, without_permissions};
use moss_core::registry::Registry;
use moss_core::slot::{now_ms, Status};
use moss_core::team::{
    sanitize_label, LinkKind, ENV_TEAM_ENROLLED, ENV_TEAM_GROUP, ENV_TEAM_PARENT, ENV_TEAM_PEERS,
    ENV_TEAM_ROLE, MAX_LABEL_CHARS, MOSS_ROOT_ID,
};
use moss_core::tmux::{NewSessionFailure, Pane, Socket};
use moss_core::{naming, proc, store_dir};
use serde_json::json;

pub struct NewArgs {
    pub name: Option<String>,
    pub dir: Option<PathBuf>,
    pub agent: Option<AgentKind>,
    pub backend: Option<BackendKind>,
    pub parent: Option<String>,
    pub role: Option<String>,
    pub group: Option<String>,
    pub peers: Vec<String>,
    pub detach: bool,
    /// 兼容旧命令；新建不再把此参数解释为恢复已有会话。
    pub yes: bool,
    pub safe: bool,
    pub claude_args: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct TeamLaunchPlan {
    parent_id: String,
    role: Option<String>,
    group: Option<String>,
    peers: Vec<String>,
}

fn resolve_team_launch_plan(
    config: &Config,
    args: &NewArgs,
    cwd: &std::path::Path,
) -> Result<Option<TeamLaunchPlan>> {
    if !config.is_moss_kube_enabled() {
        return Ok(None);
    }
    let db_path = store_dir::registry_path();
    let (slots, members) = if db_path.exists() {
        Registry::open_read_only(&db_path)
            .map(|r| {
                (
                    r.slots().unwrap_or_default(),
                    r.team_members().unwrap_or_default(),
                )
            })
            .unwrap_or_default()
    } else {
        (Vec::new(), Vec::new())
    };
    let member_map: std::collections::HashMap<&str, &moss_core::team::TeamMember> = members
        .iter()
        .map(|m| (m.slot_id.as_str(), m))
        .collect();

    let caller_slot = detect_caller_slot(&slots);
    let caller_member = caller_slot.and_then(|s| member_map.get(s.slot_id.as_str()).copied());

    let explicit_group = args
        .group
        .as_deref()
        .and_then(|g| sanitize_label(g, MAX_LABEL_CHARS));
    let cwd_group = super::team::default_group_from_cwd(&cwd.to_string_lossy())
        .and_then(|g| sanitize_label(&g, MAX_LABEL_CHARS));

    let (parent_id, inherited_group) = match args.parent.as_deref() {
        Some(raw) => {
            let resolved = super::team::resolve_parent_id(&slots, raw)?;
            if resolved != MOSS_ROOT_ID {
                let parent_enrolled = member_map
                    .get(resolved.as_str())
                    .is_some_and(|m| m.enrolled);
                if !parent_enrolled {
                    bail!(
                        "parent session `{raw}` is not enrolled in moss-team; enroll it first or pass `--parent moss`"
                    );
                }
                if let Some(caller) = caller_slot {
                    if !caller.is_moss() && resolved != caller.slot_id {
                        let allowed = is_descendant_in_map(&member_map, &caller.slot_id, &resolved);
                        if !allowed {
                            bail!(
                                "pyramid org policy: session `{}` can only attach new sub-sessions under itself, its own subordinates, or `moss` (not `{raw}`)",
                                caller.name.as_deref().unwrap_or(&caller.slot_id)
                            );
                        }
                    }
                }
            }
            let grp = member_map
                .get(resolved.as_str())
                .and_then(|m| m.team_group.clone());
            (resolved, grp)
        }
        None => {
            if let (Some(caller), Some(cm)) = (caller_slot, caller_member) {
                if !caller.is_moss()
                    && cm.enrolled
                    && same_workspace_or_group(
                        &caller.cwd,
                        cwd,
                        cm.team_group.as_deref(),
                        explicit_group.as_deref().or(cwd_group.as_deref()),
                    )
                {
                    (caller.slot_id.clone(), cm.team_group.clone())
                } else {
                    (MOSS_ROOT_ID.to_string(), None)
                }
            } else {
                (MOSS_ROOT_ID.to_string(), None)
            }
        }
    };

    let role = args
        .role
        .as_deref()
        .and_then(|r| sanitize_label(r, MAX_LABEL_CHARS));
    let group = explicit_group.or(inherited_group).or(cwd_group);

    let mut peers = Vec::new();
    for raw_peer in &args.peers {
        let peer_slot = super::team::resolve_slot_by_ref(&slots, raw_peer)?;
        if !peer_slot.is_moss() && !peers.contains(&peer_slot.slot_id) {
            peers.push(peer_slot.slot_id.clone());
        }
    }

    Ok(Some(TeamLaunchPlan {
        parent_id,
        role,
        group,
        peers,
    }))
}

fn is_descendant_in_map(
    member_map: &std::collections::HashMap<&str, &moss_core::team::TeamMember>,
    ancestor: &str,
    candidate: &str,
) -> bool {
    let mut cursor = candidate;
    for _ in 0..64 {
        let Some(m) = member_map.get(cursor) else {
            return false;
        };
        if !m.enrolled {
            return false;
        }
        let parent = m.effective_parent();
        if parent == ancestor {
            return true;
        }
        if parent == MOSS_ROOT_ID {
            return false;
        }
        cursor = parent;
    }
    false
}

fn same_workspace_or_group(
    caller_cwd: &str,
    target_cwd: &std::path::Path,
    caller_group: Option<&str>,
    target_group: Option<&str>,
) -> bool {
    let caller_path = std::path::Path::new(caller_cwd);
    if !caller_cwd.is_empty() {
        let c_canon = std::fs::canonicalize(caller_path).unwrap_or_else(|_| caller_path.to_path_buf());
        let t_canon = std::fs::canonicalize(target_cwd).unwrap_or_else(|_| target_cwd.to_path_buf());
        if t_canon.starts_with(&c_canon) || c_canon.starts_with(&t_canon) {
            return true;
        }
    }
    if let (Some(cg), Some(tg)) = (caller_group, target_group) {
        if !cg.is_empty() && cg.eq_ignore_ascii_case(tg) {
            return true;
        }
    }
    false
}

fn detect_caller_slot(slots: &[moss_core::slot::Slot]) -> Option<&moss_core::slot::Slot> {
    let probe = super::whoami::probe_current_process();
    if let Some((slot, _)) = super::whoami::resolve_self(slots, &probe, proc::is_alive) {
        return (!slot.is_moss()).then_some(slot);
    }
    if let Ok(env_id) = std::env::var(moss_core::event::SLOT_ID_ENV) {
        let trimmed = env_id.trim();
        if !trimmed.is_empty() {
            if let Some(slot) = slots
                .iter()
                .find(|s| s.slot_id == trimmed && !s.is_archived() && !s.is_moss())
            {
                return Some(slot);
            }
        }
    }
    if let Some(ref tmux) = probe.tmux {
        if let Some(slot) = slots.iter().find(|s| {
            !s.is_archived()
                && !s.is_moss()
                && s.tmux
                    .as_ref()
                    .is_some_and(|t| t.socket == tmux.socket && t.pane_id == tmux.pane_id)
        }) {
            return Some(slot);
        }
    }
    None
}

fn push_team_env(argv: &mut Vec<String>, plan: &TeamLaunchPlan) {
    argv.push(format!("{ENV_TEAM_ENROLLED}=1"));
    argv.push(format!("{ENV_TEAM_PARENT}={}", plan.parent_id));
    if let Some(ref role) = plan.role {
        argv.push(format!("{ENV_TEAM_ROLE}={role}"));
    }
    if let Some(ref group) = plan.group {
        argv.push(format!("{ENV_TEAM_GROUP}={group}"));
    }
    if !plan.peers.is_empty() {
        argv.push(format!("{ENV_TEAM_PEERS}={}", plan.peers.join(",")));
    }
}

fn enroll_spawned_slot(slot_id: &str, plan: &TeamLaunchPlan) {
    let Ok(registry) = Registry::open(&store_dir::registry_path()) else {
        return;
    };
    if registry.read_only() {
        return;
    }
    let now = now_ms();
    let _ = registry.team_enroll(
        slot_id,
        Some(&plan.parent_id),
        plan.role.as_deref(),
        plan.group.as_deref(),
        now,
    );
    for peer_id in &plan.peers {
        if peer_id != slot_id {
            let _ = registry.team_add_link(slot_id, peer_id, LinkKind::Peer, None, now);
        }
    }
}

pub fn run(args: NewArgs) -> Result<()> {
    create(args, false)
}

pub fn run_json(args: NewArgs) -> Result<()> {
    if !args.detach {
        bail!("new --json requires --detach");
    }
    create(args, true)
}

fn occupied_names() -> Result<HashSet<String>> {
    let path = store_dir::registry_path();
    if !path.exists() {
        return Ok(HashSet::new());
    }
    Ok(Registry::open(&path)?
        .slots()?
        .into_iter()
        .filter(|slot| {
            !slot.is_archived() && slot.effective_status(proc::is_alive) != Status::Closed
        })
        .filter_map(|slot| slot.name)
        .map(|name| naming::sanitize(&name))
        .collect())
}

fn create(args: NewArgs, json_out: bool) -> Result<()> {
    let config = Config::load()?;
    let agent = args.agent.unwrap_or(config.sessions.default_agent);
    match agent {
        AgentKind::Claude => {
            if !moss_core::launch_args::fresh_arguments(&args.claude_args)
                || !moss_core::launch_args::fresh_arguments(&config.claude.default_args)
            {
                bail!("new requires fresh-session arguments; use native claude for explicit resume/continue and pass the new name as a positional argument");
            }
        }
        AgentKind::Agy => {
            if has_agy_resume_flag(&args.claude_args)
                || has_agy_resume_flag(&config.agy.default_args)
            {
                bail!("new --agent agy requires fresh-session arguments; use `cc-moss restore` or `agy --conversation` to resume");
            }
        }
    }
    let current = std::env::current_dir()?;
    let requested = args.dir.clone().unwrap_or_else(|| current.clone());
    let requested = if requested.is_absolute() {
        requested
    } else {
        current.join(requested)
    };
    let wd_context = match agent {
        AgentKind::Claude => super::working_directory::current_context()?,
        AgentKind::Agy => super::working_directory::agy_context()?,
    };
    let validated = moss_core::working_directory::check(&requested, &wd_context)?;
    let cwd = validated.canonical().to_path_buf();
    let team_plan = resolve_team_launch_plan(&config, &args, &cwd)?;
    let launch_env = match agent {
        AgentKind::Claude => {
            let launch_source =
                moss_core::provider::LaunchSource::capture(std::env::var_os("CLAUDE_CONFIG_DIR"));
            let mut env = launch_source.env_argv().map_err(anyhow::Error::msg)?;
            env.push(format!("HOME={}", validated.target_home().display()));
            env
        }
        AgentKind::Agy => {
            // Strip SSH session variables so `agy` does not misdetect a remote
            // headless shell and fall back to degraded TUI rendering.
            let mut env = vec![
                "env".to_string(),
                "-u".to_string(),
                "SSH_CONNECTION".to_string(),
                "-u".to_string(),
                "SSH_CLIENT".to_string(),
                "-u".to_string(),
                "SSH_TTY".to_string(),
            ];
            if let Some(dir) = std::env::var_os("GEMINI_CONFIG_DIR").filter(|v| !v.is_empty()) {
                let s = dir.to_string_lossy();
                if !s.chars().any(char::is_control) {
                    env.push(format!("GEMINI_CONFIG_DIR={s}"));
                }
            }
            env.push(format!("HOME={}", validated.target_home().display()));
            env
        }
    };
    let backend_kind = args.backend.unwrap_or(config.multiplexer.backend);
    match backend_kind {
        BackendKind::Tmux => super::launch::require_tmux()?,
        BackendKind::Rex => {
            super::launch::require_rex()?;
        }
    }
    let seed = args.name.clone().unwrap_or_else(|| {
        cwd.file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "session".into())
    });
    let _ = args.yes;
    let session_id = uuid::Uuid::new_v4().to_string();
    let slot_id = moss_core::registry::generate_slot_id();
    let mut timeout = Duration::from_secs(10);
    if cfg!(debug_assertions) {
        if let Some(ms) = std::env::var("CC_MOSS_NEW_TIMEOUT_MS")
            .ok()
            .and_then(|value| value.parse::<u64>().ok())
        {
            timeout = Duration::from_millis(ms.max(1));
        }
    }
    let prefix = config
        .naming
        .host_prefix
        .then(naming::host_prefix)
        .flatten();
    let bin = super::launch::agent_bin(agent)?;
    let bypass = match agent {
        AgentKind::Claude => wants_bypass(&config, args.safe, &args.claude_args),
        AgentKind::Agy => wants_agy_bypass(&config, args.safe, &args.claude_args),
    };
    let mut occupied = occupied_names()?;

    if backend_kind == BackendKind::Rex {
        let rex_backend = RexBackend::with_timeout(config.multiplexer.rex_server.clone(), timeout);
        let mut rex_taken: HashSet<String> = rex_backend
            .list()
            .unwrap_or_default()
            .into_iter()
            .map(|s| s.name)
            .collect();
        let mut ordinal = 1usize;
        for _ in 0..32 {
            let (name, rex_name) = loop {
                let name = naming::fresh_name(&seed, ordinal);
                ordinal += 1;
                let rex_name = naming::session_name(prefix.as_deref(), &name);
                if !occupied.contains(&naming::sanitize(&name)) && !rex_taken.contains(&rex_name) {
                    break (name, rex_name);
                }
            };
            let mut argv = launch_env.clone();
            super::restart::push_slot_env(&mut argv, &slot_id, &session_id, Some(&name))?;
            if let Some(ref plan) = team_plan {
                push_team_env(&mut argv, plan);
            }
            argv.push(format!(
                "{}={}",
                moss_core::host::HOST_BACKEND_ENV,
                BackendKind::Rex.as_str()
            ));
            append_agent_args(
                &mut argv,
                agent,
                &bin,
                &name,
                &session_id,
                bypass,
                &config,
                &args,
            );
            moss_core::working_directory::recheck(&validated)?;
            let cwd_str = cwd.to_string_lossy();
            let words: Vec<&str> = argv.iter().map(String::as_str).collect();
            let spawned = match rex_backend.spawn(&SpawnSpec {
                name: &rex_name,
                cwd: &cwd_str,
                argv: &words,
            }) {
                Ok(spawned) => spawned,
                Err(error)
                    if error.downcast_ref::<NewSessionFailure>()
                        == Some(&NewSessionFailure::DuplicateName) =>
                {
                    occupied.insert(naming::sanitize(&name));
                    rex_taken.insert(rex_name);
                    continue;
                }
                Err(error)
                    if error.downcast_ref::<NewSessionFailure>()
                        == Some(&NewSessionFailure::Unconfirmed) =>
                {
                    if json_out {
                        println!(
                            "{}",
                            json!({
                                "schema": 1,
                                "result": "unconfirmed",
                                "agent": agent.as_str(),
                                "backend": BackendKind::Rex.as_str(),
                                "session_id": session_id,
                                "name": name,
                                "cwd": cwd,
                                "slot_id": null,
                                "tmux": null,
                                "host_handle": null,
                            })
                        );
                        return Ok(());
                    }
                    bail!("new session {session_id} ({name}) has an unconfirmed launch result; check that UUID before trying again");
                }
                Err(error) => return Err(error).context("start rex session"),
            };
            if let Some(ref plan) = team_plan {
                enroll_spawned_slot(&slot_id, plan);
            }
            if json_out {
                println!(
                    "{}",
                    json!({
                        "schema": 1,
                        "result": "starting",
                        "agent": agent.as_str(),
                        "backend": BackendKind::Rex.as_str(),
                        "session_id": session_id,
                        "name": name,
                        "cwd": cwd,
                        "slot_id": null,
                        "tmux": null,
                        "host_handle": spawned.handle,
                    })
                );
            } else {
                println!(
                    "{}",
                    tr!(
                        format!("Started {name} in rex session {rex_name}."),
                        format!("已启动 {name}（rex 会话 {rex_name}）。")
                    )
                );
            }
            if args.detach {
                return Ok(());
            }
            return super::attach::attach_handle(&spawned.handle);
        }
        bail!("could not reserve a new session name after 32 confirmed collisions; no existing session was opened");
    }

    let socket = Socket::from_config(config.tmux_socket().as_deref());
    let backend = TmuxBackend::with_timeout(socket.clone(), timeout);
    let mut tmux_taken: HashSet<String> = backend
        .list()
        .unwrap_or_default()
        .into_iter()
        .map(|s| s.name)
        .collect();
    let mut ordinal = 1usize;
    for _ in 0..32 {
        let (name, tmux_name) = loop {
            let name = naming::fresh_name(&seed, ordinal);
            ordinal += 1;
            let tmux_name = naming::session_name(prefix.as_deref(), &name);
            if !occupied.contains(&naming::sanitize(&name)) && !tmux_taken.contains(&tmux_name) {
                break (name, tmux_name);
            }
        };
        let mut argv = launch_env.clone();
        super::restart::push_slot_env(&mut argv, &slot_id, &session_id, Some(&name))?;
        if let Some(ref plan) = team_plan {
            push_team_env(&mut argv, plan);
        }
        append_agent_args(
            &mut argv,
            agent,
            &bin,
            &name,
            &session_id,
            bypass,
            &config,
            &args,
        );
        moss_core::working_directory::recheck(&validated)?;
        let cwd_str = cwd.to_string_lossy();
        moss_core::tmux::ensure_access(backend.tmux(), &cwd_str)?;
        let words: Vec<&str> = argv.iter().map(String::as_str).collect();
        moss_core::working_directory::recheck(&validated)?;
        let spawned = match backend.spawn(&SpawnSpec {
            name: &tmux_name,
            cwd: &cwd_str,
            argv: &words,
        }) {
            Ok(spawned) => spawned,
            Err(error)
                if error.downcast_ref::<NewSessionFailure>()
                    == Some(&NewSessionFailure::DuplicateName) =>
            {
                occupied.insert(naming::sanitize(&name));
                tmux_taken.insert(tmux_name);
                continue;
            }
            Err(error)
                if error.downcast_ref::<NewSessionFailure>()
                    == Some(&NewSessionFailure::Unconfirmed) =>
            {
                if json_out {
                    println!(
                        "{}",
                        json!({"schema":1,"result":"unconfirmed","agent":agent.as_str(),"session_id":session_id,"name":name,"cwd":cwd,"slot_id":null,"tmux":null})
                    );
                    return Ok(());
                }
                bail!("new session {session_id} ({name}) has an unconfirmed launch result; check that UUID before trying again");
            }
            Err(error) => return Err(error).context("start tmux session"),
        };
        let pane = Pane {
            pid: spawned.pid,
            session_id: spawned
                .handle
                .session_id
                .clone()
                .ok_or_else(|| anyhow::anyhow!("spawned tmux session missing session_id"))?,
            pane_id: spawned
                .handle
                .pane_id
                .clone()
                .ok_or_else(|| anyhow::anyhow!("spawned tmux session missing pane_id"))?,
            start_command: spawned.start_command,
        };
        if super::launch::exited_at_start(backend.tmux(), &pane) {
            bail!(super::launch::exited_message_for(
                agent, &name, &bin, &cwd_str
            ));
        }
        let _ = backend.tmux().set_display_name(&pane.session_id, &name);
        let _ = backend.tmux().mark_managed(&pane.session_id);
        if let Some(ref plan) = team_plan {
            enroll_spawned_slot(&slot_id, plan);
        }
        if json_out {
            println!(
                "{}",
                json!({"schema":1,"result":"starting","agent":agent.as_str(),"session_id":session_id,"name":name,"cwd":cwd,"slot_id":null,
                "tmux":{"session_id":pane.session_id,"pane_id":pane.pane_id,"socket":backend.tmux().socket_path()}})
            );
        } else {
            println!(
                "{}",
                tr!(
                    format!("Started {name} in tmux session {tmux_name}."),
                    format!("已启动 {name}（tmux 会话 {tmux_name}）。")
                )
            );
        }
        if args.detach {
            return Ok(());
        }
        if let Some(current) = std::env::var_os("TMUX") {
            if !backend.tmux().matches_client(&current.to_string_lossy()) {
                bail!("created session {session_id}, but the current terminal uses another tmux server; attach to the new session explicitly");
            }
        }
        return super::attach::attach_tmux(&socket, &pane.session_id);
    }
    bail!("could not reserve a new session name after 32 confirmed collisions; no existing session was opened")
}

const BYPASS_FLAG: &str = "--dangerously-skip-permissions";

#[allow(clippy::too_many_arguments)]
fn append_agent_args(
    argv: &mut Vec<String>,
    agent: AgentKind,
    bin: &str,
    name: &str,
    session_id: &str,
    bypass: bool,
    config: &Config,
    args: &NewArgs,
) {
    match agent {
        AgentKind::Claude => {
            argv.extend([
                bin.to_string(),
                format!("--name={name}"),
                "--session-id".into(),
                session_id.to_string(),
            ]);
            if bypass {
                argv.push(BYPASS_FLAG.into());
            }
            if args.safe {
                argv.extend(without_permissions(&config.claude.default_args));
            } else {
                argv.extend(config.claude.default_args.iter().cloned());
            }
            argv.extend(args.claude_args.iter().cloned());
        }
        AgentKind::Agy => {
            argv.push(bin.to_string());
            if bypass {
                argv.push(BYPASS_FLAG.into());
            }
            if args.safe {
                argv.extend(without_permissions(&config.agy.default_args));
            } else {
                argv.extend(config.agy.default_args.iter().cloned());
            }
            argv.extend(args.claude_args.iter().cloned());
        }
    }
}

fn wants_bypass(config: &Config, safe: bool, claude_args: &[String]) -> bool {
    !safe
        && config.claude.permission_mode == PermissionMode::Bypass
        && !sets_permissions(&config.claude.default_args)
        && !sets_permissions(claude_args)
        && super::setup::bypass_blocked_by().is_none()
}

fn wants_agy_bypass(config: &Config, safe: bool, extra_args: &[String]) -> bool {
    !safe
        && config.agy.permission_mode == PermissionMode::Bypass
        && !sets_permissions(&config.agy.default_args)
        && !sets_permissions(extra_args)
}

fn has_agy_resume_flag(args: &[String]) -> bool {
    args.iter().take_while(|a| a.as_str() != "--").any(|a| {
        let flag = a.split_once('=').map_or(a.as_str(), |(f, _)| f);
        matches!(flag, "--conversation" | "-r" | "--resume")
    })
}
