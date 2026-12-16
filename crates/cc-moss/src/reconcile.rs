//! Bringing the registry up to date before showing it. Runs automatically
//! whenever the picker or `ls` opens, so sessions the hooks never saw
//! (started before `cc-moss setup`, or resumed without a name in the
//! payload) still show up correctly.

use std::collections::{HashMap, HashSet};

use anyhow::Result;
use moss_core::agent::agy::{self, AgyConversationSummary, AgySummarySnapshot};
use moss_core::agent::claude::{self, LiveSession};
use moss_core::config::Config;
use moss_core::event::{Context, Event, StartSource, TmuxLoc};
use moss_core::registry::{Registry, EVENT_RETENTION_MS};
use moss_core::slot::{now_ms, Slot, Status};
use moss_core::tmux::{locate_in_panes, Socket, Tmux};
use moss_core::{launch_args, proc, store_dir};

/// Open the registry and repair what hooks could not record.
pub fn run() -> Result<Registry> {
    let mut registry = Registry::open(&store_dir::registry_path())?;
    // Moss reads only: what it sees is what was recorded.
    if registry.read_only() {
        return Ok(registry);
    }
    if registry.newer_schema().is_some() {
        eprintln!(
            "{}",
            tr!(
                "cc-moss: this registry was written by a newer cc-moss; showing it read-only. Upgrade cc-moss.",
                "cc-moss：这份会话记录是更新版本的 cc-moss 写的，先只读展示。请升级 cc-moss。"
            )
        );
        return Ok(registry);
    }
    // Asking Claude Code which sessions run starts a process (a few hundred
    // ms); the app refreshes far more often than sessions appear unseen.
    if adoption_due() {
        let claude_bin = std::env::var("CC_MOSS_CLAUDE_BIN").unwrap_or_else(|_| "claude".into());
        if let Some(live) = claude::live_sessions(&claude_bin) {
            adopt(&mut registry, &live)?;
            release_parked(&registry, &live)?;
        }
    }
    adopt_agy_if_needed(&mut registry)?;
    sync_agy_state(&registry)?;
    crate::cmd::api_failure::refresh(&registry, &store_dir::state_dir())?;
    let mut scanned = load_scanned();
    let before = scanned.clone();
    let renamed = registry.backfill_names(&mut scanned)?;
    // Only sessions still open are worth remembering.
    if let Ok(slots) = registry.slots() {
        let open: std::collections::HashSet<&str> = slots
            .iter()
            .filter(|s| s.status != Status::Closed)
            .map(|s| s.slot_id.as_str())
            .collect();
        scanned.retain(|id, _| open.contains(id.as_str()));
    }
    if scanned != before {
        save_scanned(&scanned);
    }
    for slot_id in renamed {
        // The panel's rename goes through `/rename`, which fires no hook: the
        // tmux name follows here instead.
        if let Some(slot) = registry.slots()?.into_iter().find(|s| s.slot_id == slot_id) {
            if slot_runs_in_recorded_tmux(&slot) {
                let _ = crate::cmd::hook::sync_tmux_name_of(&registry, &slot);
            }
        }
    }
    let state = store_dir::state_dir();
    let superseded = registry.close_superseded_duplicates(&slot_effective_status, now_ms())?;
    for slot_id in &superseded {
        revoke_slot_grants(Some(&state), slot_id);
    }
    record_lost_in(&registry, Some(&state), &proc::is_alive, now_ms())?;
    sync_tmux_marks(&registry);
    sync_rex_program_status(&registry);
    registry.prune_events_batched(now_ms() - EVENT_RETENTION_MS, PRUNE_SLACK_MS)?;
    Ok(registry)
}

/// Decide whether a polled Rex OSC 7501 `program_status` record should be persisted
/// for `slot`, returning `Some(ts)` only when an explicit timestamp is present,
/// fresh (rejecting stale records and future clock skew), strictly newer than
/// `slot.last_active_at_ms`, not older than any persisted `osc_updated_at_ms`,
/// and actually changing either state or timestamp (avoiding spurious write tx /
/// `registry.changed` churn).
fn should_apply_rex_program_status(
    slot: &Slot,
    desired_state: &str,
    updated_at_ms: Option<i64>,
    now: i64,
) -> Option<i64> {
    let ts = updated_at_ms?;
    if !moss_core::status::is_fresh_osc(ts, now) || ts <= slot.last_active_at_ms {
        return None;
    }
    if !slot.osc_updated_at_ms.is_none_or(|prev| ts >= prev) {
        return None;
    }
    let changes_row = slot.osc_state.as_deref() != Some(desired_state)
        || slot.osc_updated_at_ms.is_none_or(|prev| ts > prev);
    changes_row.then_some(ts)
}

/// Sync validated OSC 7501 `program_status` records for running Rex slots only.
/// Zero subprocess cost when no running Rex slot exists (the default tmux case).
fn sync_rex_program_status(registry: &Registry) {
    let Ok(slots) = registry.slots() else {
        return;
    };
    for slot in &slots {
        if slot.is_moss()
            || slot.backend != moss_core::host::BackendKind::Rex
            || slot_effective_status(slot) != Status::Running
        {
            continue;
        }
        let Some(handle) = slot.resolved_host_handle() else {
            continue;
        };
        if handle.pane_id.as_deref().is_none_or(str::is_empty) {
            continue;
        }
        let Ok(backend) = moss_core::host_rex::RexBackend::for_handle(
            &handle,
            std::time::Duration::from_millis(500),
        ) else {
            continue;
        };
        match backend.query_program_status(&handle) {
            Ok(Some((parsed, updated_at_ms))) => {
                let desired = parsed.state.as_db_str();
                if let Some(ts) =
                    should_apply_rex_program_status(slot, desired, updated_at_ms, now_ms())
                {
                    let _ = registry.apply_osc_status(&slot.slot_id, parsed.state, ts);
                }
            }
            Ok(None) => {
                if slot.osc_state.is_some() || slot.osc_updated_at_ms.is_some() {
                    let _ = registry.clear_osc_status(&slot.slot_id);
                }
            }
            Err(_) => {}
        }
    }
}

/// Agent-aware effective status: for `agy` slots, either a live PID or an
/// OS-held `presence/<conversationId>.lock` proves the session is still running.
pub(crate) fn slot_effective_status(slot: &Slot) -> Status {
    slot_effective_status_with(slot, &proc::is_alive)
}

/// Resolve a slot's protocol-first activity state (`Hook > OSC 7501 > Heuristic`),
/// reading the transcript only when [`moss_core::status::needs_heuristic`] requires it.
pub(crate) fn resolve_slot_activity(
    slot: &Slot,
    effective: Status,
    now_ms: i64,
) -> moss_core::status::ResolvedActivity {
    let heuristic = if moss_core::status::needs_heuristic(slot, effective, now_ms) {
        slot.transcript_path
            .as_deref()
            .filter(|p| !p.is_empty())
            .and_then(|p| moss_core::status::heuristic_from_transcript(std::path::Path::new(p)))
    } else {
        None
    };
    moss_core::status::resolve_slot(slot, effective, heuristic, now_ms)
}

/// Probe active background processes, subagents, and session-level scheduled
/// loops across all rows using at most one OS `ps` snapshot and one AGY DB read.
pub(crate) fn probe_active_tasks(
    rows: &[(Status, Slot)],
    now_ms: i64,
) -> HashMap<String, moss_core::active_tasks::ActiveTasks> {
    let needs_proc_table = rows
        .iter()
        .any(|(st, s)| *st == Status::Running && s.pid.is_some());
    let table = if needs_proc_table {
        proc::process_table()
    } else {
        Vec::new()
    };
    let mut agy_summaries: Option<AgySummarySnapshot> = None;
    let mut out = HashMap::with_capacity(rows.len());
    for (st, slot) in rows {
        let tasks =
            moss_core::active_tasks::detect_for_slot(slot, *st, now_ms, &table, &mut agy_summaries);
        out.insert(slot.slot_id.clone(), tasks);
    }
    out
}

fn slot_effective_status_with(slot: &Slot, is_alive: &dyn Fn(u32, Option<&str>) -> bool) -> Status {
    if slot.agent != "agy" {
        return slot.effective_status(is_alive);
    }
    if slot.status == Status::Closed {
        return Status::Closed;
    }
    if slot
        .pid
        .is_some_and(|pid| is_alive(pid, slot.pid_start.as_deref()))
    {
        return Status::Running;
    }
    match agy_lock_held(&slot.session_id) {
        Some(true) => Status::Running,
        Some(false) => Status::Interrupted,
        None if slot.pid.is_none() => slot.status,
        None => Status::Interrupted,
    }
}

fn agy_lock_held(conversation_id: &str) -> Option<bool> {
    let dir = agy::data_dir()?;
    let lock = agy::presence_lock_path(&dir, conversation_id);
    agy::is_presence_locked(&lock)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PaneDeath {
    Alive,
    CleanExit,
    AbnormalExit,
    Gone,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct TmuxPaneProbe {
    pane_id: String,
    dead: bool,
    dead_status: String,
    dead_signal: String,
    session_id: String,
    session_created_secs: Option<i64>,
    server_start_secs: Option<i64>,
    pane_pid: Option<u32>,
    pane_pid_start_secs: Option<i64>,
    pane_current_command: String,
}

fn slot_precedes_boot(slot: &Slot, boot_time_ms: Option<i64>) -> bool {
    let Some(boot_ms) = boot_time_ms else {
        return false;
    };
    if let Some(secs) = slot
        .pid_start
        .as_deref()
        .and_then(proc::start_time_epoch_secs)
    {
        return secs.saturating_mul(1000) < boot_ms;
    }
    slot.pid_start.is_none() && slot.last_active_at_ms < boot_ms
}

/// Classify a live `tmux display-message` response for a dead `agy` slot while
/// rejecting pane IDs (`%0`, `%1`, …) reused after a reboot, a tmux server
/// restart, or adoption by another running slot.
fn classify_tmux_pane(
    slot: &Slot,
    loc: &TmuxLoc,
    probe: &TmuxPaneProbe,
    boot_time_ms: Option<i64>,
    pane_owned_by_other_running: bool,
) -> PaneDeath {
    if pane_owned_by_other_running || slot_precedes_boot(slot, boot_time_ms) {
        return PaneDeath::Gone;
    }
    if probe.pane_id != loc.pane_id {
        return PaneDeath::Gone;
    }
    if loc
        .session_id
        .as_deref()
        .is_some_and(|sid| !probe.session_id.is_empty() && probe.session_id != sid)
    {
        return PaneDeath::Gone;
    }
    let slot_start_secs = slot
        .pid_start
        .as_deref()
        .and_then(proc::start_time_epoch_secs);
    if let Some(slot_start) = slot_start_secs {
        // A tmux server or session created after `slot.pid` started cannot have
        // hosted `slot.pid`: `%N` was recycled on a newer server.
        if probe.server_start_secs.is_some_and(|t| t > slot_start + 1)
            || probe
                .session_created_secs
                .is_some_and(|t| t > slot_start + 1)
        {
            return PaneDeath::Gone;
        }
    }
    if !probe.dead {
        // `slot.pid` is already known dead: if the pane root has the same PID,
        // the OS recycled the PID after a reboot.
        if slot.pid.is_some() && probe.pane_pid == slot.pid {
            return PaneDeath::Gone;
        }
        // An interactive shell that `agy` returned to must have been alive
        // before `agy` started.
        if let (Some(slot_start), Some(pane_start)) = (slot_start_secs, probe.pane_pid_start_secs) {
            if pane_start > slot_start + 1 {
                return PaneDeath::Gone;
            }
        }
        // Another live agent in the same pane ID is never a shell `agy` exited to.
        if matches!(
            probe.pane_current_command.as_str(),
            "agy" | "antigravity" | "claude"
        ) {
            return PaneDeath::Gone;
        }
        return PaneDeath::Alive;
    }
    if !probe.dead_signal.is_empty() || (!probe.dead_status.is_empty() && probe.dead_status != "0")
    {
        PaneDeath::AbnormalExit
    } else {
        PaneDeath::CleanExit
    }
}

fn tmux_pane_death(
    slot: &Slot,
    loc: &TmuxLoc,
    running_panes: &HashSet<(String, String)>,
) -> PaneDeath {
    let boot_ms = proc::boot_time_ms();
    let owned_by_other = running_panes.contains(&(loc.socket.clone(), loc.pane_id.clone()));
    if owned_by_other || slot_precedes_boot(slot, boot_ms) {
        return PaneDeath::Gone;
    }
    if !std::path::Path::new(&loc.socket).exists() {
        return PaneDeath::Gone;
    }
    let tmux = Tmux::with_socket(Socket::Path(loc.socket.clone()));
    let Some(raw) = tmux.pane_probe(&loc.pane_id) else {
        return PaneDeath::Gone;
    };
    let pane_pid_start_secs = if !raw.dead {
        raw.pane_pid
            .and_then(proc::start_time)
            .as_deref()
            .and_then(proc::start_time_epoch_secs)
    } else {
        None
    };
    let probe = TmuxPaneProbe {
        pane_id: raw.pane_id,
        dead: raw.dead,
        dead_status: raw.dead_status,
        dead_signal: raw.dead_signal,
        session_id: raw.session_id,
        session_created_secs: raw.session_created_secs,
        server_start_secs: raw.server_start_secs,
        pane_pid: raw.pane_pid,
        pane_pid_start_secs,
        pane_current_command: raw.pane_current_command,
    };
    classify_tmux_pane(slot, loc, &probe, boot_ms, owned_by_other)
}

fn load_agy_summaries() -> HashMap<String, AgyConversationSummary> {
    let Some(dir) = agy::data_dir() else {
        return HashMap::new();
    };
    let db = dir.join("conversation_summaries.db");
    agy::read_conversation_summaries(&db)
        .unwrap_or_default()
        .into_iter()
        .map(|s| (s.conversation_id.clone(), s))
        .collect()
}

/// P4 probe classification for a dead & unlocked `agy` session:
/// - Interrupted if `conversation_summaries.db` stayed RUNNING / not_fully_idle / killed.
/// - Cleanly closed if the user's latest command in `history.jsonl` was `/exit` or `/quit`
///   since this process started and the tmux pane did not exit abnormally (handles default
///   `remain-on-exit off` where a clean `/exit` destroys the tmux pane).
/// - Otherwise, in tmux: interrupted if the pane disappeared (or was recycled after a
///   reboot/server restart) or exited abnormally;
///   outside tmux: cleanly closed if `conversation_summaries.db` is IDLE & !not_fully_idle.
fn is_agy_interrupted_in(
    slot: &Slot,
    summary: Option<&AgyConversationSummary>,
    running_panes: &HashSet<(String, String)>,
) -> bool {
    let run_floor_ms = slot
        .pid_start
        .as_deref()
        .and_then(proc::start_time_epoch_secs)
        .map(|s| s.saturating_mul(1000).saturating_sub(2_000))
        .or(slot.restore_started_at_ms)
        .or_else(|| Some(slot.created_at_ms.saturating_sub(2_000)));
    let explicit_exit = agy::data_dir().is_some_and(|dir| {
        agy::ended_with_explicit_exit_since(&dir, &slot.session_id, run_floor_ms)
    });
    let pane_death = slot
        .tmux
        .as_ref()
        .map(|loc| tmux_pane_death(slot, loc, running_panes));
    is_agy_interrupted_with(summary, explicit_exit, pane_death)
}

fn is_agy_interrupted_with(
    summary: Option<&AgyConversationSummary>,
    explicit_exit: bool,
    pane_death: Option<PaneDeath>,
) -> bool {
    if let Some(s) = summary {
        if s.status.as_deref() == Some("CASCADE_RUN_STATUS_RUNNING") || s.not_fully_idle || s.killed
        {
            return true;
        }
    }
    if explicit_exit && pane_death != Some(PaneDeath::AbnormalExit) {
        return false;
    }
    if let Some(death) = pane_death {
        return matches!(death, PaneDeath::Gone | PaneDeath::AbnormalExit);
    }
    !matches!(
        summary,
        Some(s) if s.status.as_deref() == Some("CASCADE_RUN_STATUS_IDLE") && !s.not_fully_idle
    )
}

fn revoke_slot_grants(state: Option<&std::path::Path>, slot_id: &str) {
    if let Some(state_dir) = state {
        let _ = moss_core::moss::grants::GrantStore::revoke_all_for_slot(state_dir, slot_id);
    }
}

/// Shared dead-slot settlement used by both `reconcile::record_lost_in` and
/// `moss_talk` so the daemon never emits a false `interrupted` alert for a
/// cleanly exited AGY session.
///
/// Once a slot is already settled as interrupted (`status == Interrupted` or
/// `lost_reported_at IS NOT NULL` from an earlier `record_lost_of`), never
/// re-probe tmux/history and flip it to `closed-by-user`: pane IDs (`%0`, `%1`, …)
/// get recycled when a new tmux server starts or other sessions restore.
pub(crate) fn settle_dead_agy_slot(
    registry: &Registry,
    state: Option<&std::path::Path>,
    slot: &Slot,
    summaries: &mut Option<HashMap<String, AgyConversationSummary>>,
    now: i64,
) -> Result<()> {
    if slot
        .restore_started_at_ms
        .is_some_and(|t| now - t < moss_core::restore::PENDING_WINDOW_MS)
    {
        return Ok(());
    }
    if slot.status != Status::Running || registry.is_lost_reported(&slot.slot_id)? {
        registry.close_silent(&slot.slot_id, now)?;
        revoke_slot_grants(state, &slot.slot_id);
        return Ok(());
    }
    let running_panes: HashSet<(String, String)> = registry
        .slots()?
        .into_iter()
        .filter(|other| {
            other.slot_id != slot.slot_id && slot_effective_status(other) == Status::Running
        })
        .filter_map(|other| other.tmux.map(|t| (t.socket, t.pane_id)))
        .collect();
    let map = summaries.get_or_insert_with(load_agy_summaries);
    if is_agy_interrupted_in(slot, map.get(&slot.session_id), &running_panes) {
        if registry.record_lost_of(&slot.slot_id, slot.pid, now)? {
            revoke_slot_grants(state, &slot.slot_id);
        }
    } else {
        registry.close_by_user(&slot.slot_id, now)?;
        revoke_slot_grants(state, &slot.slot_id);
    }
    Ok(())
}

/// Whether `slot`'s recorded Claude process is still alive and actually lives
/// inside the tmux session (`socket`, `session_id`) recorded on the slot.
/// Guards against tmux session ids (`$0`, `$1`, …) reused after a server restart.
fn slot_runs_in_recorded_tmux(slot: &moss_core::slot::Slot) -> bool {
    if slot.is_moss() || slot_effective_status(slot) != Status::Running {
        return false;
    }
    let (Some(pid), Some(loc)) = (slot.pid, slot.tmux.as_ref()) else {
        return false;
    };
    let Some(sid) = loc.session_id.as_deref() else {
        return false;
    };
    if !std::path::Path::new(&loc.socket).exists() {
        return false;
    }
    let tmux = Tmux::with_socket(Socket::Path(loc.socket.clone()));
    let Some(panes) = tmux.panes_checked() else {
        return false;
    };
    let mut parents = None;
    pid_in_session(pid, sid, &panes, &loc.socket, &mut parents)
}

/// True when `pid` is the pane root of a pane in `session_id` (fast path, no
/// `ps`), or descends from one via `parents` (loaded lazily once).
fn pid_in_session(
    pid: u32,
    session_id: &str,
    panes: &[(u32, String, String, String)],
    socket: &str,
    parents: &mut Option<HashMap<u32, u32>>,
) -> bool {
    if panes.iter().any(|p| p.0 == pid && p.1 == session_id) {
        return true;
    }
    let parents = parents.get_or_insert_with(proc::parents);
    locate_in_panes(pid, parents, panes, socket)
        .is_some_and(|found| found.session_id.as_deref() == Some(session_id))
}

/// Keep every non-Moss tmux server's `@cc-moss-name` and `@managed-by` options
/// true to what actually runs there:
/// - Only a slot whose live Claude process is verified inside that tmux session
///   can own it (so a reused `$N` after a tmux server restart is never tagged).
/// - Among verified live slots in the same tmux session, the earliest-created
///   one owns its display name.
/// - Any session carrying `@managed-by cc-moss` or `@cc-moss-name` with no
///   verified live cc-moss Claude inside it has those stale options cleared;
///   another tool's `@managed-by` value is never touched.
fn sync_tmux_marks(registry: &Registry) {
    let Ok(slots) = registry.slots() else {
        return;
    };
    let moss_sockets: std::collections::HashSet<&str> = slots
        .iter()
        .filter(|s| s.is_moss())
        .filter_map(|s| s.tmux.as_ref().map(|t| t.socket.as_str()))
        .collect();
    let mut sockets: Vec<String> = Vec::new();
    for slot in &slots {
        let Some(loc) = slot.tmux.as_ref() else {
            continue;
        };
        if moss_sockets.contains(loc.socket.as_str()) {
            continue;
        }
        if !sockets.contains(&loc.socket) && std::path::Path::new(&loc.socket).exists() {
            sockets.push(loc.socket.clone());
        }
    }
    let mut parents: Option<HashMap<u32, u32>> = None;
    for socket in sockets {
        let tmux = Tmux::with_socket(Socket::Path(socket.clone()));
        let Some(marks) = tmux.session_marks() else {
            continue;
        };
        let Some(panes) = tmux.panes_checked() else {
            continue;
        };
        // Verified live owner per session id: earliest (created_at_ms, slot_id).
        let mut owners: HashMap<&str, &moss_core::slot::Slot> = HashMap::new();
        for slot in &slots {
            if slot.is_moss() || slot_effective_status(slot) != Status::Running {
                continue;
            }
            let (Some(pid), Some(loc)) = (slot.pid, slot.tmux.as_ref()) else {
                continue;
            };
            if loc.socket != socket {
                continue;
            }
            let Some(sid) = loc.session_id.as_deref() else {
                continue;
            };
            if !marks.contains_key(sid) {
                continue;
            }
            if !pid_in_session(pid, sid, &panes, &socket, &mut parents) {
                continue;
            }
            owners
                .entry(sid)
                .and_modify(|cur| {
                    if (slot.created_at_ms, slot.slot_id.as_str())
                        < (cur.created_at_ms, cur.slot_id.as_str())
                    {
                        *cur = slot;
                    }
                })
                .or_insert(slot);
        }
        for (sid, (current_name, current_manager)) in &marks {
            if let Some(primary) = owners.get(sid.as_str()) {
                if current_manager.is_empty() {
                    let _ = tmux.mark_managed(sid);
                }
                if let Some(name) = primary.name.as_deref() {
                    if current_name != name {
                        let _ = tmux.set_display_name(sid, name);
                    }
                }
            } else {
                if current_manager == moss_core::tmux::MANAGER {
                    let _ = tmux.unmark_managed(sid);
                }
                if !current_name.is_empty() {
                    let _ = tmux.unset_display_name(sid);
                }
            }
        }
    }
}

/// How often to ask Claude Code for running sessions the hooks never saw.
const ADOPT_EVERY: std::time::Duration = std::time::Duration::from_secs(30);

/// True at most once per [`ADOPT_EVERY`], marked by a stamp file's time.
/// `CC_MOSS_ADOPT_ALWAYS` (tests) asks every time.
fn adoption_due() -> bool {
    if std::env::var_os("CC_MOSS_ADOPT_ALWAYS").is_some() {
        return true;
    }
    let stamp = store_dir::state_dir().join("adopt.stamp");
    let fresh = std::fs::metadata(&stamp)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .is_some_and(|age| age < ADOPT_EVERY);
    if fresh {
        return false;
    }
    let _ = std::fs::write(&stamp, b"");
    true
}

/// Old events go an hour's worth at a time, not on every look.
const PRUNE_SLACK_MS: i64 = 60 * 60 * 1000;

/// How far each transcript was read for names, kept beside the registry
/// rather than in it (see `Registry::backfill_names`).
fn scanned_path() -> std::path::PathBuf {
    store_dir::state_dir().join("name-scan.json")
}

fn load_scanned() -> HashMap<String, u64> {
    std::fs::read(scanned_path())
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// Best effort: losing it only means reading some transcript again.
fn save_scanned(scanned: &HashMap<String, u64>) {
    let path = scanned_path();
    // Its own temporary file: two `ls` at once don't trip on each other.
    let tmp = path.with_extension(format!("json.{}.tmp", std::process::id()));
    if let Ok(bytes) = serde_json::to_vec(scanned) {
        if std::fs::write(&tmp, bytes).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }
}

/// Report running slots whose process is gone without a SessionEnd
/// (SIGKILL, power loss) as interrupted, once each. One that never heard a
/// word from the user is closed instead, and so is a stopped one an older
/// cc-moss left interrupted (F62).
fn record_lost_in(
    registry: &Registry,
    state: Option<&std::path::Path>,
    is_alive: &dyn Fn(u32, Option<&str>) -> bool,
    now: i64,
) -> Result<()> {
    let mut agy_summaries: Option<HashMap<String, AgyConversationSummary>> = None;
    for slot in registry.slots()? {
        if slot.status == Status::Closed || slot.is_archived() {
            continue;
        }
        if slot.agent == "agy" {
            if slot_effective_status_with(&slot, is_alive) != Status::Interrupted {
                continue;
            }
            settle_dead_agy_slot(registry, state, &slot, &mut agy_summaries, now)?;
            continue;
        }
        if slot.effective_status(is_alive) != Status::Interrupted {
            continue;
        }
        if slot.status == Status::Running {
            if registry.record_lost_of(&slot.slot_id, slot.pid, now)? {
                revoke_slot_grants(state, &slot.slot_id);
            }
        } else {
            registry.close_silent(&slot.slot_id, now)?;
            revoke_slot_grants(state, &slot.slot_id);
        }
    }
    Ok(())
}

#[cfg(test)]
fn record_lost(
    registry: &Registry,
    is_alive: &dyn Fn(u32, Option<&str>) -> bool,
    now: i64,
) -> Result<()> {
    record_lost_in(registry, None, is_alive, now)
}

/// Register running sessions the registry does not know (or knows under an
/// old process), and clear "working" marks that went stale.
fn adopt(registry: &mut Registry, live: &[LiveSession]) -> Result<()> {
    let known = registry.slots()?;
    let socket = Socket::from_config(Config::load().ok().and_then(|c| c.tmux_socket()).as_deref());
    let tmux = Tmux::with_socket(socket);
    let panes = tmux.panes();
    let socket_path = tmux.socket_path().unwrap_or_default();
    let parents = proc::parents();
    for s in live {
        let tracked = known
            .iter()
            .find(|k| k.agent == "claude" && k.session_id == s.session_id && k.pid == Some(s.pid));
        match tracked {
            // The hooks know this one: only correct a busy mark that no Stop
            // hook cleared (Claude Code sends none when the user hits Esc).
            Some(k) => {
                if k.busy && !still_working(s, k.transcript_path.as_deref(), k.last_active_at_ms) {
                    registry.set_busy(&k.slot_id, false)?;
                }
            }
            None => {
                let argv = launch_args::argv(s.pid).unwrap_or_default();
                let argv: Vec<&str> = argv.iter().map(String::as_str).collect();
                // A plugin's or script's `claude -p` (summarizers run one
                // every few minutes): the hooks skip those, so must this.
                if !s.background && launch_args::is_headless(&argv) {
                    continue;
                }
                let transcript = claude::transcript_path(&s.session_id);
                let ctx = Context {
                    pid: Some(s.pid),
                    pid_start: proc::start_time(s.pid),
                    // A background session runs outside tmux, with the
                    // supervisor's arguments rather than its own.
                    tmux: if s.background {
                        None
                    } else {
                        locate_in_panes(s.pid, &parents, &panes, &socket_path)
                    },
                    launch_args: (!s.background).then(|| launch_args::whitelist(&argv)),
                    // Last activity is when Claude last wrote the
                    // transcript, not when cc-moss noticed the session.
                    provider: None,
                    now_ms: transcript
                        .as_deref()
                        .and_then(modified_ms)
                        .unwrap_or_else(now_ms),
                };
                let event = Event::Start {
                    source: StartSource::Resume,
                    session_id: s.session_id.clone(),
                    cwd: s.cwd.clone(),
                    title: s.name.clone(),
                    transcript_path: transcript.clone(),
                };
                registry.apply_with(&event, &ctx, &claude::runs_a_session)?;
                // Born in the background (a fork): its name gives way to yours.
                if s.background {
                    if let Some(created) = registry.created_by_last_start().map(String::from) {
                        registry.mark_background(&created)?;
                    }
                }
                if let Some(slot) = registry.slot_for_event(&s.session_id, &ctx)? {
                    let busy = still_working(s, transcript.as_deref(), 0);
                    registry.set_busy(&slot.slot_id, busy)?;
                }
            }
        }
    }
    Ok(())
}

/// Fast-path auto-adoption of live interactive AGY sessions whose OS-held
/// `presence/<conversationId>.lock` is not yet tracked as a running slot in
/// `registry.db` (e.g. sessions started before `cc-moss setup --agent agy`,
/// or a parent session previously superseded by a subagent).
///
/// When every currently locked presence file is already tracked as a running
/// AGY slot, this performs only non-blocking `flock` checks (<1ms) and spawns
/// zero subprocesses.
fn adopt_agy_if_needed(registry: &mut Registry) -> Result<()> {
    let Some(data_dir) = agy::data_dir() else {
        return Ok(());
    };
    let presence_dir = data_dir.join("presence");
    let Ok(entries) = std::fs::read_dir(&presence_dir) else {
        return Ok(());
    };
    let mut locked_ids: Vec<String> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("lock") {
            continue;
        }
        if agy::is_presence_locked(&path) == Some(true) {
            if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                locked_ids.push(stem.to_string());
            }
        }
    }
    if locked_ids.is_empty() {
        return Ok(());
    }
    let known = registry.slots()?;
    let summaries = load_agy_summaries();
    let moss_home = std::fs::canonicalize(moss_core::moss::home_dir(&store_dir::state_dir())).ok();
    let is_moss_workspace = |ws: &str| {
        moss_home.as_ref().is_some_and(|mh| {
            let cwd_canon =
                std::fs::canonicalize(ws).unwrap_or_else(|_| std::path::PathBuf::from(ws));
            &cwd_canon == mh
        })
    };
    let needs_adoption = locked_ids.iter().any(|cid| {
        if let Some(s) = summaries.get(cid) {
            if s.is_subagent || s.workspace.as_deref().is_some_and(is_moss_workspace) {
                return false;
            }
        }
        !known.iter().any(|k| {
            k.agent == "agy"
                && k.session_id == *cid
                && k.status == Status::Running
                && k.pid
                    .is_some_and(|p| proc::is_alive(p, k.pid_start.as_deref()))
        })
    });
    if !needs_adoption {
        return Ok(());
    }

    let raw_holders = agy::live_presence_holders(&data_dir);
    if raw_holders.is_empty() {
        return Ok(());
    }
    let socket = Socket::from_config(Config::load().ok().and_then(|c| c.tmux_socket()).as_deref());
    let tmux = Tmux::with_socket(socket);
    let panes = tmux.panes();
    let socket_path = tmux.socket_path().unwrap_or_default();
    let parents = proc::parents();

    // Deduplicate holders per conversation ID: if a child process inherited the
    // presence lock fd, prefer the non-headless `antigravity`/`agy` ancestor
    // (smallest ancestry depth / lowest PID) so we never register duplicate slots.
    let mut by_cid: HashMap<String, Vec<u32>> = HashMap::new();
    for (pid, cid) in raw_holders {
        by_cid.entry(cid).or_default().push(pid);
    }
    let mut holders: Vec<(u32, String)> = Vec::with_capacity(by_cid.len());
    for (cid, mut pids) in by_cid {
        pids.sort_unstable();
        pids.dedup();
        let chosen = pids
            .iter()
            .copied()
            .filter(|&pid| {
                proc::command_args(pid).is_none_or(|cmd| !agy::is_headless_cmdline(&cmd))
            })
            .min_by_key(|&pid| {
                // Prefer a PID whose parent is NOT also in `pids` (i.e. the root holder).
                let has_holder_parent = parents.get(&pid).is_some_and(|ppid| pids.contains(ppid));
                let is_agy_bin = proc::command_args(pid).is_some_and(|cmd| {
                    let first = cmd.split_whitespace().next().unwrap_or("");
                    let base = first.rsplit('/').next().unwrap_or(first);
                    matches!(base, "agy" | "antigravity")
                });
                (has_holder_parent, !is_agy_bin, pid)
            });
        if let Some(pid) = chosen {
            holders.push((pid, cid));
        }
    }
    let mut adopted_cids: HashSet<String> = HashSet::new();

    for (pid, cid) in holders {
        if !adopted_cids.insert(cid.clone()) {
            continue;
        }
        let summary = summaries.get(&cid);
        if summary.is_some_and(|s| s.is_subagent) {
            continue;
        }
        let already_running_with_live_pid = known.iter().any(|k| {
            k.agent == "agy"
                && k.session_id == cid
                && k.status == Status::Running
                && k.pid
                    .is_some_and(|p| proc::is_alive(p, k.pid_start.as_deref()))
        });
        if already_running_with_live_pid {
            continue;
        }
        // Self-heal an existing non-closed AGY slot whose recorded PID died (e.g. after
        // `cc-moss restart` or external `agy --conversation` resume without a `SessionStart`
        // hook): rebind it in place to the live lock holder instead of leaving a dead PID
        // or creating a duplicate slot.
        if let Some(stale_slot) = known
            .iter()
            .filter(|k| k.agent == "agy" && k.session_id == cid && k.status != Status::Closed)
            .max_by_key(|k| k.last_active_at_ms)
        {
            let pid_start = proc::start_time(pid);
            let _ =
                registry.rebind_live_pid(&stale_slot.slot_id, pid, pid_start.as_deref(), now_ms());
            continue;
        }
        let tmux_loc = locate_in_panes(pid, &parents, &panes, &socket_path);
        let cwd = summary
            .and_then(|s| s.workspace.clone())
            .or_else(|| {
                tmux_loc
                    .as_ref()
                    .and_then(|loc| pane_current_path(&loc.socket, &loc.pane_id))
            })
            .unwrap_or_default();
        if cwd.is_empty() {
            continue;
        }
        // Skip Moss's own home dir if Moss is managed on its dedicated socket.
        if is_moss_workspace(&cwd) {
            continue;
        }
        // Close any unlocked in-process subagent slot currently squatting on
        // this SAME live process. Never close a dead pre-reboot slot that merely
        // shared the recycled `%pane_id` on an earlier tmux server!
        let live_pid_start = proc::start_time(pid);
        for bogus in &known {
            let same_live_process = bogus.pid == Some(pid) && bogus.pid_start == live_pid_start;
            let bogus_still_alive = bogus
                .pid
                .is_some_and(|bpid| proc::is_alive(bpid, bogus.pid_start.as_deref()));
            let same_live_pane = bogus_still_alive
                && tmux_loc.as_ref().is_some_and(|t| {
                    bogus
                        .tmux
                        .as_ref()
                        .is_some_and(|bt| bt.socket == t.socket && bt.pane_id == t.pane_id)
                });
            if bogus.agent == "agy"
                && bogus.status == Status::Running
                && !bogus.is_moss()
                && bogus.session_id != cid
                && (same_live_process || same_live_pane)
                && agy::is_presence_locked(&agy::presence_lock_path(&data_dir, &bogus.session_id))
                    != Some(true)
                && registry.close_by_user(&bogus.slot_id, now_ms()).is_ok()
            {
                revoke_slot_grants(Some(&store_dir::state_dir()), &bogus.slot_id);
            }
        }
        let transcript =
            agy::transcript_path_in(&data_dir, &cid).map(|p| p.to_string_lossy().into_owned());
        let last_active = summary
            .and_then(|s| s.last_modified_time)
            .or_else(|| transcript.as_deref().and_then(modified_ms))
            .unwrap_or_else(now_ms);
        let ctx = Context {
            pid: Some(pid),
            pid_start: live_pid_start,
            tmux: tmux_loc,
            launch_args: None,
            provider: None,
            now_ms: last_active,
        };
        let event = Event::Start {
            source: StartSource::Resume,
            session_id: cid.clone(),
            cwd,
            title: summary.and_then(|s| s.title.clone()),
            transcript_path: transcript,
        };
        registry.apply_for_with(
            moss_core::agent::AgentKind::Agy,
            &event,
            &ctx,
            &proc::is_alive,
        )?;
        if let Some(slot) = registry.slot_for_event(&cid, &ctx)? {
            if let Some(s) = summary {
                registry.set_busy(&slot.slot_id, s.is_running())?;
                if let Some(title) = s.effective_title(slot.name.is_some()) {
                    let _ = registry.take_name(&slot.slot_id, title);
                }
            }
            if let Some(updated) = registry
                .slots()?
                .into_iter()
                .find(|x| x.slot_id == slot.slot_id)
            {
                if slot_runs_in_recorded_tmux(&updated) {
                    let _ = crate::cmd::hook::sync_tmux_name_of(registry, &updated);
                }
            }
        }
    }
    Ok(())
}

/// Continuously sync live AGY slots' `busy` status and explicit `/rename` titles
/// (`history.jsonl` + `annotations/<id>.pbtxt`) ↔ `slot.name` ↔ tmux session name.
/// Auto-generated summary titles only fill in unnamed slots and never overwrite
/// a user-chosen session name.
fn sync_agy_state(registry: &Registry) -> Result<()> {
    let slots = registry.slots()?;
    let has_running_agy = slots.iter().any(|s| {
        s.agent == "agy" && !s.is_moss() && !s.is_archived() && s.status == Status::Running
    });
    if !has_running_agy {
        return Ok(());
    }
    let summaries = load_agy_summaries();
    let config = Config::load().unwrap_or_default();
    let prefix = if config.naming.host_prefix {
        moss_core::naming::cached_host_prefix(&store_dir::state_dir())
    } else {
        None
    };

    for slot in slots {
        if slot.agent != "agy"
            || slot.is_moss()
            || slot.is_archived()
            || slot_effective_status(&slot) != Status::Running
        {
            continue;
        }
        if slot.restore_started_at_ms.is_some() && agy_lock_held(&slot.session_id) == Some(true) {
            let _ = registry.clear_restore_started(&slot.slot_id);
        }
        let Some(summary) = summaries.get(&slot.session_id) else {
            continue;
        };
        let want_busy = summary.is_running();
        if slot.busy != want_busy {
            registry.set_busy(&slot.slot_id, want_busy)?;
        }
        let mut effective_name = slot.name.clone();
        let mut name_changed = false;
        if let Some(raw_title) = summary.effective_title(slot.name.is_some()) {
            let cleaned = moss_core::naming::clean_name(raw_title);
            if !cleaned.is_empty() {
                let already_matches = slot
                    .name
                    .as_deref()
                    .is_some_and(|cur| matches_name_or_collision(cur, &cleaned));
                if !already_matches {
                    if let Ok(Some(taken)) = registry.take_name(&slot.slot_id, &cleaned) {
                        if slot.name.as_deref() != Some(taken.as_str()) {
                            effective_name = Some(taken);
                            name_changed = true;
                        }
                    }
                }
            }
        }
        let tmux_drifted = effective_name.as_deref().is_some_and(|name| {
            let expected = moss_core::naming::session_name(prefix.as_deref(), name);
            slot.tmux
                .as_ref()
                .and_then(|t| t.session_name.as_deref())
                .is_some_and(|cur| !matches_name_or_collision(cur, &expected))
        });
        if (name_changed || tmux_drifted) && slot_runs_in_recorded_tmux(&slot) {
            let mut updated = slot.clone();
            updated.name = effective_name;
            let _ = crate::cmd::hook::sync_tmux_name_of(registry, &updated);
        }
    }
    Ok(())
}

/// Whether `current` already matches `expected` or a collision-disambiguated
/// `expected-<n>` suffix (e.g. `foo-2`, `mac_foo-2`).
pub(crate) fn matches_name_or_collision(current: &str, expected: &str) -> bool {
    if current == expected {
        return true;
    }
    current
        .strip_prefix(expected)
        .and_then(|rest| rest.strip_prefix('-'))
        .is_some_and(|num| !num.is_empty() && num.chars().all(|c| c.is_ascii_digit()))
}

fn pane_current_path(socket: &str, pane_id: &str) -> Option<String> {
    if !std::path::Path::new(socket).exists() {
        return None;
    }
    Tmux::with_socket(Socket::Path(socket.to_string())).pane_current_path(pane_id)
}

/// A terminal whose `/resume` handed its conversation to a background job
/// (Claude Code 2.1.314) is alive but no longer runs it. While the job runs
/// it, adoption above moved the slot there; a conversation no job runs any
/// more stopped with its job.
fn release_parked(registry: &Registry, live: &[LiveSession]) -> Result<()> {
    let now = now_ms();
    for slot in registry.slots()? {
        if slot.agent != "claude" {
            continue;
        }
        let (Status::Running, Some(pid)) = (slot.status, slot.pid) else {
            continue;
        };
        if live.iter().any(|l| l.session_id == slot.session_id) {
            continue;
        }
        let start = slot.pid_start.as_deref();
        if claude::process_entry(pid, start).is_some_and(|e| e.parked())
            && proc::is_alive(pid, start)
        {
            registry.release_process(&slot.slot_id, pid, now)?;
        }
    }
    Ok(())
}

/// Whether a session is working on a turn. `claude agents` says busy also
/// while background shells run after the turn ended, so a busy report only
/// counts when the transcript, written after `since_ms`, agrees.
fn still_working(live: &LiveSession, transcript: Option<&str>, since_ms: i64) -> bool {
    if !live.busy {
        return false;
    }
    let Some(path) = transcript else {
        return true;
    };
    // Written before the mark was set: the prompt may not be recorded yet.
    if !modified_ms(path).is_some_and(|m| m >= since_ms) {
        return true;
    }
    moss_core::transcript::turn_open(std::path::Path::new(path)) != Some(false)
}

fn modified_ms(path: &str) -> Option<i64> {
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    let since_epoch = modified.duration_since(std::time::UNIX_EPOCH).ok()?;
    i64::try_from(since_epoch.as_millis()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    use moss_core::event::TmuxLoc;

    const SAID: &str = r#"{"type":"user","timestamp":"2026-11-09T10:00:00Z","message":{"role":"user","content":"fix the login page"}}"#;

    fn ctx(pid: u32, now_ms: i64) -> Context {
        Context {
            pid: Some(pid),
            pid_start: Some(format!("start-{pid}")),
            tmux: Some(TmuxLoc {
                socket: "/tmp/cc-moss-test-b/default".into(),
                session_id: Some(format!("${pid}")),
                session_name: Some(format!("host_s{pid}")),
                pane_id: format!("%{pid}"),
            }),
            launch_args: None,
            provider: None,
            now_ms,
        }
    }

    fn start(reg: &mut Registry, id: &str, source: StartSource, transcript: &str, pid: u32) {
        let event = Event::Start {
            source,
            session_id: id.into(),
            cwd: "/work".into(),
            title: None,
            transcript_path: Some(transcript.into()),
        };
        reg.apply(&event, &ctx(pid, now_ms())).unwrap();
    }

    fn transcript(lines: &[&str]) -> tempfile::NamedTempFile {
        let mut t = tempfile::NamedTempFile::new().unwrap();
        for l in lines {
            writeln!(t, "{l}").unwrap();
        }
        t
    }

    fn slot(reg: &Registry, id: &str) -> moss_core::slot::Slot {
        reg.slots()
            .unwrap()
            .into_iter()
            .find(|s| s.session_id == id)
            .unwrap()
    }

    fn kinds_of(reg: &Registry, id: &str) -> Vec<String> {
        let slot_id = slot(reg, id).slot_id;
        reg.events(Some(0), 1_000)
            .unwrap()
            .into_iter()
            .filter(|e| e.slot_id == slot_id)
            .map(|e| e.kind)
            .collect()
    }

    fn gone(_: u32, _: Option<&str>) -> bool {
        false
    }

    #[test]
    fn reconcile_closes_silent_dead_sessions() {
        let mut reg = Registry::open_in_memory().unwrap();
        let quiet = transcript(&[]);
        start(
            &mut reg,
            "A",
            StartSource::Startup,
            &quiet.path().to_string_lossy(),
            100,
        );
        let said = transcript(&[SAID]);
        start(
            &mut reg,
            "B",
            StartSource::Startup,
            &said.path().to_string_lossy(),
            200,
        );
        let prompt = Event::Prompt {
            session_id: "B".into(),
            title: None,
            prompt: Some("fix the login page".into()),
        };
        reg.apply(&prompt, &ctx(200, now_ms())).unwrap();
        record_lost(&reg, &gone, now_ms()).unwrap();
        assert_eq!(slot(&reg, "A").status, Status::Closed);
        assert!(!kinds_of(&reg, "A").contains(&"interrupted".to_string()));
        assert!(kinds_of(&reg, "A").contains(&"ended".to_string()));
        let b = slot(&reg, "B");
        assert_eq!(b.effective_status(gone), Status::Interrupted);
        assert!(kinds_of(&reg, "B").contains(&"interrupted".to_string()));
    }

    #[test]
    fn reconcile_keeps_adopted_with_messages() {
        let mut reg = Registry::open_in_memory().unwrap();
        // Adoption registers a running session with a resume Start and no
        // Prompt hook: `last_prompt` stays empty, the words are in the transcript.
        let said = transcript(&[SAID]);
        start(
            &mut reg,
            "A",
            StartSource::Resume,
            &said.path().to_string_lossy(),
            100,
        );
        assert!(slot(&reg, "A").last_prompt.is_none());
        record_lost(&reg, &gone, now_ms()).unwrap();
        let a = slot(&reg, "A");
        assert_ne!(a.status, Status::Closed);
        assert_eq!(a.effective_status(gone), Status::Interrupted);
    }

    #[test]
    fn reconcile_closes_existing_silent_rows() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("registry.db");
        let quiet = transcript(&[]);
        let said = transcript(&[SAID]);
        {
            let mut reg = Registry::open(&path).unwrap();
            for (id, t, pid) in [("A", &quiet, 100), ("B", &said, 200), ("C", &quiet, 300)] {
                start(
                    &mut reg,
                    id,
                    StartSource::Resume,
                    &t.path().to_string_lossy(),
                    pid,
                );
            }
        }
        // As an older cc-moss left them: interrupted (SessionEnd other, its
        // process gone, already reported), one archived.
        let db = rusqlite::Connection::open(&path).unwrap();
        db.execute_batch(
            "UPDATE slots SET status='interrupted', end_reason='other', ended_at=1,
               lost_reported_at=1;
             UPDATE slots SET archived_at_ms=2 WHERE session_id='C';",
        )
        .unwrap();
        drop(db);
        let reg = Registry::open(&path).unwrap();
        let before = reg.last_event_seq().unwrap();
        record_lost(&reg, &gone, now_ms()).unwrap();
        assert_eq!(slot(&reg, "A").status, Status::Closed);
        assert_eq!(slot(&reg, "B").status, Status::Interrupted);
        assert_eq!(slot(&reg, "C").status, Status::Interrupted, "archived");
        let new: Vec<_> = reg
            .events(Some(before), 1_000)
            .unwrap()
            .into_iter()
            .filter(|e| e.seq > before)
            .collect();
        assert_eq!(new.len(), 1, "{new:?}");
        assert_eq!(new[0].kind, "ended");
        assert_eq!(new[0].slot_id, slot(&reg, "A").slot_id);
        // Nothing for Moss: only "interrupted" becomes news.
        assert_eq!(
            moss_core::moss::digest::Kind::from_event(&new[0].kind),
            None
        );
    }

    #[test]
    fn matches_name_or_collision_accepts_exact_and_numbered_suffix_only() {
        assert!(matches_name_or_collision("foo", "foo"));
        assert!(matches_name_or_collision("foo-2", "foo"));
        assert!(matches_name_or_collision("mac_foo-12", "mac_foo"));
        assert!(!matches_name_or_collision("foo-bar", "foo"));
        assert!(!matches_name_or_collision("foo-", "foo"));
        assert!(!matches_name_or_collision("foobar", "foo"));
    }

    #[test]
    fn agy_clean_exit_in_and_out_of_tmux_is_not_interrupted() {
        let idle = AgyConversationSummary {
            conversation_id: "c1".into(),
            title: Some("demo".into()),
            explicit_rename: None,
            status: Some("CASCADE_RUN_STATUS_IDLE".into()),
            not_fully_idle: false,
            killed: false,
            last_modified_time: None,
            workspace: None,
            preview: None,
            parent_id: None,
            is_subagent: false,
        };
        let running = AgyConversationSummary {
            status: Some("CASCADE_RUN_STATUS_RUNNING".into()),
            ..idle.clone()
        };

        // Outside tmux: idle summary is a clean close (even without /exit).
        assert!(!is_agy_interrupted_with(Some(&idle), false, None));
        assert!(!is_agy_interrupted_with(Some(&idle), true, None));
        // Inside tmux with remain-on-exit off: explicit `/exit` closes cleanly even when pane is gone.
        assert!(!is_agy_interrupted_with(
            Some(&idle),
            true,
            Some(PaneDeath::Gone)
        ));
        // Inside tmux without `/exit`: missing pane (reboot / kill -9) is interrupted.
        assert!(is_agy_interrupted_with(
            Some(&idle),
            false,
            Some(PaneDeath::Gone)
        ));
        // Abnormal signal/exit code is always interrupted, even after `/exit`.
        assert!(is_agy_interrupted_with(
            Some(&idle),
            true,
            Some(PaneDeath::AbnormalExit)
        ));
        // Still RUNNING in summary is always interrupted.
        assert!(is_agy_interrupted_with(Some(&running), true, None));
    }

    #[test]
    fn classify_tmux_pane_rejects_reused_panes_after_reboot_or_restart() {
        let loc = TmuxLoc {
            socket: "/tmp/cc-moss-test/default".into(),
            session_id: Some("$1".into()),
            session_name: Some("dev_work".into()),
            pane_id: "%1".into(),
        };
        let mut slot = Slot {
            slot_id: "01TESTSLOT".into(),
            agent: "agy".into(),
            session_id: "11111111-1111-4111-8111-111111111111".into(),
            session_ids: vec!["11111111-1111-4111-8111-111111111111".into()],
            name: Some("work".into()),
            cwd: "/work".into(),
            pid: Some(500),
            // 2026-12-01T10:10:59Z -> 1_796_119_859
            pid_start: Some("Tue Dec  1 10:10:59 2026".into()),
            tmux: Some(loc.clone()),
            status: Status::Running,
            end_reason: None,
            notes: moss_core::slot::Notes::default(),
            launch_args: vec![],
            transcript_path: None,
            busy: false,
            attention: None,
            last_prompt: Some("hello".into()),
            restore_started_at_ms: None,
            role: None,
            created_at_ms: 1_796_119_859_000,
            last_active_at_ms: 1_796_400_000_000,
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
        };
        let slot_start = proc::parse_start_time_secs(slot.pid_start.as_deref().unwrap()).unwrap();
        let boot_before = Some((slot_start - 3600) * 1000);
        let boot_after = Some((slot_start + 86_400) * 1000);

        // Live zsh pane in the exact same session started BEFORE agy -> genuine Alive (clean return to shell).
        let same_shell = TmuxPaneProbe {
            pane_id: "%1".into(),
            dead: false,
            dead_status: String::new(),
            dead_signal: String::new(),
            session_id: "$1".into(),
            session_created_secs: Some(slot_start - 10),
            server_start_secs: Some(slot_start - 100),
            pane_pid: Some(450),
            pane_pid_start_secs: Some(slot_start - 10),
            pane_current_command: "zsh".into(),
        };
        assert_eq!(
            classify_tmux_pane(&slot, &loc, &same_shell, boot_before, false),
            PaneDeath::Alive
        );

        // Post-reboot: slot started before machine boot -> Gone even if %1 is now an alive zsh.
        assert_eq!(
            classify_tmux_pane(&slot, &loc, &same_shell, boot_after, false),
            PaneDeath::Gone
        );

        // Pane owned by another running slot (e.g. restored during Restore All) -> Gone.
        assert_eq!(
            classify_tmux_pane(&slot, &loc, &same_shell, boot_before, true),
            PaneDeath::Gone
        );

        // Tmux server restarted after slot started -> Gone.
        let newer_server = TmuxPaneProbe {
            server_start_secs: Some(slot_start + 60),
            session_created_secs: Some(slot_start + 65),
            ..same_shell.clone()
        };
        assert_eq!(
            classify_tmux_pane(&slot, &loc, &newer_server, boot_before, false),
            PaneDeath::Gone
        );

        // Recycled PID: dead slot.pid equals live pane_pid -> Gone.
        let recycled_pid = TmuxPaneProbe {
            pane_pid: Some(500),
            ..same_shell.clone()
        };
        assert_eq!(
            classify_tmux_pane(&slot, &loc, &recycled_pid, boot_before, false),
            PaneDeath::Gone
        );

        // Another live agent in the same pane ID -> Gone.
        let other_agent = TmuxPaneProbe {
            pane_current_command: "antigravity".into(),
            ..same_shell.clone()
        };
        assert_eq!(
            classify_tmux_pane(&slot, &loc, &other_agent, boot_before, false),
            PaneDeath::Gone
        );

        // Different tmux session_id -> Gone.
        let other_session = TmuxPaneProbe {
            session_id: "$9".into(),
            ..same_shell.clone()
        };
        assert_eq!(
            classify_tmux_pane(&slot, &loc, &other_session, boot_before, false),
            PaneDeath::Gone
        );

        // remain-on-exit dead pane with clean vs abnormal exit -> CleanExit / AbnormalExit.
        let clean_dead = TmuxPaneProbe {
            dead: true,
            dead_status: "0".into(),
            ..same_shell.clone()
        };
        assert_eq!(
            classify_tmux_pane(&slot, &loc, &clean_dead, boot_before, false),
            PaneDeath::CleanExit
        );
        let killed_dead = TmuxPaneProbe {
            dead: true,
            dead_status: "137".into(),
            dead_signal: "9".into(),
            ..same_shell
        };
        assert_eq!(
            classify_tmux_pane(&slot, &loc, &killed_dead, boot_before, false),
            PaneDeath::AbnormalExit
        );

        // No pid_start recorded and last_active_at before boot -> Gone.
        slot.pid_start = None;
        slot.last_active_at_ms = 1_000;
        assert_eq!(
            classify_tmux_pane(&slot, &loc, &clean_dead, Some(2_000), false),
            PaneDeath::Gone
        );
    }

    #[test]
    fn settle_dead_agy_slot_never_flips_already_interrupted_slot_to_closed() {
        let mut reg = Registry::open_in_memory().unwrap();
        let said = transcript(&[SAID]);
        let start_event = Event::Start {
            source: StartSource::Startup,
            session_id: "22222222-2222-4222-8222-222222222222".into(),
            cwd: "/work".into(),
            title: Some("keep-interrupted".into()),
            transcript_path: Some(said.path().to_string_lossy().into_owned()),
        };
        reg.apply_for_with(
            moss_core::agent::AgentKind::Agy,
            &start_event,
            &ctx(700, now_ms()),
            &gone,
        )
        .unwrap();
        let prompt = Event::Prompt {
            session_id: "22222222-2222-4222-8222-222222222222".into(),
            title: None,
            prompt: Some("important work".into()),
        };
        reg.apply_for_with(
            moss_core::agent::AgentKind::Agy,
            &prompt,
            &ctx(700, now_ms()),
            &gone,
        )
        .unwrap();
        let s = slot(&reg, "22222222-2222-4222-8222-222222222222");
        assert!(reg.record_lost_of(&s.slot_id, s.pid, now_ms()).unwrap());
        assert!(reg.is_lost_reported(&s.slot_id).unwrap());
        let interrupted = slot(&reg, "22222222-2222-4222-8222-222222222222");
        // Note: `record_lost_of` keeps DB `status = Running` and marks
        // `lost_reported_at`, while effective status is `Interrupted`.
        assert_eq!(
            slot_effective_status_with(&interrupted, &gone),
            Status::Interrupted
        );

        // Even with an IDLE summary (which outside tmux would classify a fresh
        // dead slot as cleanly closed), an already-interrupted slot must NEVER
        // be overwritten to `closed-by-user`.
        let mut summaries = Some(HashMap::from([(
            interrupted.session_id.clone(),
            AgyConversationSummary {
                conversation_id: interrupted.session_id.clone(),
                title: Some("keep-interrupted".into()),
                explicit_rename: None,
                status: Some("CASCADE_RUN_STATUS_IDLE".into()),
                not_fully_idle: false,
                killed: false,
                last_modified_time: None,
                workspace: Some("/work".into()),
                preview: None,
                parent_id: None,
                is_subagent: false,
            },
        )]));
        let state_dir = tempfile::tempdir().unwrap();
        let grant_cap = moss_core::moss::grants::GrantCapability::ExternalAction {
            action: "moss_act:send".into(),
        };
        moss_core::moss::grants::GrantStore::grant_capability(
            state_dir.path(),
            &interrupted.slot_id,
            grant_cap,
            "U0OWNER1234",
            600,
            false,
            Some("test grant"),
            now_ms(),
        )
        .unwrap();
        assert!(
            moss_core::moss::grants::grant_file_path(state_dir.path(), &interrupted.slot_id)
                .unwrap()
                .exists()
        );

        settle_dead_agy_slot(
            &reg,
            Some(state_dir.path()),
            &interrupted,
            &mut summaries,
            now_ms(),
        )
        .unwrap();
        let after = slot(&reg, "22222222-2222-4222-8222-222222222222");
        assert_ne!(after.status, Status::Closed);
        assert_eq!(
            slot_effective_status_with(&after, &gone),
            Status::Interrupted
        );
        assert_ne!(after.end_reason.as_deref(), Some("closed-by-user"));
        assert!(
            !moss_core::moss::grants::grant_file_path(state_dir.path(), &interrupted.slot_id)
                .unwrap()
                .exists(),
            "settling a dead AGY slot must revoke its ephemeral grants"
        );
    }

    #[test]
    fn rex_program_status_sync_rejects_missing_stale_future_and_duplicate_timestamps() {
        let now = 2_000_000i64;
        let mut s = Slot {
            slot_id: "01JREXSYNC0000000000000001".into(),
            agent: "claude".into(),
            session_id: "sess-rex-sync".into(),
            session_ids: vec!["sess-rex-sync".into()],
            name: Some("rex-sync".into()),
            cwd: "/work".into(),
            pid: Some(1234),
            pid_start: None,
            tmux: None,
            status: Status::Running,
            end_reason: None,
            notes: Default::default(),
            launch_args: vec![],
            transcript_path: None,
            busy: false,
            attention: None,
            last_prompt: None,
            restore_started_at_ms: None,
            role: None,
            created_at_ms: now - 10_000,
            last_active_at_ms: now - 5_000,
            ended_at_ms: None,
            archived_at_ms: None,
            archived_by: None,
            provider_started: None,
            provider_seen_keys: None,
            osc_state: None,
            osc_updated_at_ms: None,
            backend: moss_core::host::BackendKind::Rex,
            host_handle: None,
            context_usage: None,
            stop_notify_muted: false,
        };

        // 1. Missing timestamp (None) must be rejected (never fabricate now_ms()).
        assert_eq!(
            should_apply_rex_program_status(&s, "working", None, now),
            None
        );

        // 2. Future clock skew (> 30s ahead) and i64::MAX must be rejected.
        assert_eq!(
            should_apply_rex_program_status(&s, "working", Some(now + 3_600_000), now),
            None
        );
        assert_eq!(
            should_apply_rex_program_status(&s, "working", Some(i64::MAX), now),
            None
        );

        // 3. Stale timestamp (> 300s old) must be rejected.
        assert_eq!(
            should_apply_rex_program_status(&s, "working", Some(now - 400_000), now),
            None
        );

        // 4. Record older than or equal to last_active_at_ms must NOT revive over newer Hook.
        assert_eq!(
            should_apply_rex_program_status(&s, "working", Some(s.last_active_at_ms), now),
            None
        );
        assert_eq!(
            should_apply_rex_program_status(&s, "working", Some(s.last_active_at_ms - 1), now),
            None
        );

        // 5. Fresh record strictly newer than last_active_at_ms applies.
        let ts1 = now - 2_000;
        assert_eq!(
            should_apply_rex_program_status(&s, "working", Some(ts1), now),
            Some(ts1)
        );

        // 6. Once persisted, identical (state, ts) must NOT trigger a redundant write,
        //    older ts must be rejected, same ts with a new state applies, newer ts applies.
        s.osc_state = Some("working".into());
        s.osc_updated_at_ms = Some(ts1);
        assert_eq!(
            should_apply_rex_program_status(&s, "working", Some(ts1), now),
            None
        );
        assert_eq!(
            should_apply_rex_program_status(&s, "idle", Some(ts1 - 1), now),
            None
        );
        assert_eq!(
            should_apply_rex_program_status(&s, "idle", Some(ts1), now),
            Some(ts1)
        );
        let ts2 = now - 1_000;
        assert_eq!(
            should_apply_rex_program_status(&s, "working", Some(ts2), now),
            Some(ts2)
        );
    }
}
