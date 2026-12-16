//! `cc-moss new`: a fresh named Claude Code session in its own tmux session.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{bail, Context as _, Result};
use moss_core::agent::AgentKind;
use moss_core::config::{Config, PermissionMode};
use moss_core::host::{
    BackendKind, HostBackend, HostCaptureOptions, HostHandle, SendTextMode, SendTextOptions,
    SpawnSpec, TmuxBackend,
};
use moss_core::host_rex::RexBackend;
use moss_core::launch_args::{sets_permissions, without_permissions};
use moss_core::registry::Registry;
use moss_core::slot::{now_ms, Slot, Status};
use moss_core::team::{
    sanitize_label, TeamMember, ENV_TEAM_LAUNCH_TOKEN, MAX_LABEL_CHARS, MOSS_ROOT_ID,
};
use moss_core::tmux::{NewSessionFailure, Pane, Socket};
use moss_core::{naming, proc, store_dir};
use serde::Serialize;

pub(crate) const MAX_PROMPT_BYTES: usize = 64 * 1024;
pub(crate) const DEFAULT_READY_TIMEOUT: Duration = Duration::from_secs(45);
const READY_POLL_INTERVAL: Duration = Duration::from_millis(200);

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
    pub bypass: bool,
    pub claude_args: Vec<String>,
}

#[derive(Debug, Default, Clone)]
pub(crate) struct NewReadyArgs {
    pub(crate) prompt: Option<String>,
    pub(crate) prompt_file: Option<PathBuf>,
    pub(crate) wait_ready: bool,
    pub(crate) ready_timeout: Option<String>,
    /// Pre-validated org placement override (used by `cc-moss team handoff`
    /// to preserve authorized cross-squad peers from the handed-off subordinate).
    pub(crate) team_plan_override: Option<TeamLaunchPlan>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TeamLaunchPlan {
    pub(crate) parent_id: String,
    pub(crate) role: Option<String>,
    pub(crate) group: Option<String>,
    pub(crate) peers: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct NewReceiptTmux {
    pub(crate) session_id: String,
    pub(crate) pane_id: String,
    pub(crate) socket: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct NewReceiptTeam {
    pub(crate) enrolled: bool,
    pub(crate) parent_slot_id: Option<String>,
    pub(crate) org_role: Option<String>,
    pub(crate) team_group: Option<String>,
    pub(crate) org_rev: i64,
    pub(crate) injected_rev: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct NewReceipt {
    pub(crate) schema: u32,
    pub(crate) result: &'static str,
    pub(crate) agent: String,
    pub(crate) backend: String,
    pub(crate) session_id: String,
    pub(crate) name: String,
    pub(crate) cwd: PathBuf,
    pub(crate) slot_id: Option<String>,
    pub(crate) id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) status: Option<String>,
    pub(crate) tmux: Option<NewReceiptTmux>,
    pub(crate) host_handle: Option<HostHandle>,
    pub(crate) prompt_delivered: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) team: Option<NewReceiptTeam>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) note: Option<String>,
}

impl NewReceipt {
    fn from_team_member(m: &TeamMember) -> Option<NewReceiptTeam> {
        m.enrolled.then(|| NewReceiptTeam {
            enrolled: m.enrolled,
            parent_slot_id: m.parent_slot_id.clone(),
            org_role: m.org_role.clone(),
            team_group: m.team_group.clone(),
            org_rev: m.org_rev,
            injected_rev: m.injected_rev,
        })
    }

    fn apply_registered_slot(&mut self, slot: &Slot, member: Option<&TeamMember>) {
        self.result = "ready";
        self.slot_id = Some(slot.slot_id.clone());
        self.id = Some(slot.slot_id.clone());
        self.session_id = slot.session_id.clone();
        self.status = Some(
            crate::reconcile::slot_effective_status(slot)
                .as_str()
                .to_string(),
        );
        self.team = member.and_then(Self::from_team_member);
    }
}

enum AttachTarget {
    Tmux {
        socket: Socket,
        session_id: String,
        tmux_name: String,
    },
    Rex {
        handle: HostHandle,
        rex_name: String,
    },
}

/// Validate `--prompt` or `--prompt-file` BEFORE spawning any session.
/// Rejects missing/unreadable/non-file/empty inputs, files > 64 KiB, and control
/// characters other than `\n` and `\t`.
pub(crate) fn load_and_validate_prompt(
    prompt: Option<&str>,
    prompt_file: Option<&Path>,
) -> Result<Option<String>> {
    if prompt.is_some() && prompt_file.is_some() {
        bail!(tr!(
            "`--prompt` and `--prompt-file` cannot be used together",
            "`--prompt` 和 `--prompt-file` 不能同时传入"
        ));
    }
    let raw = match (prompt, prompt_file) {
        (Some(inline), None) => {
            if inline.len() > MAX_PROMPT_BYTES {
                bail!(tr!(
                    format!(
                        "prompt is too large ({} bytes; max {} bytes)",
                        inline.len(),
                        MAX_PROMPT_BYTES
                    ),
                    format!(
                        "提示词内容过大（{} 字节，上限 {} 字节）",
                        inline.len(),
                        MAX_PROMPT_BYTES
                    )
                ));
            }
            inline.to_string()
        }
        (None, Some(path)) => {
            let meta = std::fs::metadata(path).with_context(|| {
                tr!(
                    format!("cannot read prompt file `{}`", path.display()),
                    format!("无法读取提示词文件 `{}`", path.display())
                )
            })?;
            if !meta.is_file() {
                bail!(tr!(
                    format!("prompt file `{}` is not a regular file", path.display()),
                    format!("提示词路径 `{}` 不是普通文件", path.display())
                ));
            }
            if meta.len() > MAX_PROMPT_BYTES as u64 {
                bail!(tr!(
                    format!(
                        "prompt file `{}` is too large ({} bytes; max {} bytes)",
                        path.display(),
                        meta.len(),
                        MAX_PROMPT_BYTES
                    ),
                    format!(
                        "提示词文件 `{}` 过大（{} 字节，上限 {} 字节）",
                        path.display(),
                        meta.len(),
                        MAX_PROMPT_BYTES
                    )
                ));
            }
            let content = std::fs::read_to_string(path).with_context(|| {
                tr!(
                    format!("cannot read UTF-8 prompt file `{}`", path.display()),
                    format!("无法以 UTF-8 读取提示词文件 `{}`", path.display())
                )
            })?;
            if content.len() > MAX_PROMPT_BYTES {
                bail!(tr!(
                    format!(
                        "prompt file `{}` is too large ({} bytes; max {} bytes)",
                        path.display(),
                        content.len(),
                        MAX_PROMPT_BYTES
                    ),
                    format!(
                        "提示词文件 `{}` 过大（{} 字节，上限 {} 字节）",
                        path.display(),
                        content.len(),
                        MAX_PROMPT_BYTES
                    )
                ));
            }
            content
        }
        (None, None) => return Ok(None),
        (Some(_), Some(_)) => unreachable!(),
    };
    let validated = super::send::validate_text(&raw)?;
    Ok(Some(validated.to_string()))
}

pub(crate) fn parse_ready_timeout(raw: Option<&str>) -> Result<Duration> {
    match raw {
        Some(value) => super::wait::parse_duration(value),
        None => Ok(DEFAULT_READY_TIMEOUT),
    }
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
    let caller_slot = detect_caller_slot(&slots);
    resolve_team_launch_plan_for_caller(config, args, cwd, &slots, &members, caller_slot, &|s| {
        crate::reconcile::slot_effective_status(s) != Status::Closed
    })
}

fn resolve_team_launch_plan_for_caller(
    config: &Config,
    args: &NewArgs,
    cwd: &std::path::Path,
    slots: &[Slot],
    members: &[moss_core::team::TeamMember],
    caller_slot: Option<&Slot>,
    is_active: &dyn Fn(&Slot) -> bool,
) -> Result<Option<TeamLaunchPlan>> {
    if !config.is_moss_kube_enabled() {
        return Ok(None);
    }
    let member_map: std::collections::HashMap<&str, &moss_core::team::TeamMember> =
        members.iter().map(|m| (m.slot_id.as_str(), m)).collect();
    let caller_slot = caller_slot.filter(|s| !s.is_moss());
    let caller_member = caller_slot.and_then(|s| member_map.get(s.slot_id.as_str()).copied());

    let explicit_group = args
        .group
        .as_deref()
        .and_then(|g| sanitize_label(g, MAX_LABEL_CHARS));
    let cwd_group = super::team::default_group_from_cwd(&cwd.to_string_lossy())
        .and_then(|g| sanitize_label(&g, MAX_LABEL_CHARS));

    let (parent_id, inherited_group) = match args.parent.as_deref() {
        Some(raw) => {
            let resolved = super::team::resolve_parent_id(slots, raw)?;
            if resolved != MOSS_ROOT_ID {
                let parent_slot = slots
                    .iter()
                    .find(|s| s.slot_id == resolved)
                    .ok_or_else(|| anyhow::anyhow!("parent session `{raw}` not found"))?;
                if parent_slot.is_archived() || !is_active(parent_slot) {
                    bail!(
                        "parent session `{raw}` is closed or archived and cannot act as a superior"
                    );
                }
                let parent_enrolled = member_map
                    .get(resolved.as_str())
                    .is_some_and(|m| m.enrolled);
                if !parent_enrolled {
                    bail!(
                        "parent session `{raw}` is not enrolled in moss-team; enroll it first or pass `--parent moss`"
                    );
                }
                if let Some(caller) = caller_slot {
                    if resolved != caller.slot_id {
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
                let caller_cwd_group = super::team::default_group_from_cwd(&caller.cwd)
                    .and_then(|g| sanitize_label(&g, MAX_LABEL_CHARS));
                let eff_caller_group = cm.team_group.as_deref().or(caller_cwd_group.as_deref());
                if cm.enrolled
                    && same_workspace_or_group(
                        &caller.cwd,
                        cwd,
                        eff_caller_group,
                        explicit_group.as_deref().or(cwd_group.as_deref()),
                    )
                {
                    (
                        caller.slot_id.clone(),
                        cm.team_group.clone().or(caller_cwd_group),
                    )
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
    if !args.peers.is_empty() {
        if let Some(caller) = caller_slot {
            if !caller_member.is_some_and(|m| m.enrolled) {
                bail!(
                    "pyramid org policy: unenrolled session `{}` cannot declare --peer links",
                    caller.name.as_deref().unwrap_or(&caller.slot_id)
                );
            }
        }
    }
    for raw_peer in &args.peers {
        let peer_slot = super::team::resolve_slot_by_ref(slots, raw_peer)?;
        if peer_slot.is_moss() {
            bail!("cannot link moss-kube as a lateral peer");
        }
        if peer_slot.is_archived() || !is_active(peer_slot) {
            bail!("peer session `{raw_peer}` is closed or archived");
        }
        if !member_map
            .get(peer_slot.slot_id.as_str())
            .is_some_and(|m| m.enrolled)
        {
            bail!("peer session `{raw_peer}` is not enrolled in moss-team; enroll it first");
        }
        if let Some(caller) = caller_slot {
            let in_subtree = peer_slot.slot_id == caller.slot_id
                || is_descendant_in_map(&member_map, &caller.slot_id, &peer_slot.slot_id);
            if !in_subtree {
                bail!(
                    "pyramid org policy: session `{}` can only link --peer targets inside its own subtree (not `{raw_peer}`)",
                    caller.name.as_deref().unwrap_or(&caller.slot_id)
                );
            }
        }
        if !peers.contains(&peer_slot.slot_id) {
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
        let c_canon =
            std::fs::canonicalize(caller_path).unwrap_or_else(|_| caller_path.to_path_buf());
        let t_canon =
            std::fs::canonicalize(target_cwd).unwrap_or_else(|_| target_cwd.to_path_buf());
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

fn detect_caller_slot(slots: &[Slot]) -> Option<&Slot> {
    let probe = super::whoami::probe_current_process();
    super::whoami::resolve_self(slots, &probe, proc::is_alive)
        .map(|(slot, _)| slot)
        .filter(|slot| !slot.is_moss())
}

/// RAII guard for a one-time `team_launch_intents` token: deletes the unused
/// intent if launching the session fails before completion.
struct LaunchIntentGuard(Option<String>);

impl LaunchIntentGuard {
    fn reserve(agent: AgentKind, slot_id: &str, plan: Option<&TeamLaunchPlan>) -> Self {
        let Some(plan) = plan else {
            return Self(None);
        };
        let Ok(registry) = Registry::open(&store_dir::registry_path()) else {
            return Self(None);
        };
        if registry.read_only() {
            return Self(None);
        }
        // Only Claude adopts the pre-assigned `SlotHint` (`--session-id`); AGY
        // mints its own conversation UUID, so bind `expected_slot_id` only for Claude.
        let expected_slot_id = (agent == AgentKind::Claude).then_some(slot_id);
        let token = registry
            .team_create_launch_intent(
                expected_slot_id,
                &plan.parent_id,
                plan.role.as_deref(),
                plan.group.as_deref(),
                &plan.peers,
                now_ms(),
            )
            .ok();
        Self(token)
    }

    fn token(&self) -> Option<&str> {
        self.0.as_deref()
    }

    fn disarm(&mut self) {
        self.0 = None;
    }
}

impl Drop for LaunchIntentGuard {
    fn drop(&mut self) {
        if let Some(tok) = self.0.take() {
            if let Ok(registry) = Registry::open(&store_dir::registry_path()) {
                let _ = registry.team_delete_launch_intent(&tok);
            }
        }
    }
}

fn push_team_launch_env(argv: &mut Vec<String>, token: Option<&str>) {
    match token {
        Some(tok) => argv.push(format!("{ENV_TEAM_LAUNCH_TOKEN}={tok}")),
        None => argv.push(format!("{ENV_TEAM_LAUNCH_TOKEN}=")),
    }
}

pub fn run(args: NewArgs) -> Result<()> {
    run_cli(args, NewReadyArgs::default(), false)
}

#[allow(dead_code)]
pub fn run_json(args: NewArgs) -> Result<()> {
    run_cli(args, NewReadyArgs::default(), true)
}

/// CLI entrypoint for `cc-moss new` supporting `--prompt`, `--prompt-file`,
/// `--wait-ready`, and `--ready-timeout`.
pub(crate) fn run_cli(mut args: NewArgs, ready: NewReadyArgs, json_out: bool) -> Result<()> {
    let has_prompt = ready.prompt.is_some() || ready.prompt_file.is_some();
    if json_out && has_prompt {
        // `--prompt` / `--prompt-file` + `--json` implies `--detach`.
        args.detach = true;
    }
    if json_out && !args.detach {
        bail!("new --json requires --detach");
    }
    let detach = args.detach;
    let (receipt, target) = spawn_session_inner(args, ready, json_out)?;
    if json_out {
        println!("{}", serde_json::to_string(&receipt)?);
        return Ok(());
    }
    match target {
        Some(AttachTarget::Rex { handle, rex_name }) => {
            print_human_started(&receipt, "rex", &rex_name);
            if detach {
                return Ok(());
            }
            super::attach::attach_handle(&handle)
        }
        Some(AttachTarget::Tmux {
            socket,
            session_id,
            tmux_name,
        }) => {
            print_human_started(&receipt, "tmux", &tmux_name);
            if detach {
                return Ok(());
            }
            if let Some(current) = std::env::var_os("TMUX") {
                let backend = TmuxBackend::with_socket(socket.clone());
                if !backend.tmux().matches_client(&current.to_string_lossy()) {
                    bail!(
                        "created session {}, but the current terminal uses another tmux server; attach to the new session explicitly",
                        receipt.session_id
                    );
                }
            }
            super::attach::attach_tmux(&socket, &session_id)
        }
        None => Ok(()),
    }
}

fn print_human_started(receipt: &NewReceipt, kind: &str, host_name: &str) {
    let mut details = Vec::new();
    if let Some(slot_id) = receipt.slot_id.as_deref() {
        details.push(format!("slot {slot_id}"));
    }
    if receipt.prompt_delivered {
        details.push(tr!("prompt delivered", "已投递初始提示词").to_string());
    }
    if details.is_empty() {
        println!(
            "{}",
            tr!(
                format!("Started {} in {kind} session {host_name}.", receipt.name),
                format!("已启动 {}（{kind} 会话 {host_name}）。", receipt.name)
            )
        );
    } else {
        let joined = details.join(" · ");
        println!(
            "{}",
            tr!(
                format!(
                    "Started {} in {kind} session {host_name} ({joined}).",
                    receipt.name
                ),
                format!(
                    "已启动 {}（{kind} 会话 {host_name} · {joined}）。",
                    receipt.name
                )
            )
        );
    }
    if let Some(note) = receipt.note.as_deref() {
        eprintln!("{note}");
    }
}

/// Reusable detached session spawner shared by `cc-moss new` and `cc-moss team handoff`.
pub(crate) fn spawn_session(mut args: NewArgs, ready: NewReadyArgs) -> Result<NewReceipt> {
    args.detach = true;
    let (receipt, _) = spawn_session_inner(args, ready, false)?;
    Ok(receipt)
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

fn find_registered_slot(
    slots: &[Slot],
    expected_slot_id: &str,
    expected_session_id: &str,
    handle: &HostHandle,
) -> Option<Slot> {
    let is_live_candidate = |s: &Slot| !s.is_archived() && s.status != Status::Closed;
    if let Some(s) = slots
        .iter()
        .find(|s| s.slot_id == expected_slot_id && is_live_candidate(s))
    {
        return Some(s.clone());
    }
    if let Some(s) = slots
        .iter()
        .find(|s| s.session_id == expected_session_id && is_live_candidate(s))
    {
        return Some(s.clone());
    }
    match handle.backend {
        BackendKind::Tmux => {
            let pane_id = handle.pane_id.as_deref()?;
            slots
                .iter()
                .find(|s| {
                    is_live_candidate(s)
                        && s.tmux.as_ref().is_some_and(|t| {
                            t.pane_id == pane_id
                                && (handle.session_id.is_none()
                                    || t.session_id == handle.session_id)
                        })
                })
                .cloned()
        }
        BackendKind::Rex => {
            let pane_id = handle.pane_id.as_deref()?;
            slots
                .iter()
                .find(|s| {
                    is_live_candidate(s)
                        && s.resolved_host_handle().is_some_and(|h| {
                            h.backend == BackendKind::Rex
                                && h.pane_id.as_deref() == Some(pane_id)
                                && (handle.session_id.is_none()
                                    || h.session_id == handle.session_id)
                        })
                })
                .cloned()
        }
    }
}

fn lookup_slot_and_team(
    expected_slot_id: &str,
    expected_session_id: &str,
    handle: &HostHandle,
) -> Option<(Slot, Option<TeamMember>)> {
    let db_path = store_dir::registry_path();
    if !db_path.exists() {
        return None;
    }
    let registry = Registry::open_read_only(&db_path).ok()?;
    let slots = registry.slots().ok()?;
    let slot = find_registered_slot(&slots, expected_slot_id, expected_session_id, handle)?;
    let member = registry.team_member(&slot.slot_id).ok().flatten();
    Some((slot, member))
}

#[allow(clippy::too_many_arguments)]
fn wait_ready_and_deliver<B: HostBackend>(
    backend: &B,
    handle: &HostHandle,
    is_dead: &dyn Fn() -> bool,
    agent: AgentKind,
    bin: &str,
    cwd_str: &str,
    expected_slot_id: &str,
    expected_session_id: &str,
    initial_prompt: Option<&str>,
    ready_timeout: Duration,
    receipt: &mut NewReceipt,
) -> Result<()> {
    let deadline = Instant::now() + ready_timeout;
    let capture_opts = HostCaptureOptions {
        escape_sequences: true,
        tail_lines: None,
    };

    if let Some(prompt_text) = initial_prompt {
        // Phase 1: wait until the TUI input box is drawn and empty.
        loop {
            if is_dead() {
                bail!(super::launch::exited_message_for(
                    agent,
                    &receipt.name,
                    bin,
                    cwd_str
                ));
            }
            if let Ok(screen) = backend.capture(handle, capture_opts) {
                if moss_core::moss::reply::trust_question(&screen) {
                    bail!(tr!(
                        format!(
                            "`{}` is blocked on a folder-trust prompt; attach with `cc-moss attach {}` to answer it",
                            receipt.name, receipt.name
                        ),
                        format!(
                            "`{}` 停在目录信任确认弹窗上；请先执行 `cc-moss attach {}` 确认后再继续",
                            receipt.name, receipt.name
                        )
                    ));
                }
                if moss_core::moss::inbox::input_empty(&screen) {
                    break;
                }
            }
            let now = Instant::now();
            if now >= deadline {
                bail!(tr!(
                    format!(
                        "timed out after {}s waiting for `{}` TUI to become ready before delivering prompt",
                        ready_timeout.as_secs(),
                        receipt.name
                    ),
                    format!(
                        "等待 `{}` TUI 就绪超时（{} 秒），未能投递初始提示词",
                        receipt.name,
                        ready_timeout.as_secs()
                    )
                ));
            }
            std::thread::sleep(READY_POLL_INTERVAL.min(deadline.saturating_duration_since(now)));
        }

        // Phase 2: deliver initial prompt via bracketed paste + Enter.
        let state_dir = store_dir::state_dir();
        let _ = std::fs::create_dir_all(&state_dir);
        let buffer = format!("cc-moss-new-{}", std::process::id());
        let opts = SendTextOptions {
            mode: SendTextMode::BracketedPaste,
            scratch_dir: Some(&state_dir),
            buffer_name: Some(&buffer),
        };
        backend
            .send_text(handle, prompt_text, &opts)
            .context("deliver initial prompt to new session")?;
        let settle_ms = match agent {
            AgentKind::Agy => 150,
            AgentKind::Claude => 80,
        };
        std::thread::sleep(Duration::from_millis(settle_ms));
        backend
            .send_key(handle, "Enter")
            .context("submit initial prompt to new session")?;
        receipt.prompt_delivered = true;

        // Phase 3: wait for `registry.db` to register the slot (resolves AGY's real
        // conversation UUID + slot_id on first prompt and fetches team_members row).
        loop {
            if let Some((slot, member)) =
                lookup_slot_and_team(expected_slot_id, expected_session_id, handle)
            {
                receipt.apply_registered_slot(&slot, member.as_ref());
                return Ok(());
            }
            if is_dead() {
                bail!(super::launch::exited_message_for(
                    agent,
                    &receipt.name,
                    bin,
                    cwd_str
                ));
            }
            let now = Instant::now();
            if now >= deadline {
                receipt.result = "ready";
                receipt.note = Some(
                    tr!(
                        "Initial prompt delivered to ready TUI, but no slot registered in registry.db before --ready-timeout (check hooks with `cc-moss doctor`).",
                        "初始提示词已投递到就绪的 TUI，但在超时前未在 registry.db 见到注册记录（可运行 `cc-moss doctor` 检查钩子）。"
                    )
                    .to_string(),
                );
                return Ok(());
            }
            std::thread::sleep(READY_POLL_INTERVAL.min(deadline.saturating_duration_since(now)));
        }
    }

    // `--wait-ready` without an initial prompt.
    let mut saw_tui_ready = false;
    loop {
        if is_dead() {
            bail!(super::launch::exited_message_for(
                agent,
                &receipt.name,
                bin,
                cwd_str
            ));
        }
        if let Some((slot, member)) =
            lookup_slot_and_team(expected_slot_id, expected_session_id, handle)
        {
            receipt.apply_registered_slot(&slot, member.as_ref());
            return Ok(());
        }
        if let Ok(screen) = backend.capture(handle, capture_opts) {
            if moss_core::moss::reply::trust_question(&screen) {
                bail!(tr!(
                    format!(
                        "`{}` is blocked on a folder-trust prompt; attach with `cc-moss attach {}` to answer it",
                        receipt.name, receipt.name
                    ),
                    format!(
                        "`{}` 停在目录信任确认弹窗上；请先执行 `cc-moss attach {}` 确认后再继续",
                        receipt.name, receipt.name
                    )
                ));
            }
            if moss_core::moss::inbox::input_empty(&screen) {
                saw_tui_ready = true;
                if agent == AgentKind::Agy {
                    receipt.result = "ready";
                    receipt.note = Some(
                        tr!(
                            "Antigravity TUI is ready; AGY registers its slot_id on the first prompt (pass --prompt or --prompt-file for immediate registration).",
                            "Antigravity TUI 已就绪；AGY 会在首条提示词触发时才注册 slot_id（传入 --prompt 或 --prompt-file 可立即完成注册）。"
                        )
                        .to_string(),
                    );
                    return Ok(());
                }
            }
        }
        let now = Instant::now();
        if now >= deadline {
            if saw_tui_ready {
                receipt.result = "ready";
                receipt.note = Some(
                    tr!(
                        "TUI is ready, but no slot registered in registry.db before --ready-timeout (check hooks with `cc-moss doctor`).",
                        "TUI 已就绪，但在超时前未在 registry.db 见到注册记录（可运行 `cc-moss doctor` 检查钩子）。"
                    )
                    .to_string(),
                );
                return Ok(());
            }
            bail!(tr!(
                format!(
                    "timed out after {}s waiting for `{}` to become ready",
                    ready_timeout.as_secs(),
                    receipt.name
                ),
                format!(
                    "等待 `{}` 就绪超时（{} 秒）",
                    receipt.name,
                    ready_timeout.as_secs()
                )
            ));
        }
        std::thread::sleep(READY_POLL_INTERVAL.min(deadline.saturating_duration_since(now)));
    }
}

fn spawn_session_inner(
    args: NewArgs,
    ready: NewReadyArgs,
    allow_unconfirmed_receipt: bool,
) -> Result<(NewReceipt, Option<AttachTarget>)> {
    // Pre-validate prompt & ready_timeout BEFORE touching config/tmux/registry.
    let initial_prompt =
        load_and_validate_prompt(ready.prompt.as_deref(), ready.prompt_file.as_deref())?;
    let ready_timeout = parse_ready_timeout(ready.ready_timeout.as_deref())?;
    let wants_wait = ready.wait_ready || initial_prompt.is_some();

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
    let team_plan = if let Some(override_plan) = ready.team_plan_override {
        config.is_moss_kube_enabled().then_some(override_plan)
    } else {
        resolve_team_launch_plan(&config, &args, &cwd)?
    };
    let launch_env = match agent {
        AgentKind::Claude => {
            let launch_source =
                moss_core::provider::LaunchSource::capture(std::env::var_os("CLAUDE_CONFIG_DIR"));
            let mut env = launch_source.env_argv().map_err(anyhow::Error::msg)?;
            if config.runtime.disable_claude_autoupdater {
                env.push("DISABLE_AUTOUPDATER=1".to_string());
            }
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
            if config.runtime.disable_agy_autoupdater {
                env.push("AGY_CLI_DISABLE_AUTO_UPDATE=true".to_string());
            }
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
        AgentKind::Claude => wants_bypass(&config, args.safe, args.bypass, &args.claude_args),
        AgentKind::Agy => wants_agy_bypass(&config, args.safe, args.bypass, &args.claude_args),
    };
    let mut occupied = occupied_names()?;
    let mut launch_intent = LaunchIntentGuard::reserve(agent, &slot_id, team_plan.as_ref());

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
            push_team_launch_env(&mut argv, launch_intent.token());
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
                    if allow_unconfirmed_receipt {
                        return Ok((
                            NewReceipt {
                                schema: 1,
                                result: "unconfirmed",
                                agent: agent.as_str().to_string(),
                                backend: BackendKind::Rex.as_str().to_string(),
                                session_id,
                                name,
                                cwd,
                                slot_id: None,
                                id: None,
                                status: None,
                                tmux: None,
                                host_handle: None,
                                prompt_delivered: false,
                                team: None,
                                note: None,
                            },
                            None,
                        ));
                    }
                    bail!("new session {session_id} ({name}) has an unconfirmed launch result; check that UUID before trying again");
                }
                Err(error) => return Err(error).context("start rex session"),
            };
            launch_intent.disarm();
            let mut receipt = NewReceipt {
                schema: 1,
                result: "starting",
                agent: agent.as_str().to_string(),
                backend: BackendKind::Rex.as_str().to_string(),
                session_id: session_id.clone(),
                name,
                cwd: cwd.clone(),
                slot_id: None,
                id: None,
                status: None,
                tmux: None,
                host_handle: Some(spawned.handle.clone()),
                prompt_delivered: false,
                team: None,
                note: None,
            };
            if wants_wait {
                let spawned_pid = spawned.pid;
                let rex_sid = spawned.handle.session_id.clone();
                let is_dead = || {
                    if spawned_pid > 1 && !proc::is_alive(spawned_pid, None) {
                        return true;
                    }
                    if let (Some(sid), Ok(list)) = (rex_sid.as_deref(), rex_backend.list()) {
                        return !list
                            .iter()
                            .any(|s| s.handle.session_id.as_deref() == Some(sid));
                    }
                    false
                };
                wait_ready_and_deliver(
                    &rex_backend,
                    &spawned.handle,
                    &is_dead,
                    agent,
                    &bin,
                    &cwd_str,
                    &slot_id,
                    &session_id,
                    initial_prompt.as_deref(),
                    ready_timeout,
                    &mut receipt,
                )?;
            }
            return Ok((
                receipt,
                Some(AttachTarget::Rex {
                    handle: spawned.handle,
                    rex_name,
                }),
            ));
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
        push_team_launch_env(&mut argv, launch_intent.token());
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
                if allow_unconfirmed_receipt {
                    return Ok((
                        NewReceipt {
                            schema: 1,
                            result: "unconfirmed",
                            agent: agent.as_str().to_string(),
                            backend: BackendKind::Tmux.as_str().to_string(),
                            session_id,
                            name,
                            cwd,
                            slot_id: None,
                            id: None,
                            status: None,
                            tmux: None,
                            host_handle: None,
                            prompt_delivered: false,
                            team: None,
                            note: None,
                        },
                        None,
                    ));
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
        launch_intent.disarm();
        let socket_path = backend.tmux().socket_path();
        let mut receipt = NewReceipt {
            schema: 1,
            result: "starting",
            agent: agent.as_str().to_string(),
            backend: BackendKind::Tmux.as_str().to_string(),
            session_id: session_id.clone(),
            name,
            cwd: cwd.clone(),
            slot_id: None,
            id: None,
            status: None,
            tmux: Some(NewReceiptTmux {
                session_id: pane.session_id.clone(),
                pane_id: pane.pane_id.clone(),
                socket: socket_path,
            }),
            host_handle: Some(spawned.handle.clone()),
            prompt_delivered: false,
            team: None,
            note: None,
        };
        if wants_wait {
            let is_dead = || backend.tmux().pane_dead_or_gone(&pane.pane_id);
            wait_ready_and_deliver(
                &backend,
                &spawned.handle,
                &is_dead,
                agent,
                &bin,
                &cwd_str,
                &slot_id,
                &session_id,
                initial_prompt.as_deref(),
                ready_timeout,
                &mut receipt,
            )?;
        }
        return Ok((
            receipt,
            Some(AttachTarget::Tmux {
                socket,
                session_id: pane.session_id,
                tmux_name,
            }),
        ));
    }
    bail!("could not reserve a new session name after 32 confirmed collisions; no existing session was opened")
}

const BYPASS_FLAG: &str = "--dangerously-skip-permissions";

#[allow(clippy::too_many_arguments)]
fn has_effort_flag(args: &[String]) -> bool {
    args.iter()
        .any(|a| a == "--effort" || a.starts_with("--effort="))
}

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
    let default_effort = config.sessions.resolved_default_effort();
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
            if let Some(effort) = default_effort {
                if !has_effort_flag(&config.claude.default_args)
                    && !has_effort_flag(&args.claude_args)
                {
                    argv.push("--effort".into());
                    argv.push(effort.to_string());
                }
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
            if let Some(effort) = default_effort {
                if !has_effort_flag(&config.agy.default_args) && !has_effort_flag(&args.claude_args)
                {
                    argv.push("--effort".into());
                    argv.push(effort.to_string());
                }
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

fn wants_bypass(config: &Config, safe: bool, bypass: bool, claude_args: &[String]) -> bool {
    !safe
        && (bypass || config.claude.permission_mode == PermissionMode::Bypass)
        && !sets_permissions(&config.claude.default_args)
        && !sets_permissions(claude_args)
        && super::setup::bypass_blocked_by().is_none()
}

fn wants_agy_bypass(config: &Config, safe: bool, bypass: bool, extra_args: &[String]) -> bool {
    !safe
        && (bypass || config.agy.permission_mode == PermissionMode::Bypass)
        && !sets_permissions(&config.agy.default_args)
        && !sets_permissions(extra_args)
}

fn has_agy_resume_flag(args: &[String]) -> bool {
    args.iter().take_while(|a| a.as_str() != "--").any(|a| {
        let flag = a.split_once('=').map_or(a.as_str(), |(f, _)| f);
        matches!(flag, "--conversation" | "-r" | "--resume")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use moss_core::config::MossMode;
    use moss_core::team::TeamMember;

    fn test_slot(id: &str, name: &str, cwd: &str, status: Status) -> Slot {
        Slot {
            slot_id: id.into(),
            agent: "claude".into(),
            session_id: format!("sess-{id}"),
            session_ids: vec![format!("sess-{id}")],
            name: Some(name.into()),
            cwd: cwd.into(),
            pid: None,
            pid_start: None,
            tmux: None,
            status,
            end_reason: None,
            notes: Default::default(),
            launch_args: vec![],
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
            backend: BackendKind::Tmux,
            host_handle: None,
            context_usage: None,
            stop_notify_muted: false,
        }
    }

    fn test_member(slot_id: &str, parent: &str, group: Option<&str>, enrolled: bool) -> TeamMember {
        TeamMember {
            slot_id: slot_id.into(),
            parent_slot_id: Some(parent.into()),
            org_role: Some("member".into()),
            team_group: group.map(String::from),
            enrolled,
            org_rev: 1,
            injected_rev: 0,
            updated_at_ms: 1000,
        }
    }

    fn base_args() -> NewArgs {
        NewArgs {
            name: None,
            dir: None,
            agent: None,
            backend: None,
            parent: None,
            role: Some("worker".into()),
            group: None,
            peers: vec![],
            detach: true,
            yes: false,
            safe: false,
            bypass: false,
            claude_args: vec![],
        }
    }

    #[test]
    fn resolve_team_launch_plan_handles_workspace_worktree_fallback_and_peer_boundaries() {
        let mut cfg = Config::default();
        cfg.moss.enabled = true;
        cfg.moss.mode = MossMode::Host;

        let leader = test_slot(
            "01LEAD00000000000000000000",
            "alpha-lead",
            "/tmp/repos/acme/.worktrees/wt-1",
            Status::Running,
        );
        let sub = test_slot(
            "01SUB000000000000000000000",
            "alpha-sub",
            "/tmp/repos/acme/.worktrees/wt-2",
            Status::Running,
        );
        let outsider = test_slot(
            "01OUT000000000000000000000",
            "beta-lead",
            "/tmp/repos/beta",
            Status::Running,
        );
        let orphan = test_slot(
            "01ORPH00000000000000000000",
            "stray",
            "/tmp/repos/acme",
            Status::Running,
        );
        let closed = test_slot(
            "01CLSD00000000000000000000",
            "old-sub",
            "/tmp/repos/acme",
            Status::Closed,
        );
        let slots = vec![
            leader.clone(),
            sub.clone(),
            outsider.clone(),
            orphan.clone(),
            closed.clone(),
        ];
        // Note: leader has `team_group = None` so sibling worktree matching MUST fall back
        // to `default_group_from_cwd(&leader.cwd)` -> `"acme"`.
        let members = vec![
            test_member(&leader.slot_id, MOSS_ROOT_ID, None, true),
            test_member(&sub.slot_id, &leader.slot_id, Some("acme"), true),
            test_member(&outsider.slot_id, MOSS_ROOT_ID, Some("beta"), true),
            test_member(&closed.slot_id, &leader.slot_id, Some("acme"), true),
        ];
        let active = |s: &Slot| s.status != Status::Closed;

        // 1. Sibling worktree of the same repo auto-attaches under caller even when caller's team_group is None.
        let plan_same = resolve_team_launch_plan_for_caller(
            &cfg,
            &base_args(),
            std::path::Path::new("/tmp/repos/acme/.worktrees/wt-3"),
            &slots,
            &members,
            Some(&leader),
            &active,
        )
        .unwrap()
        .unwrap();
        assert_eq!(plan_same.parent_id, leader.slot_id);
        assert_eq!(plan_same.group.as_deref(), Some("acme"));

        // 2. Cross-workspace launch defaults to moss-kube.
        let plan_cross = resolve_team_launch_plan_for_caller(
            &cfg,
            &base_args(),
            std::path::Path::new("/tmp/repos/other-proj"),
            &slots,
            &members,
            Some(&leader),
            &active,
        )
        .unwrap()
        .unwrap();
        assert_eq!(plan_cross.parent_id, MOSS_ROOT_ID);

        // 3. Subtree peer allowed; outside-subtree, unenrolled, and closed peers rejected for non-Owner.
        let mut args_ok_peer = base_args();
        args_ok_peer.peers = vec!["alpha-sub".into()];
        let plan_peer = resolve_team_launch_plan_for_caller(
            &cfg,
            &args_ok_peer,
            std::path::Path::new("/tmp/repos/acme/.worktrees/wt-4"),
            &slots,
            &members,
            Some(&leader),
            &active,
        )
        .unwrap()
        .unwrap();
        assert_eq!(plan_peer.peers, vec![sub.slot_id.clone()]);

        for bad_peer in ["beta-lead", "stray", "old-sub"] {
            let mut args_bad = base_args();
            args_bad.peers = vec![bad_peer.into()];
            assert!(
                resolve_team_launch_plan_for_caller(
                    &cfg,
                    &args_bad,
                    std::path::Path::new("/tmp/repos/acme"),
                    &slots,
                    &members,
                    Some(&leader),
                    &active,
                )
                .is_err(),
                "non-Owner --peer {bad_peer} must be rejected"
            );
        }

        // 4. Unenrolled caller cannot declare --peers at all.
        let mut args_orphan = base_args();
        args_orphan.peers = vec!["alpha-sub".into()];
        assert!(resolve_team_launch_plan_for_caller(
            &cfg,
            &args_orphan,
            std::path::Path::new("/tmp/repos/acme"),
            &slots,
            &members,
            Some(&orphan),
            &active,
        )
        .is_err());

        // 5. Launch intent for AGY leaves expected_slot_id = None (no phantom team_members row).
        let dir = tempfile::tempdir().unwrap();
        let reg = Registry::open(&dir.path().join("registry.db")).unwrap();
        let tok = reg
            .team_create_launch_intent(
                None,
                MOSS_ROOT_ID,
                Some("worker"),
                Some("acme"),
                &[],
                now_ms(),
            )
            .unwrap();
        assert!(
            reg.team_members().unwrap().is_empty(),
            "creating AGY launch intent must not create phantom team_members rows"
        );
        let consumed = reg
            .team_consume_launch_intent(&tok, "01AGYACTUALSLOT00000000000", now_ms())
            .unwrap()
            .unwrap();
        assert_eq!(consumed.expected_slot_id, None);
        assert_eq!(consumed.org_role.as_deref(), Some("worker"));
    }

    #[test]
    fn prompt_and_prompt_file_validation_rejects_bad_inputs_before_spawn() {
        let dir = tempfile::tempdir().unwrap();

        // None -> Ok(None)
        assert_eq!(load_and_validate_prompt(None, None).unwrap(), None);

        // Valid inline prompt (newlines & tabs allowed; trailing newline stripped).
        assert_eq!(
            load_and_validate_prompt(Some("line 1\n\tline 2\n"), None).unwrap(),
            Some("line 1\n\tline 2".into())
        );

        // Empty / whitespace-only rejected.
        assert!(load_and_validate_prompt(Some(""), None).is_err());
        assert!(load_and_validate_prompt(Some("   \n\t "), None).is_err());

        // Control chars (Ctrl-C, ESC, NUL) rejected.
        assert!(load_and_validate_prompt(Some("hello\x03world"), None).is_err());
        assert!(load_and_validate_prompt(Some("hello\x1b[31mred"), None).is_err());
        assert!(load_and_validate_prompt(Some("hello\0world"), None).is_err());

        // Oversized inline prompt (> 64 KiB) rejected.
        let huge = "a".repeat(MAX_PROMPT_BYTES + 1);
        assert!(load_and_validate_prompt(Some(&huge), None).is_err());

        // Both inline & file rejected.
        let ok_file = dir.path().join("brief.md");
        std::fs::write(&ok_file, "# Brief\nImplement feature X.\n").unwrap();
        assert!(load_and_validate_prompt(Some("inline"), Some(&ok_file)).is_err());

        // Valid prompt file.
        assert_eq!(
            load_and_validate_prompt(None, Some(&ok_file)).unwrap(),
            Some("# Brief\nImplement feature X.".into())
        );

        // Missing file rejected.
        assert!(load_and_validate_prompt(None, Some(&dir.path().join("nope.md"))).is_err());

        // Directory rejected.
        assert!(load_and_validate_prompt(None, Some(dir.path())).is_err());

        // Empty file rejected.
        let empty_file = dir.path().join("empty.md");
        std::fs::write(&empty_file, "   \n").unwrap();
        assert!(load_and_validate_prompt(None, Some(&empty_file)).is_err());

        // Oversized file (> 64 KiB) rejected.
        let big_file = dir.path().join("big.md");
        std::fs::write(&big_file, "x".repeat(MAX_PROMPT_BYTES + 1)).unwrap();
        assert!(load_and_validate_prompt(None, Some(&big_file)).is_err());

        // Control char in file rejected.
        let ctrl_file = dir.path().join("ctrl.md");
        std::fs::write(&ctrl_file, "run\x07now").unwrap();
        assert!(load_and_validate_prompt(None, Some(&ctrl_file)).is_err());
    }

    #[test]
    fn ready_timeout_parsing_defaults_and_rejects_invalid() {
        assert_eq!(parse_ready_timeout(None).unwrap(), DEFAULT_READY_TIMEOUT);
        assert_eq!(
            parse_ready_timeout(Some("30s")).unwrap(),
            Duration::from_secs(30)
        );
        assert_eq!(
            parse_ready_timeout(Some("1500ms")).unwrap(),
            Duration::from_millis(1500)
        );
        assert_eq!(
            parse_ready_timeout(Some("2m")).unwrap(),
            Duration::from_secs(120)
        );
        assert!(parse_ready_timeout(Some("")).is_err());
        assert!(parse_ready_timeout(Some("-5s")).is_err());
        assert!(parse_ready_timeout(Some("bogus")).is_err());
    }

    #[test]
    fn new_receipt_json_shape_for_starting_and_ready_registered_slot() {
        let mut receipt = NewReceipt {
            schema: 1,
            result: "starting",
            agent: "agy".into(),
            backend: "tmux".into(),
            session_id: "pre-uuid".into(),
            name: "guard-agy".into(),
            cwd: PathBuf::from("/tmp/work"),
            slot_id: None,
            id: None,
            status: None,
            tmux: Some(NewReceiptTmux {
                session_id: "$1".into(),
                pane_id: "%2".into(),
                socket: Some("/tmp/sock".into()),
            }),
            host_handle: None,
            prompt_delivered: false,
            team: None,
            note: None,
        };
        let v_start = serde_json::to_value(&receipt).unwrap();
        assert_eq!(v_start["schema"], 1);
        assert_eq!(v_start["result"], "starting");
        assert!(v_start["slot_id"].is_null());
        assert!(v_start["id"].is_null());
        assert!(v_start.get("status").is_none());
        assert!(v_start.get("team").is_none());
        assert_eq!(v_start["prompt_delivered"], false);

        // Apply registered AGY slot + enrolled team member.
        let mut slot = test_slot(
            "01AGYREALSLOT0000000000000",
            "guard-agy",
            "/tmp/work",
            Status::Running,
        );
        slot.agent = "agy".into();
        slot.session_id = "agy-real-conv-uuid".into();
        let member = TeamMember {
            slot_id: slot.slot_id.clone(),
            parent_slot_id: Some("01LEAD00000000000000000000".into()),
            org_role: Some("worker".into()),
            team_group: Some("em".into()),
            enrolled: true,
            org_rev: 3,
            injected_rev: 3,
            updated_at_ms: 2000,
        };
        receipt.prompt_delivered = true;
        receipt.apply_registered_slot(&slot, Some(&member));
        let v_ready = serde_json::to_value(&receipt).unwrap();
        assert_eq!(v_ready["result"], "ready");
        assert_eq!(v_ready["slot_id"], "01AGYREALSLOT0000000000000");
        assert_eq!(v_ready["id"], "01AGYREALSLOT0000000000000");
        assert_eq!(v_ready["session_id"], "agy-real-conv-uuid");
        assert_eq!(v_ready["prompt_delivered"], true);
        assert_eq!(v_ready["team"]["enrolled"], true);
        assert_eq!(
            v_ready["team"]["parent_slot_id"],
            "01LEAD00000000000000000000"
        );
        assert_eq!(v_ready["team"]["org_role"], "worker");
        assert_eq!(v_ready["team"]["team_group"], "em");
        assert_eq!(v_ready["team"]["org_rev"], 3);
        assert_eq!(v_ready["team"]["injected_rev"], 3);
    }

    #[test]
    fn explicit_bypass_flag_overrides_default_permission_mode_for_agy_and_respects_safe() {
        let mut cfg = Config::default();
        assert!(wants_agy_bypass(&cfg, false, false, &[]));
        cfg.agy.permission_mode = PermissionMode::Default;
        assert!(!wants_agy_bypass(&cfg, false, false, &[]));
        assert!(wants_agy_bypass(&cfg, false, true, &[]));
        assert!(!wants_agy_bypass(&cfg, true, true, &[]));
    }

    #[test]
    fn append_agent_args_defaults_effort_to_medium_and_respects_overrides() {
        let cfg = Config::default();
        let args = base_args();

        // Default config passes `--effort medium` for both Claude and AGY.
        let mut claude_argv = Vec::new();
        append_agent_args(
            &mut claude_argv,
            AgentKind::Claude,
            "claude",
            "demo",
            "sess-1",
            true,
            &cfg,
            &args,
        );
        assert!(
            claude_argv.windows(2).any(|w| w == ["--effort", "medium"]),
            "{claude_argv:?}"
        );

        let mut agy_argv = Vec::new();
        append_agent_args(
            &mut agy_argv,
            AgentKind::Agy,
            "agy",
            "demo",
            "sess-1",
            true,
            &cfg,
            &args,
        );
        assert!(
            agy_argv.windows(2).any(|w| w == ["--effort", "medium"]),
            "{agy_argv:?}"
        );

        // Explicit `--effort` in CLI args overrides default without duplicating.
        let mut explicit_args = base_args();
        explicit_args.claude_args = vec!["--effort".into(), "high".into()];
        let mut override_argv = Vec::new();
        append_agent_args(
            &mut override_argv,
            AgentKind::Claude,
            "claude",
            "demo",
            "sess-1",
            false,
            &cfg,
            &explicit_args,
        );
        assert_eq!(
            override_argv.iter().filter(|a| *a == "--effort").count(),
            1,
            "{override_argv:?}"
        );
        assert!(
            override_argv.windows(2).any(|w| w == ["--effort", "high"]),
            "{override_argv:?}"
        );

        // Configured custom effort is passed; legacy `"auto"` resolves to `"medium"`.
        let mut custom_cfg = Config::default();
        custom_cfg.sessions.default_effort = Some("xhigh".into());
        let mut custom_argv = Vec::new();
        append_agent_args(
            &mut custom_argv,
            AgentKind::Agy,
            "agy",
            "demo",
            "sess-1",
            false,
            &custom_cfg,
            &args,
        );
        assert!(
            custom_argv.windows(2).any(|w| w == ["--effort", "xhigh"]),
            "{custom_argv:?}"
        );

        let mut legacy_cfg = Config::default();
        legacy_cfg.sessions.default_effort = Some("auto".into());
        let mut legacy_argv = Vec::new();
        append_agent_args(
            &mut legacy_argv,
            AgentKind::Claude,
            "claude",
            "demo",
            "sess-1",
            false,
            &legacy_cfg,
            &args,
        );
        assert!(
            legacy_argv.windows(2).any(|w| w == ["--effort", "medium"]),
            "{legacy_argv:?}"
        );
    }
}
