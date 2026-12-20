//! The archive (T2.5): `cc-moss archive|unarchive <name>…`, the daemon's
//! daily tidy-up that archives sessions nobody used for a while, and purge,
//! which forgets archived sessions for good (only through Moss, with your
//! yes: see [`super::act`]) and puts their transcripts in the Trash.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::Result;
use moss_core::config::Config;
use moss_core::registry::Registry;
use moss_core::slot::{now_ms, Slot, Status};
use moss_core::trash::Trash;
use moss_core::{proc, store_dir};
use serde_json::{json, Value};

use super::ls::JSON_SCHEMA;

/// One session's result, for text and `--json`.
#[derive(Debug, Clone)]
pub(crate) struct Outcome {
    pub(crate) name: String,
    pub(crate) slot_id: Option<String>,
    pub(crate) session_id: Option<String>,
    pub(crate) status: Option<String>,
    pub(crate) archived: bool,
    pub(crate) result: &'static str,
    pub(crate) reason: Option<&'static str>,
    pub(crate) message: String,
    /// For `ambiguous`: the id prefixes of the sessions the name matches.
    pub(crate) candidates: Vec<String>,
}

impl Outcome {
    fn to_json(&self) -> Value {
        let mut v = json!({
            "name": self.name,
            "slot_id": self.slot_id,
            "session_id": self.session_id,
            "status": self.status,
            "archived": self.archived,
            "result": self.result,
        });
        if let Some(reason) = self.reason {
            v["reason"] = reason.into();
            v["message"] = self.message.clone().into();
        }
        if !self.candidates.is_empty() {
            v["candidates"] = self.candidates.clone().into();
        }
        v
    }
}

fn format_json(outcomes: &[Outcome]) -> Value {
    let results: Vec<Value> = outcomes.iter().map(Outcome::to_json).collect();
    let mut payload = json!({ "schema": JSON_SCHEMA, "results": results });
    if let [single] = outcomes {
        payload["result"] = single.result.into();
        payload["slot_id"] = single.slot_id.clone().into();
        payload["session_id"] = single.session_id.clone().into();
        payload["name"] = single.name.clone().into();
        payload["status"] = single.status.clone().into();
        payload["archived"] = single.archived.into();
        if let Some(reason) = single.reason {
            payload["reason"] = reason.into();
            payload["message"] = single.message.clone().into();
        }
        if !single.candidates.is_empty() {
            payload["candidates"] = single.candidates.clone().into();
        }
    }
    payload
}

fn print(outcomes: &[Outcome], as_json: bool) -> Result<bool> {
    if as_json {
        println!("{}", serde_json::to_string_pretty(&format_json(outcomes))?);
    } else {
        for o in outcomes {
            println!("{}", o.message);
        }
    }
    Ok(outcomes.iter().all(|o| o.result != "refused"))
}

fn refused(name: &str, slot: Option<&Slot>, reason: &'static str, message: String) -> Outcome {
    Outcome {
        name: name.to_string(),
        slot_id: slot.map(|s| s.slot_id.clone()),
        session_id: slot.map(|s| s.session_id.clone()),
        status: slot.map(|s| s.effective_status(proc::is_alive).as_str().to_string()),
        archived: slot.is_some_and(Slot::is_archived),
        result: "refused",
        reason: Some(reason),
        message,
        candidates: Vec::new(),
    }
}

/// The refusal for a name that picks no one session.
fn unresolved(name: &str, u: super::Unresolved) -> Outcome {
    Outcome {
        reason: Some(u.code(false)),
        candidates: u.candidates,
        ..refused(name, None, "not-found", u.message)
    }
}

fn archive_item(
    registry: &Registry,
    slots: &[Slot],
    name: &str,
    end: bool,
    force: bool,
) -> Result<Outcome> {
    let slot = match super::resolve_item(slots, name) {
        Ok(s) => s,
        Err(u) => return Ok(unresolved(name, u)),
    };
    let eff_status = slot.effective_status(proc::is_alive);
    let running = eff_status == Status::Running;
    if slot.is_moss() && running {
        return Ok(refused(
            name,
            Some(slot),
            "moss",
            super::moss::protected_hint(),
        ));
    }
    if running && end {
        if force {
            if let Err(e) = super::end::end_slot(registry, slot) {
                return Ok(refused(
                    name,
                    Some(slot),
                    "failed",
                    tr!(
                        format!("Couldn't force-end {name}: {e:#}"),
                        format!("没能强制结束 {name}：{e:#}")
                    ),
                ));
            }
        } else if let Some(no) = end_idle(registry, name, slot) {
            return Ok(no);
        }
    } else if running {
        return Ok(refused(
            name,
            Some(slot),
            "running",
            tr!(
                format!("{name} is still running; end it first, then archive it."),
                format!("{name} 还在运行；先结束它，再归档。")
            ),
        ));
    }
    if !running && eff_status == Status::Interrupted && force {
        let _ = registry.close_by_user(&slot.slot_id, now_ms());
    }
    if slot.is_moss() {
        registry.archive_superseded_moss(
            std::slice::from_ref(&slot.slot_id),
            "you",
            &|s| s.effective_status(proc::is_alive) == Status::Running,
            now_ms(),
        )?;
    } else {
        registry.archive(
            std::slice::from_ref(&slot.slot_id),
            "you",
            // Ended just now on purpose: its process is gone.
            &|s| !(end && running) && s.effective_status(proc::is_alive) == Status::Running,
            now_ms(),
        )?;
    }
    let _ = moss_core::moss::grants::GrantStore::revoke_all_for_slot(
        &store_dir::state_dir(),
        &slot.slot_id,
    );
    let final_status = if (running && end) || (eff_status == Status::Interrupted && force) {
        Status::Closed.as_str().to_string()
    } else {
        eff_status.as_str().to_string()
    };
    Ok(Outcome {
        name: name.to_string(),
        slot_id: Some(slot.slot_id.clone()),
        session_id: Some(slot.session_id.clone()),
        status: Some(final_status),
        archived: true,
        result: "archived",
        reason: None,
        candidates: Vec::new(),
        message: tr!(
            format!("Archived {name}. `cc-moss unarchive {name}` brings it back."),
            format!("已归档 {name}。`cc-moss unarchive {name}` 可以拿回来。")
        ),
    })
}

/// Safely end (if idle & `end == true`, or forcefully if `end && force`) and
/// archive a single session target. Reused by `cc-moss team handoff`.
pub(crate) fn archive_one_with_force(target: &str, end: bool, force: bool) -> Result<Outcome> {
    let registry = Registry::open(&store_dir::registry_path())?;
    let slots = registry.slots()?;
    archive_item(&registry, &slots, target, end, force)
}

/// Safely end (if idle & `end == true`) and archive a single session target.
#[allow(dead_code)]
pub(crate) fn archive_one(target: &str, end: bool) -> Result<Outcome> {
    archive_one_with_force(target, end, false)
}

/// `cc-moss archive <name>… [--end [--force]] [--json]`. False when one was refused.
/// With `end`, a running session that is idle is ended first (or forcefully when
/// `force` is set, e.g. for compact-hung sessions) and then archived.
pub fn archive(names: &[String], end: bool, force: bool, as_json: bool) -> Result<bool> {
    let registry = Registry::open(&store_dir::registry_path())?;
    let slots = registry.slots()?;
    let mut outcomes = Vec::new();
    for name in names {
        outcomes.push(archive_item(&registry, &slots, name, end, force)?);
    }
    print(&outcomes, as_json)
}

/// End a running session that is idle, the way `adopt` asks one to quit,
/// and record it as closed by the user (no "dropped" news). Its tmux
/// session goes with it when Claude Code was the pane's program; a shell
/// holding it stays. The refusal, if it can't.
fn end_idle(registry: &Registry, name: &str, slot: &Slot) -> Option<Outcome> {
    if is_busy(slot) {
        return Some(refused(
            name,
            Some(slot),
            "busy",
            tr!(
                format!("{name} is working or waiting for you; archive it when it's idle."),
                format!("{name} 正在干活或在等你；等它闲下来再归档。")
            ),
        ));
    }
    let failed = |why: String| {
        Some(refused(
            name,
            Some(slot),
            "failed",
            tr!(
                format!("Couldn't end {name}: {why}"),
                format!("没能结束 {name}：{why}")
            ),
        ))
    };
    let Some(pid) = slot.pid else {
        return failed("cc-moss doesn't know its process".into());
    };
    let identity = match super::process_identity::verify(registry, slot) {
        Ok(identity) => identity,
        Err(error) => return failed(error.to_string()),
    };
    let claimed_at = now_ms();
    match registry.claim_restore(slot, claimed_at) {
        Ok(true) => {}
        Ok(false) => return failed("another operation changed or claimed the session".into()),
        Err(error) => return failed(error.to_string()),
    }
    if let Err(error) = identity.recheck(registry, slot) {
        let _ = registry.clear_restore_claim(slot, claimed_at);
        return failed(error.to_string());
    }
    // SAFETY: a signal to a pid just checked to be this Claude Code.
    unsafe {
        libc::kill(pid as libc::pid_t, libc::SIGTERM);
    }
    let until = Instant::now() + Duration::from_secs(10);
    while proc::liveness(pid, slot.pid_start.as_deref()) == proc::Liveness::Alive {
        if Instant::now() >= until {
            let _ = registry.clear_restore_claim(slot, claimed_at);
            return failed(tr!("it didn't quit within 10 seconds", "它 10 秒内没有退出").into());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    if !identity.after_exit(registry, slot, claimed_at) {
        let _ = registry.clear_restore_claim(slot, claimed_at);
        return failed("the process owner changed while exiting; nothing was archived".into());
    }
    let closed = registry
        .close_by_user(&slot.slot_id, now_ms())
        .and_then(|()| {
            let _ = moss_core::moss::grants::GrantStore::revoke_all_for_slot(
                &store_dir::state_dir(),
                &slot.slot_id,
            );
            registry.clear_restore_claim(slot, claimed_at).map(|_| ())
        });
    match closed {
        Ok(()) => None,
        Err(e) => failed(format!("{e:#}")),
    }
}

/// In a turn, waiting for the user, or with something typed in its input.
fn is_busy(slot: &Slot) -> bool {
    if super::provider::in_turn(slot) || slot.attention.is_some() {
        return true;
    }
    let Some(handle) = slot.resolved_host_handle() else {
        return false;
    };
    let screen = moss_core::host::AnyHostBackend::for_handle(&handle, Duration::from_secs(3))
        .and_then(|backend| {
            use moss_core::host::HostBackend as _;
            backend.capture(
                &handle,
                moss_core::host::HostCaptureOptions {
                    escape_sequences: true,
                    tail_lines: None,
                },
            )
        });
    match screen {
        Ok(text) => moss_core::moss::inbox::input_has_text(&text),
        // Can't look: not sure it's idle.
        Err(_) => true,
    }
}

/// `cc-moss unarchive <name>… [--json]`. False when one was refused.
pub fn unarchive(names: &[String], as_json: bool) -> Result<bool> {
    let registry = Registry::open(&store_dir::registry_path())?;
    let slots = registry.slots()?;
    let mut outcomes = Vec::new();
    for name in names {
        // An archived session is the one meant when a name is shared.
        let archived: Vec<Slot> = slots.iter().filter(|s| s.is_archived()).cloned().collect();
        let slot = match super::resolve(&archived, name)
            .map_err(|_| ())
            .or_else(|_| super::resolve_item(&slots, name))
        {
            Ok(s) => s,
            Err(u) => {
                outcomes.push(unresolved(name, u));
                continue;
            }
        };
        registry.unarchive(std::slice::from_ref(&slot.slot_id), "you", now_ms())?;
        let post_status = registry
            .slots()
            .ok()
            .and_then(|rows| rows.into_iter().find(|s| s.slot_id == slot.slot_id))
            .map(|s| s.effective_status(proc::is_alive).as_str().to_string())
            .unwrap_or_else(|| {
                let st = slot.effective_status(proc::is_alive);
                if st == Status::Closed {
                    Status::Interrupted.as_str().to_string()
                } else {
                    st.as_str().to_string()
                }
            });
        outcomes.push(Outcome {
            name: name.clone(),
            slot_id: Some(slot.slot_id.clone()),
            session_id: Some(slot.session_id.clone()),
            status: Some(post_status),
            archived: false,
            result: "unarchived",
            reason: None,
            candidates: Vec::new(),
            message: tr!(
                format!("{name} is back in the list."),
                format!("{name} 回到列表里了。")
            ),
        });
    }
    print(&outcomes, as_json)
}

// ---------------------------------------------------------------- auto

/// Archive what was idle longer than `days` (0: nothing). The slot ids
/// archived; one `archived {count, by: "auto"}` event when there were any.
pub fn archive_idle(registry: &Registry, days: u32, now_ms: i64) -> Result<Vec<String>> {
    let rows: Vec<(Status, Slot)> = registry
        .slots()?
        .into_iter()
        .map(|s| (s.effective_status(proc::is_alive), s))
        .collect();
    let idle = moss_core::archive::idle(&rows, now_ms, days);
    if idle.is_empty() {
        return Ok(idle);
    }
    registry.archive(
        &idle,
        "auto",
        &|s| s.effective_status(proc::is_alive) == Status::Running,
        now_ms,
    )
}

/// The daemon's daily tidy-up: once a local day (and right after the
/// daemon starts), archive sessions idle past `[sessions]
/// archive_after_days`.
pub struct Tidy {
    state: PathBuf,
    next: Instant,
}

/// How often the daemon looks whether today's tidy-up is done.
const TIDY_EVERY: Duration = Duration::from_secs(30);

impl Tidy {
    pub fn new(state: &Path) -> Tidy {
        Tidy {
            state: state.to_path_buf(),
            next: Instant::now(),
        }
    }

    /// `<state>/daemon/archive-day.txt`: the local date of the last tidy-up.
    fn stamp(&self) -> PathBuf {
        moss_core::daemon::Paths::new(&self.state)
            .dir
            .join("archive-day.txt")
    }

    pub fn tick(&mut self, now: Instant, log: &dyn Fn(&str)) {
        if now < self.next {
            return;
        }
        self.next = now + TIDY_EVERY;
        let today = super::checkup::today();
        let last = std::fs::read_to_string(self.stamp()).unwrap_or_default();
        if last.trim() == today {
            return;
        }
        let db = self.state.join("registry.db");
        if !db.exists() {
            return;
        }
        let days = match Config::load() {
            Ok(c) => c.sessions.archive_after_days,
            Err(e) => {
                log(&format!(
                    "archive: cannot read config.toml ({e:#}); trying later"
                ));
                return;
            }
        };
        match Registry::open(&db).and_then(|r| archive_idle(&r, days, now_ms())) {
            Ok(done) => {
                for slot_id in &done {
                    let _ = moss_core::moss::grants::GrantStore::revoke_all_for_slot(
                        &self.state,
                        slot_id,
                    );
                }
                if !done.is_empty() {
                    log(&format!(
                        "archive: archived {} session(s) idle over {days} days",
                        done.len()
                    ));
                }
                if let Err(e) =
                    moss_core::moss::home::write_if_changed(&self.stamp(), &format!("{today}\n"))
                {
                    log(&format!("archive: error: noting today's tidy-up: {e}"));
                }
            }
            Err(e) => log(&format!("archive: error: {e:#}")),
        }
    }
}

// ---------------------------------------------------------------- purge

/// What a purge did to one session.
#[derive(Debug, Default)]
pub struct Purged {
    /// Slot ids removed from the registry.
    pub removed: Vec<String>,
    /// Transcripts now in the Trash.
    pub trashed: Vec<PathBuf>,
    /// Slot ids left alone, with why.
    pub kept: Vec<(String, String)>,
}

/// Forget the archived sessions `slot_ids` for good: each one's own
/// transcripts go to `trash` first (moved, never deleted), then its
/// records. A session whose transcript could not be moved keeps its
/// records, so nothing is lost without a trace. Sessions that are not
/// archived, or run again, are left alone.
/// Where purged transcripts go, and where they may come from.
pub struct Disposal {
    pub trash: Trash,
    /// Claude Code's folders: only a transcript in one of their `projects/`
    /// goes to the Trash.
    pub claude_dirs: Vec<PathBuf>,
}

impl Disposal {
    /// This user's Trash, and Claude Code's folders: `[claude] config_dir`
    /// or `CLAUDE_CONFIG_DIR`, and `~/.claude`.
    pub fn current() -> Option<Disposal> {
        let trash = Trash::current()?;
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let claude_dirs = super::moss::config_dir()
            .into_iter()
            .chain(home.map(|h| h.join(".claude")))
            .collect();
        Some(Disposal { trash, claude_dirs })
    }

    /// Whether `path` is a transcript Claude Code wrote for one of
    /// `session_ids`: `<claude folder>/projects/…/<session id>.jsonl`. Why
    /// not, otherwise.
    fn may_take(&self, path: &Path, session_ids: &[String]) -> Result<(), String> {
        let named = path.extension().is_some_and(|e| e == "jsonl")
            && path
                .file_stem()
                .and_then(|s| s.to_str())
                .is_some_and(|stem| session_ids.iter().any(|id| id == stem));
        if !named {
            return Err("its transcript isn't named after the session".into());
        }
        let Some(parent) = path.parent().and_then(|p| std::fs::canonicalize(p).ok()) else {
            return Err("its transcript's folder can't be found".into());
        };
        let inside = self.claude_dirs.iter().any(|d| {
            std::fs::canonicalize(d.join("projects"))
                .is_ok_and(|projects| parent.starts_with(projects))
        });
        if !inside {
            return Err("its transcript isn't where Claude Code keeps transcripts".into());
        }
        Ok(())
    }
}

pub fn purge(registry: &Registry, slot_ids: &[String], bin: &Disposal) -> Result<Purged> {
    let slots = registry.slots()?;
    let mut out = Purged::default();
    // First the sessions that really go; only those may take a transcript
    // with them (one a kept session shares stays).
    let mut going: Vec<String> = Vec::new();
    for id in slot_ids {
        let Some(slot) = slots.iter().find(|s| &s.slot_id == id) else {
            out.kept
                .push((id.clone(), "it is not in the records".into()));
            continue;
        };
        if !slot.is_archived() || slot.is_moss() {
            out.kept.push((id.clone(), "it is not archived".into()));
            continue;
        }
        if slot.effective_status(proc::is_alive) == Status::Running {
            out.kept.push((id.clone(), "it is running again".into()));
            continue;
        }
        going.push(id.clone());
    }
    let mut ready: Vec<String> = Vec::new();
    for id in &going {
        let mut moved_all = true;
        let session_ids: Vec<String> = slots
            .iter()
            .find(|s| &s.slot_id == id)
            .map(|s| {
                std::iter::once(s.session_id.clone())
                    .chain(s.session_ids.iter().cloned())
                    .collect()
            })
            .unwrap_or_default();
        for path in registry.own_transcripts(id, &going)? {
            let path = Path::new(&path);
            if let Err(why) = bin.may_take(path, &session_ids) {
                // A file that isn't there is nothing to keep.
                if path.exists() {
                    moved_all = false;
                    out.kept.push((id.clone(), why));
                    break;
                }
                continue;
            }
            // Looked at again right before: one that runs again keeps all.
            let again = registry
                .slots()?
                .into_iter()
                .find(|s| &s.slot_id == id)
                .is_some_and(|s| s.effective_status(proc::is_alive) == Status::Running);
            if again {
                moved_all = false;
                out.kept.push((id.clone(), "it is running again".into()));
                break;
            }
            match bin.trash.put(path) {
                Ok(to) => out.trashed.push(to),
                // Already gone: nothing to keep.
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => {
                    moved_all = false;
                    out.kept.push((
                        id.clone(),
                        format!("its transcript could not go to the Trash: {e}"),
                    ));
                    break;
                }
            }
        }
        if moved_all {
            ready.push(id.clone());
        }
    }
    out.removed = registry.purge(&ready)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use moss_core::event::{Context, Event, StartSource};

    fn start(r: &mut Registry, sid: &str, transcript: &Path, at: i64) -> String {
        let ctx = Context {
            pid: None,
            pid_start: None,
            tmux: None,
            launch_args: None,
            provider: None,
            now_ms: at,
        };
        r.apply(
            &Event::Start {
                source: StartSource::Startup,
                session_id: sid.into(),
                cwd: "/work".into(),
                title: Some(sid.into()),
                transcript_path: Some(transcript.to_string_lossy().into_owned()),
            },
            &ctx,
        )
        .unwrap();
        r.slots()
            .unwrap()
            .into_iter()
            .find(|s| s.session_id == sid)
            .unwrap()
            .slot_id
    }

    fn bin(dir: &Path) -> Disposal {
        Disposal {
            trash: Trash::Folder(dir.join("Trash")),
            claude_dirs: vec![dir.join("claude")],
        }
    }

    #[test]
    fn purge_takes_only_claude_codes_own_transcripts() {
        let dir = tempfile::tempdir().unwrap();
        let mut r = Registry::open(&dir.path().join("state/registry.db")).unwrap();
        // Recorded as the transcript: a file of the user's elsewhere, one in
        // the right place under another name, and one that is right.
        let elsewhere = dir.path().join("notes/sa.jsonl");
        let misnamed = dir.path().join("claude/projects/-work/notes.jsonl");
        let right = dir.path().join("claude/projects/-work/sc.jsonl");
        for (sid, path) in [("sa", &elsewhere), ("sb", &misnamed), ("sc", &right)] {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "{}\n").unwrap();
            let id = start(&mut r, sid, path, 1_000);
            let ctx = Context {
                pid: None,
                pid_start: None,
                tmux: None,
                launch_args: None,
                provider: None,
                now_ms: 1_500,
            };
            r.apply(
                &Event::End {
                    session_id: sid.into(),
                    reason: moss_core::event::EndReason::Closed("prompt_input_exit".into()),
                },
                &ctx,
            )
            .unwrap();
            r.archive(std::slice::from_ref(&id), "you", &|_| false, 2_000)
                .unwrap();
        }
        let ids: Vec<String> = r.slots().unwrap().into_iter().map(|s| s.slot_id).collect();
        let done = purge(&r, &ids, &bin(dir.path())).unwrap();
        assert_eq!(done.removed.len(), 1, "{:?}", done.kept);
        assert_eq!(done.kept.len(), 2);
        assert!(
            elsewhere.exists() && misnamed.exists(),
            "kept where they are"
        );
        assert!(!right.exists());
    }

    #[test]
    fn purge_keeps_a_transcript_a_kept_session_shares() {
        let dir = tempfile::tempdir().unwrap();
        let mut r = Registry::open(&dir.path().join("state/registry.db")).unwrap();
        let projects = dir.path().join("claude/projects/-work");
        std::fs::create_dir_all(&projects).unwrap();
        let transcript = projects.join("shared.jsonl");
        std::fs::write(&transcript, "{}\n").unwrap();
        // Two processes on one conversation: two slots, one session id.
        for (pid, source) in [(100, StartSource::Startup), (200, StartSource::Resume)] {
            let ctx = Context {
                pid: Some(pid),
                pid_start: Some(format!("t{pid}")),
                tmux: None,
                launch_args: None,
                provider: None,
                now_ms: 1_000,
            };
            r.apply_with(
                &Event::Start {
                    source,
                    session_id: "shared".into(),
                    cwd: "/work".into(),
                    title: None,
                    transcript_path: Some(transcript.to_string_lossy().into_owned()),
                },
                &ctx,
                &|_, _| true,
            )
            .unwrap();
        }
        let ids: Vec<String> = r.slots().unwrap().into_iter().map(|s| s.slot_id).collect();
        assert_eq!(ids.len(), 2);
        // Only the first is archived; asked to purge both.
        r.archive(&ids[..1], "you", &|_| false, 2_000).unwrap();
        let done = purge(&r, &ids, &bin(dir.path())).unwrap();
        assert_eq!(done.removed, ids[..1].to_vec());
        assert!(transcript.exists(), "the kept session still uses it");
        assert!(done.trashed.is_empty());
    }

    #[test]
    fn purge_keeps_a_session_whose_transcript_cannot_be_trashed() {
        let dir = tempfile::tempdir().unwrap();
        let mut r = Registry::open(&dir.path().join("state/registry.db")).unwrap();
        // A folder where the transcript should be: not a file, not moved.
        let odd = dir.path().join("claude/projects/-work/odd.jsonl");
        std::fs::create_dir_all(&odd).unwrap();
        let id = start(&mut r, "odd", &odd, 1_000);
        r.archive(std::slice::from_ref(&id), "you", &|_| false, 2_000)
            .unwrap();
        let done = purge(&r, std::slice::from_ref(&id), &bin(dir.path())).unwrap();
        assert!(done.removed.is_empty());
        assert_eq!(done.kept.len(), 1);
        assert!(odd.exists());
        assert_eq!(r.slots().unwrap().len(), 1, "its records stay");
    }

    #[test]
    fn format_json_hoists_single_outcome_and_preserves_multi_array() {
        let single_ok = Outcome {
            name: "worker-a".into(),
            slot_id: Some("01SLOT00000000000000000001".into()),
            session_id: Some("sess-a".into()),
            status: Some("closed".into()),
            archived: true,
            result: "archived",
            reason: None,
            message: "Archived worker-a.".into(),
            candidates: Vec::new(),
        };
        let payload = format_json(std::slice::from_ref(&single_ok));
        assert_eq!(payload["schema"], JSON_SCHEMA);
        assert_eq!(payload["result"], "archived");
        assert_eq!(payload["slot_id"], "01SLOT00000000000000000001");
        assert_eq!(payload["session_id"], "sess-a");
        assert_eq!(payload["name"], "worker-a");
        assert_eq!(payload["status"], "closed");
        assert_eq!(payload["archived"], true);
        assert!(payload.get("reason").is_none());
        assert_eq!(
            payload["results"][0]["slot_id"],
            "01SLOT00000000000000000001"
        );
        assert_eq!(payload["results"][0]["archived"], true);
        assert_eq!(payload["results"][0]["status"], "closed");

        let single_refused = Outcome {
            name: "worker-b".into(),
            slot_id: Some("01SLOT00000000000000000002".into()),
            session_id: Some("sess-b".into()),
            status: Some("running".into()),
            archived: false,
            result: "refused",
            reason: Some("busy"),
            message: "worker-b is working".into(),
            candidates: Vec::new(),
        };
        let refused_payload = format_json(std::slice::from_ref(&single_refused));
        assert_eq!(refused_payload["result"], "refused");
        assert_eq!(refused_payload["reason"], "busy");
        assert_eq!(refused_payload["message"], "worker-b is working");
        assert_eq!(refused_payload["archived"], false);
        assert_eq!(refused_payload["slot_id"], "01SLOT00000000000000000002");

        // Multi-target keeps only `schema` + `results[]` without hoisting ambiguous top-level fields.
        let multi_payload = format_json(&[single_ok, single_refused]);
        assert_eq!(multi_payload["schema"], JSON_SCHEMA);
        assert_eq!(multi_payload["results"].as_array().unwrap().len(), 2);
        assert!(multi_payload.get("result").is_none());
        assert!(multi_payload.get("slot_id").is_none());
        assert!(multi_payload.get("archived").is_none());
    }

    #[test]
    fn archive_item_refuses_running_moss_and_archives_dead_moss() {
        let dir = tempfile::tempdir().unwrap();
        let mut r = Registry::open(&dir.path().join("state/registry.db")).unwrap();

        // Running Moss bound to this live test process.
        let live_pid = std::process::id();
        let live_start = proc::start_time(live_pid);
        let live_ctx = Context {
            pid: Some(live_pid),
            pid_start: live_start,
            tmux: None,
            launch_args: None,
            provider: None,
            now_ms: 1_000,
        };
        r.apply_with(
            &Event::Start {
                source: StartSource::Startup,
                session_id: "moss-running".into(),
                cwd: "/work".into(),
                title: Some("moss-running".into()),
                transcript_path: None,
            },
            &live_ctx,
            &|_, _| true,
        )
        .unwrap();

        // Dead interrupted Moss bound to an exited child PID.
        let mut child = std::process::Command::new("true").spawn().unwrap();
        let dead_pid = child.id();
        child.wait().unwrap();
        let dead_ctx = Context {
            pid: Some(dead_pid),
            pid_start: Some("1970-01-01-dead".into()),
            tmux: None,
            launch_args: None,
            provider: None,
            now_ms: 1_500,
        };
        r.apply_with(
            &Event::Start {
                source: StartSource::Startup,
                session_id: "moss-interrupted".into(),
                cwd: "/work".into(),
                title: Some("moss-interrupted".into()),
                transcript_path: None,
            },
            &dead_ctx,
            &|_, _| true,
        )
        .unwrap();

        // Dead closed Moss slot.
        let closed_ctx = Context {
            pid: None,
            pid_start: None,
            tmux: None,
            launch_args: None,
            provider: None,
            now_ms: 2_000,
        };
        r.apply_with(
            &Event::Start {
                source: StartSource::Startup,
                session_id: "moss-closed".into(),
                cwd: "/work".into(),
                title: Some("moss-closed".into()),
                transcript_path: None,
            },
            &closed_ctx,
            &|_, _| true,
        )
        .unwrap();
        r.apply(
            &Event::End {
                session_id: "moss-closed".into(),
                reason: moss_core::event::EndReason::Closed("moss-restarted".into()),
            },
            &Context {
                now_ms: 2_500,
                ..closed_ctx
            },
        )
        .unwrap();

        let slot_id_of = |reg: &Registry, sid: &str| {
            reg.slots()
                .unwrap()
                .into_iter()
                .find(|s| s.session_id == sid)
                .unwrap()
                .slot_id
        };
        let live_id = slot_id_of(&r, "moss-running");
        let interrupted_id = slot_id_of(&r, "moss-interrupted");
        let closed_id = slot_id_of(&r, "moss-closed");
        for id in [&live_id, &interrupted_id, &closed_id] {
            r.set_role(id, moss_core::moss::ROLE).unwrap();
        }

        let slots = r.slots().unwrap();

        // 1. Running Moss MUST still be refused with reason "moss".
        let refused_live = archive_item(&r, &slots, &live_id, false, false).unwrap();
        assert_eq!(refused_live.result, "refused");
        assert_eq!(refused_live.reason, Some("moss"));
        assert!(!refused_live.archived);

        // 2. Dead interrupted Moss CAN be archived cleanly and persisted in SQLite.
        let ok_interrupted = archive_item(&r, &slots, &interrupted_id, false, false).unwrap();
        assert_eq!(ok_interrupted.result, "archived");
        assert!(ok_interrupted.archived);
        assert_eq!(ok_interrupted.status.as_deref(), Some("interrupted"));

        // 3. Dead closed Moss CAN be archived cleanly and persisted in SQLite.
        let ok_closed = archive_item(&r, &slots, &closed_id, false, false).unwrap();
        assert_eq!(ok_closed.result, "archived");
        assert!(ok_closed.archived);
        assert_eq!(ok_closed.status.as_deref(), Some("closed"));

        let after: std::collections::HashMap<_, _> = r
            .slots()
            .unwrap()
            .into_iter()
            .map(|s| (s.slot_id.clone(), s))
            .collect();
        assert!(
            !after[&live_id].is_archived(),
            "running Moss stays unarchived"
        );
        assert!(
            after[&interrupted_id].is_archived(),
            "dead interrupted Moss must be archived in registry"
        );
        assert!(
            after[&closed_id].is_archived(),
            "dead closed Moss must be archived in registry"
        );
    }
}
