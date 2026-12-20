//! SQLite-backed slot registry.
//!
//! Every hook invocation is a separate short-lived process, so all writes go
//! through one `BEGIN IMMEDIATE` transaction and rely on WAL plus a busy
//! timeout for concurrency.

use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

use anyhow::{Context as _, Result};
use rusqlite::{named_params, params, Connection, OptionalExtension, TransactionBehavior};
use ulid::Ulid;

use crate::agent::AgentKind;
use crate::event::{Context, EndReason, Event, SlotHint, StartSource, TmuxLoc};
use crate::host::{BackendKind, HostHandle};
use crate::slot::{Notes, Slot, SlotContextUsage, Status};
use crate::status::ActivityState;
use crate::team::{
    canonical_peer_pair, sanitize_label, LinkKind, TeamLaunchIntent, TeamLink, TeamMember,
    MAX_LABEL_CHARS, MAX_NOTE_CHARS, MOSS_ROOT_ID,
};

/// Generate a canonical 26-character uppercase ULID for a new slot.
pub fn generate_slot_id() -> String {
    Ulid::generate().to_string()
}

const SCHEMA_VERSION: i64 = 2;
/// `needs_you` keeps at most this many characters of the agent's message.
pub const MESSAGE_MAX: usize = 200;
/// Events older than this are pruned when `ls` or the picker opens.
pub const EVENT_RETENTION_MS: i64 = 7 * 24 * 60 * 60 * 1000;
/// What `events` returns without `--since`.
pub const RECENT_EVENTS: usize = 50;
/// Writes give up after this long. Hooks have their own timeout (T1.2 sets
/// 10s), and uncontended writes take a few milliseconds; no process is
/// spawned while the lock is held, so waiting this long means a real stall.
pub const BUSY_TIMEOUT: Duration = Duration::from_secs(5);
/// How long a one-time `cc-moss new` org launch intent stays valid before expiring.
pub const TEAM_LAUNCH_INTENT_TTL_MS: i64 = 5 * 60 * 1000;
/// Window after an explicit attention clear (e.g. fast-deny PermissionRequest)
/// during which a racing late `Notification` hook must not re-apply stale attention.
const ATTENTION_CLEAR_GUARD_MS: i64 = 3_000;

/// Liveness check for a recorded process: `(pid, recorded start time)`.
pub type IsAlive<'a> = &'a dyn Fn(u32, Option<&str>) -> bool;

pub struct Registry {
    conn: Connection,
    /// The schema version on disk when it is newer than this binary's.
    newer: Option<i64>,
    /// Touched when this handle closes after changing a row (see
    /// [`CHANGED_FILE`]); none for an in-memory registry.
    stamp: Option<std::path::PathBuf>,
    /// Rows changed by opening (migrations), so they don't count.
    opened_changes: u64,
    /// Opened for Moss: reads only ([`opens_read_only`]).
    read_only: bool,
    /// The slot the last SessionStart applied here created, if it did.
    created: Option<String>,
}

/// Beside the registry: touched whenever a cc-moss process closes the
/// registry after writing to it. The app watches this one file instead of
/// the database, whose SQLite side files come and go on every read.
pub const CHANGED_FILE: &str = "registry.changed";

impl Drop for Registry {
    fn drop(&mut self) {
        if let Some(stamp) = &self.stamp {
            if self.conn.total_changes() > self.opened_changes {
                let _ = std::fs::write(stamp, b"");
            }
        }
    }
}

/// A write was refused because the registry was written by a newer cc-moss,
/// whose rows this version might break.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NewerSchema {
    pub found: i64,
    pub supported: i64,
}

impl std::fmt::Display for NewerSchema {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "the registry was written by a newer cc-moss (schema {}, this one knows {}); upgrade cc-moss",
            self.found, self.supported
        )
    }
}

impl std::error::Error for NewerSchema {}

/// Set by cc-moss's hooks: they run for Moss too (with its role in their
/// environment) and record it, outside its sandbox.
static AS_HOOK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// This process is a cc-moss hook: it writes the registry even for Moss.
pub fn as_hook() {
    AS_HOOK.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// Whether the registry is opened read-only: in Moss's processes (its role
/// in the environment), except cc-moss's own hooks. Moss changes sessions
/// only through `cc-moss moss act`, which the daemon checks.
pub fn opens_read_only(role: Option<&str>, hook: bool) -> bool {
    role == Some(crate::moss::ROLE) && !hook
}

/// What a write says when Moss tries one.
const READ_ONLY: &str =
    "Moss can't change the session records itself; ask through `cc-moss moss act`";

impl Registry {
    pub fn open(path: &Path) -> Result<Self> {
        let role = std::env::var(crate::moss::ROLE_ENV).ok();
        if opens_read_only(
            role.as_deref(),
            AS_HOOK.load(std::sync::atomic::Ordering::Relaxed),
        ) {
            return Self::open_read_only(path);
        }
        if !path.is_absolute() {
            anyhow::bail!(crate::store_dir::NOT_ABSOLUTE);
        }
        if let Some(dir) = path.parent() {
            crate::store_dir::ensure_private_dir(dir)
                .with_context(|| format!("create state dir {}", dir.display()))?;
        }
        let conn =
            Connection::open(path).with_context(|| format!("open registry {}", path.display()))?;
        for suffix in ["", "-wal", "-shm"] {
            let mut file = path.as_os_str().to_owned();
            file.push(suffix);
            crate::store_dir::make_private(Path::new(&file), 0o600);
        }
        conn.busy_timeout(BUSY_TIMEOUT)?;
        enable_wal(&conn)?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        let mut registry = Self::init(conn)?;
        registry.stamp = path.parent().map(|dir| dir.join(CHANGED_FILE));
        registry.opened_changes = registry.conn.total_changes();
        Ok(registry)
    }

    /// For reading only: no directory made, no migration, every write
    /// refused. Fails when there is no registry yet.
    pub fn open_read_only(path: &Path) -> Result<Self> {
        let conn = Connection::open_with_flags(
            path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .with_context(|| format!("open registry {}", path.display()))?;
        conn.busy_timeout(BUSY_TIMEOUT)?;
        conn.pragma_update(None, "query_only", true)?;
        let version: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
        Ok(Registry {
            conn,
            newer: (version > SCHEMA_VERSION).then_some(version),
            stamp: None,
            opened_changes: 0,
            read_only: true,
            created: None,
        })
    }

    /// Opened for reading only (for Moss).
    pub fn read_only(&self) -> bool {
        self.read_only
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(mut conn: Connection) -> Result<Self> {
        let version: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if version > SCHEMA_VERSION {
            // Read what we can, write nothing: a newer schema may have
            // invariants this version does not know. SQLite enforces it too.
            conn.pragma_update(None, "query_only", true)?;
            return Ok(Registry {
                conn,
                newer: Some(version),
                stamp: None,
                opened_changes: 0,
                read_only: false,
                created: None,
            });
        }
        migrate(&mut conn)?;
        ensure_columns(&conn)?;
        Ok(Registry {
            conn,
            newer: None,
            stamp: None,
            opened_changes: 0,
            read_only: false,
            created: None,
        })
    }

    /// The on-disk schema version when a newer cc-moss wrote this registry.
    /// Such a registry is opened read-only; every write fails with
    /// [`NewerSchema`].
    pub fn newer_schema(&self) -> Option<i64> {
        self.newer
    }

    /// Liveness of every other process running a slot that has used
    /// `session_id`: the only owners `apply_with` may need to check.
    fn prefetch_liveness(
        &self,
        session_id: &str,
        ctx: &Context,
        is_alive: IsAlive,
    ) -> Result<Vec<(u32, Option<String>, bool)>> {
        let mut stmt = self.conn.prepare(&sql(
            "SELECT DISTINCT pid, pid_start FROM slots
              WHERE status = 'running' AND pid IS NOT NULL AND NOT COALESCE({SAME}, 0)
                AND (session_id = :sid
                     OR slot_id IN (SELECT slot_id FROM slot_sessions WHERE session_id = :sid))",
        ))?;
        let owners = stmt
            .query_map(
                named_params! {":sid": session_id, ":pid": ctx.pid, ":pid_start": ctx.pid_start},
                |r| Ok((r.get::<_, u32>(0)?, r.get::<_, Option<String>>(1)?)),
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(owners
            .into_iter()
            .map(|(pid, start)| {
                let alive = is_alive(pid, start.as_deref());
                (pid, start, alive)
            })
            .collect())
    }

    /// The connection for a write, refused on a newer schema.
    fn write(&self) -> Result<&Connection> {
        if self.read_only {
            anyhow::bail!(READ_ONLY);
        }
        match self.newer {
            Some(found) => Err(NewerSchema {
                found,
                supported: SCHEMA_VERSION,
            }
            .into()),
            None => Ok(&self.conn),
        }
    }

    /// A write transaction that takes the lock up front, so a read inside it
    /// cannot leave it unable to write under a concurrent hook.
    fn write_tx(&self) -> Result<rusqlite::Transaction<'_>> {
        Ok(rusqlite::Transaction::new_unchecked(
            self.write()?,
            TransactionBehavior::Immediate,
        )?)
    }

    /// Apply one event for Claude Code, treating every other recorded process as dead.
    /// Convenient for tests; the hook uses [`Registry::apply_with`] or [`Registry::apply_for_with`].
    pub fn apply(&mut self, event: &Event, ctx: &Context) -> Result<()> {
        self.apply_for(AgentKind::Claude, event, ctx)
    }

    /// Apply one event for Claude Code. Events for sessions we never saw are ignored.
    pub fn apply_with(&mut self, event: &Event, ctx: &Context, is_alive: IsAlive) -> Result<()> {
        self.apply_for_with_hint(AgentKind::Claude, event, ctx, is_alive, None)
    }

    /// Apply one event for Claude Code with an optional [`SlotHint`] captured from
    /// `CC_MOSS_SLOT_ID` / `CC_MOSS_SESSION_ID` on `SessionStart`.
    pub fn apply_with_hint(
        &mut self,
        event: &Event,
        ctx: &Context,
        is_alive: IsAlive,
        hint: Option<&SlotHint>,
    ) -> Result<()> {
        self.apply_for_with_hint(AgentKind::Claude, event, ctx, is_alive, hint)
    }

    /// Only a freshly OS-verified hook may provide an explicit process origin (Claude Code).
    pub fn apply_verified(
        &mut self,
        event: &Event,
        ctx: &Context,
        is_alive: IsAlive,
        origin: &str,
    ) -> Result<()> {
        self.apply_for_verified(AgentKind::Claude, event, ctx, is_alive, origin)
    }

    /// Like [`Registry::apply_verified`], forwarding an optional [`SlotHint`].
    pub fn apply_verified_with_hint(
        &mut self,
        event: &Event,
        ctx: &Context,
        is_alive: IsAlive,
        origin: &str,
        hint: Option<&SlotHint>,
    ) -> Result<()> {
        self.apply_observed(AgentKind::Claude, event, ctx, is_alive, Some(origin), hint)
    }

    /// Apply one event for `agent`, treating every other recorded process as dead.
    pub fn apply_for(&mut self, agent: AgentKind, event: &Event, ctx: &Context) -> Result<()> {
        self.apply_for_with_hint(agent, event, ctx, &|_, _| false, None)
    }

    /// Apply one event for `agent`. Events for sessions we never saw are ignored.
    pub fn apply_for_with(
        &mut self,
        agent: AgentKind,
        event: &Event,
        ctx: &Context,
        is_alive: IsAlive,
    ) -> Result<()> {
        self.apply_for_with_hint(agent, event, ctx, is_alive, None)
    }

    /// Apply one event for `agent` with an optional [`SlotHint`] on `SessionStart`.
    pub fn apply_for_with_hint(
        &mut self,
        agent: AgentKind,
        event: &Event,
        ctx: &Context,
        is_alive: IsAlive,
        hint: Option<&SlotHint>,
    ) -> Result<()> {
        self.apply_observed(agent, event, ctx, is_alive, None, hint)
    }

    /// Only a freshly OS-verified hook may provide an explicit process origin.
    pub fn apply_for_verified(
        &mut self,
        agent: AgentKind,
        event: &Event,
        ctx: &Context,
        is_alive: IsAlive,
        origin: &str,
    ) -> Result<()> {
        self.apply_observed(agent, event, ctx, is_alive, Some(origin), None)
    }

    /// Apply an `agy` `PreInvocation(invocationNum=0)` prompt, registering the
    /// slot as a resumed `AgentKind::Agy` session first if it has not been seen
    /// yet and `cwd` is known (`agy --conversation <id>` never emits
    /// `SessionStart`).
    pub fn apply_agy_prompt_or_resume(
        &mut self,
        session_id: &str,
        cwd: Option<&str>,
        transcript_path: Option<&str>,
        prompt: Option<&str>,
        ctx: &Context,
        is_alive: IsAlive,
    ) -> Result<()> {
        self.write()?;
        let has_slot = current_slot(&self.conn, session_id, ctx)?.is_some();
        if !has_slot {
            if let Some(cwd) = cwd.filter(|c| !c.is_empty()) {
                let start = Event::Start {
                    source: StartSource::Resume,
                    session_id: session_id.to_string(),
                    cwd: cwd.to_string(),
                    title: None,
                    transcript_path: transcript_path.filter(|p| !p.is_empty()).map(String::from),
                };
                self.apply_for_with(AgentKind::Agy, &start, ctx, is_alive)?;
            }
        }
        let prompt_event = Event::Prompt {
            session_id: session_id.to_string(),
            title: None,
            prompt: prompt.map(String::from),
        };
        self.apply_for_with(AgentKind::Agy, &prompt_event, ctx, is_alive)
    }

    fn apply_observed(
        &mut self,
        agent: AgentKind,
        event: &Event,
        ctx: &Context,
        is_alive: IsAlive,
        origin: Option<&str>,
        hint: Option<&SlotHint>,
    ) -> Result<()> {
        self.write()?;
        if let Event::ToolDone { session_id } = event {
            // Runs after every tool call: read one row, write only when a
            // mark is there to clear, and check no process.
            return self.clear_attention_of(session_id);
        }
        // A liveness check spawns `ps`; doing it under the write lock would
        // make concurrent hooks wait on it and possibly drop their events.
        // So check every process the event could be compared with first,
        // and answer from that inside the lock. Only a row that changed in
        // between is checked under the lock.
        let known = self.prefetch_liveness(event.session_id(), ctx, is_alive)?;
        let cached = |pid: u32, start: Option<&str>| match known
            .iter()
            .find(|(p, s, _)| *p == pid && s.as_deref() == start)
        {
            Some((_, _, alive)) => *alive,
            None => is_alive(pid, start),
        };
        let is_alive: IsAlive = &cached;
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let binding_before = crate::process_binding::before(&tx, ctx)?;
        match event {
            Event::Start {
                source,
                session_id,
                cwd,
                title,
                transcript_path,
            } => {
                let existing = match source {
                    // Same process, new id: rotate the id inside this process's slot.
                    StartSource::Clear | StartSource::Compact => {
                        match running_slot_of_process(&tx, ctx)? {
                            Some(id) => Some(id),
                            None => slot_by_session(&tx, session_id, ctx)?,
                        }
                    }
                    StartSource::Startup | StartSource::Resume => {
                        match slot_by_session(&tx, session_id, ctx)? {
                            // The id belongs to a slot whose own process is still
                            // alive: this is a second process on the same
                            // conversation. Give it its own slot instead of
                            // stealing the live one.
                            Some(id)
                                if owned_by_other_live_process(
                                    &tx,
                                    &id,
                                    ctx,
                                    is_alive,
                                    *source == StartSource::Resume,
                                )? =>
                            {
                                None
                            }
                            other => other,
                        }
                    }
                };
                let created = existing.is_none();
                // `cc-moss restore` launched this one: its `restored` event
                // already says the session is back.
                let restoring = *source == StartSource::Resume && match &existing {
                    Some(id) => tx
                        .query_row(
                            "SELECT restore_started_at IS NOT NULL FROM slots WHERE slot_id = ?1",
                            [id],
                            |r| r.get::<_, bool>(0),
                        )
                        .optional()?
                        .unwrap_or(false),
                    None => false,
                };
                // A session taken up again leaves the archive.
                let was_archived = match &existing {
                    Some(id) => tx
                        .query_row(
                            "SELECT archived_at_ms IS NOT NULL FROM slots WHERE slot_id = ?1",
                            [id],
                            |r| r.get::<_, bool>(0),
                        )
                        .optional()?
                        .unwrap_or(false),
                    None => false,
                };
                // `/clear` and compaction go on in the same process: its
                // folder is still where it started (where `claude --resume`
                // finds the conversation), whatever folder it has moved to.
                let keeps_folder = matches!(source, StartSource::Clear | StartSource::Compact);
                let slot_id = match existing {
                    Some(id) => {
                        tx.execute(
                            "UPDATE slots SET session_id=?2, cwd=CASE WHEN ?7 THEN cwd ELSE ?3 END,
                               pid=COALESCE(?4, pid), pid_start=COALESCE(?5, pid_start),
                               status='running', end_reason=NULL, ended_at=NULL, last_active_at=?6,
                               restore_started_at=NULL, busy=0, attention=NULL,
                               attention_cleared_at_ms=NULL,
                               osc_state=NULL, osc_updated_at=NULL,
                               lost_reported_at=NULL, archived_at_ms=NULL,
                               context_usage_json=CASE WHEN ?7 THEN NULL ELSE context_usage_json END
                             WHERE slot_id=?1",
                            params![
                                id,
                                session_id,
                                cwd,
                                ctx.pid,
                                ctx.pid_start,
                                ctx.now_ms,
                                keeps_folder
                            ],
                        )?;
                        // `/clear` and `/compact` wipe the model's conversation context, so
                        // force re-injection of the moss-team org charter on the next hook.
                        if keeps_folder && has_table(&tx, "team_members")? {
                            tx.execute(
                                "UPDATE team_members SET injected_rev = 0 WHERE slot_id = ?1",
                                [&id],
                            )?;
                        }
                        id
                    }
                    None => {
                        let id = resolve_new_slot_id(&tx, session_id, hint)?;
                        tx.execute(
                            "INSERT INTO slots (slot_id, agent, session_id, cwd, pid, pid_start,
                               status, created_at, last_active_at)
                             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'running', ?7, ?7)",
                            params![
                                id,
                                agent.as_str(),
                                session_id,
                                cwd,
                                ctx.pid,
                                ctx.pid_start,
                                ctx.now_ms
                            ],
                        )?;
                        id
                    }
                };
                if ctx.tmux.is_some() || ctx.pid.is_some() {
                    set_tmux(&tx, &slot_id, ctx.tmux.as_ref())?;
                }
                let started = match source {
                    StartSource::Resume if restoring => None,
                    StartSource::Startup => Some("startup"),
                    StartSource::Resume => Some("resume"),
                    StartSource::Clear | StartSource::Compact => None,
                };
                if let Some(source) = started {
                    let detail = serde_json::json!({ "source": source });
                    record_event(&tx, &slot_id, "started", &detail, ctx.now_ms)?;
                }
                if was_archived {
                    let detail = serde_json::json!({ "by": "resume" });
                    record_event(&tx, &slot_id, "unarchived", &detail, ctx.now_ms)?;
                }
                // A slot born with a name (in the payload, or in a transcript
                // it starts with: a fork's) is numbered like `cc-moss new`;
                // the name is part of `started`.
                let born_with = match title.as_deref().filter(|t| !t.is_empty()) {
                    Some(t) => Some(t.to_string()),
                    None if created => transcript_path
                        .as_deref()
                        .and_then(|p| crate::transcript::last_custom_title(Path::new(p))),
                    None => None,
                };
                match born_with {
                    Some(t) if created => birth_title(&tx, &slot_id, &t)?,
                    Some(t) => take_title(&tx, &slot_id, &t, true, ctx.now_ms)?,
                    None => {}
                }
                self.created = created.then(|| slot_id.clone());
                record_session(&tx, &slot_id, session_id, transcript_path.as_deref())?;
                if let Some(args) = &ctx.launch_args {
                    tx.execute(
                        "UPDATE slots SET launch_args=?2 WHERE slot_id=?1",
                        params![slot_id, serde_json::to_string(args)?],
                    )?;
                }
                if let Some(p) = &ctx.provider {
                    tx.execute(
                        "UPDATE slots SET provider_started = ?2, provider_seen_keys = ?3 WHERE slot_id = ?1",
                        params![slot_id, p.started, p.seen_keys],
                    )?;
                }
                // One process runs one conversation: any other slot still marked
                // running for this exact process was switched away from (F11).
                close_other_slots_of_process(&tx, &slot_id, ctx)?;
            }
            Event::Prompt {
                session_id,
                title,
                prompt,
            } => {
                if let Some(id) = current_slot(&tx, session_id, ctx)? {
                    touch_and_repair(&tx, &id, ctx, is_alive)?;
                    let began = tx.execute(
                        "UPDATE slots SET busy = 1 WHERE slot_id = ?1 AND busy = 0",
                        [&id],
                    )?;
                    if began == 1 {
                        record_event(&tx, &id, "working", &empty(), ctx.now_ms)?;
                    }
                    clear_attention(&tx, &id)?;
                    tx.execute(
                        "UPDATE slots SET attention_cleared_at_ms = NULL WHERE slot_id = ?1 AND attention_cleared_at_ms IS NOT NULL",
                        [&id],
                    )?;
                    if let Some(preview) = prompt.as_deref().and_then(preview) {
                        tx.execute(
                            "UPDATE slots SET last_prompt = ?2 WHERE slot_id = ?1",
                            params![id, preview],
                        )?;
                    }
                    if let Some(t) = title.as_deref().filter(|t| !t.is_empty()) {
                        take_title(&tx, &id, t, true, ctx.now_ms)?;
                    }
                }
            }
            Event::Stop { session_id } => {
                if let Some(id) = current_slot(&tx, session_id, ctx)? {
                    touch_and_repair(&tx, &id, ctx, is_alive)?;
                    let done = tx.execute(
                        "UPDATE slots SET busy = 0 WHERE slot_id = ?1 AND busy = 1",
                        [&id],
                    )?;
                    if done == 1 {
                        record_event(&tx, &id, "finished", &empty(), ctx.now_ms)?;
                    }
                    clear_attention(&tx, &id)?;
                }
            }
            Event::End { session_id, reason } => {
                // Only the slot's current id may end it; a late End for a
                // pre-/clear id must not close the live process.
                if let Some(id) = current_slot(&tx, session_id, ctx)? {
                    // A late SessionEnd from a process the session has since
                    // left (resumed elsewhere) ends nothing: the new one runs.
                    let recorded: Option<(Option<u32>, Option<String>)> = tx
                        .query_row(
                            "SELECT pid, pid_start FROM slots WHERE slot_id = ?1",
                            [&id],
                            |r| Ok((r.get(0)?, r.get(1)?)),
                        )
                        .optional()?;
                    let other_process = match (recorded, ctx.pid) {
                        (Some((Some(pid), start)), Some(caller)) => {
                            pid != caller
                                || matches!((&start, &ctx.pid_start), (Some(a), Some(b)) if a != b)
                        }
                        _ => false,
                    };
                    if other_process {
                        tx.commit()?;
                        return Ok(());
                    }
                    tx.execute(
                        "UPDATE slots SET busy = 0, osc_state = NULL, osc_updated_at = NULL WHERE slot_id = ?1",
                        [&id],
                    )?;
                    clear_attention(&tx, &id)?;
                    let (status, raw) = match reason {
                        EndReason::Clear => {
                            tx.execute(
                                "INSERT INTO api_results(slot_id,session_id,path,generation,stamp,position,failure,cleared)
                                 SELECT s.slot_id,s.session_id,ss.transcript_path,'','',-1,NULL,1
                                 FROM slots s JOIN slot_sessions ss ON ss.slot_id=s.slot_id AND ss.session_id=s.session_id
                                 WHERE s.slot_id=?1 AND ss.transcript_path IS NOT NULL
                                 ON CONFLICT(slot_id) DO UPDATE SET session_id=excluded.session_id,
                                 path=excluded.path,failure=NULL,model_evidence=NULL,cleared=1",
                                [&id],
                            )?;
                            (None, None)
                        }
                        EndReason::Closed(r) => (Some(Status::Closed), Some(r)),
                        // One that never heard a word from you is just over.
                        EndReason::Abnormal(r) if silent(&tx, &id, ctx.now_ms)? => {
                            (Some(Status::Closed), Some(r))
                        }
                        EndReason::Abnormal(r) => (Some(Status::Interrupted), Some(r)),
                    };
                    let silently = matches!(reason, EndReason::Abnormal(_));
                    if let Some(status) = status {
                        // `cc-moss restart` (or restore) ended it on purpose
                        // and brings it back right away: keep the slot
                        // recoverable (`Interrupted`) instead of locking it
                        // in `Closed`, and emit no ended/interrupted event.
                        let restarting = tx
                            .query_row(
                                "SELECT restore_started_at FROM slots WHERE slot_id = ?1",
                                [&id],
                                |r| r.get::<_, Option<i64>>(0),
                            )?
                            .is_some_and(|t| ctx.now_ms - t < crate::restore::PENDING_WINDOW_MS);
                        // Preserve `Status::Closed` for in-process `/resume` ownership transfers
                        // (`process_binding` requires `status='closed' AND end_reason='resume'`).
                        // For all other restart-triggered exits, keep the slot recoverable
                        // (`Interrupted`) so an aborted restart never locks it in `Closed`.
                        let is_resume_transfer = raw.map(String::as_str) == Some("resume");
                        let effective_status =
                            if restarting && status == Status::Closed && !is_resume_transfer {
                                Status::Interrupted
                            } else {
                                status
                            };
                        // A slot the user closed stays closed: killing its tmux
                        // session makes claude report SessionEnd(other) afterwards.
                        let changed = tx.execute(
                            "UPDATE slots SET status=?2, end_reason=?3, ended_at=?4
                             WHERE slot_id=?1 AND status <> 'closed'",
                            params![id, effective_status.as_str(), raw, ctx.now_ms],
                        )?;
                        let detail = if silently && effective_status == Status::Closed {
                            serde_json::json!({ "reason": raw, "silent": true })
                        } else {
                            serde_json::json!({ "reason": raw })
                        };
                        if changed == 1 && !restarting {
                            if effective_status == Status::Closed {
                                record_event(&tx, &id, "ended", &detail, ctx.now_ms)?;
                            } else {
                                record_interrupted(&tx, &id, &detail, ctx.now_ms)?;
                            }
                        }
                    }
                }
            }
            Event::Attention {
                session_id,
                reason,
                message,
            } => {
                if let Some(id) = current_slot(&tx, session_id, ctx)? {
                    let cleared_at: Option<i64> = tx
                        .query_row(
                            "SELECT attention_cleared_at_ms FROM slots WHERE slot_id = ?1",
                            [&id],
                            |r| r.get(0),
                        )
                        .optional()?
                        .flatten();
                    let suppressed = cleared_at.is_some_and(|t| {
                        ctx.now_ms <= t || ctx.now_ms.saturating_sub(t) <= ATTENTION_CLEAR_GUARD_MS
                    });
                    if !suppressed {
                        tx.execute(
                            "UPDATE slots SET attention = ?2 WHERE slot_id = ?1",
                            params![id, reason.as_str()],
                        )?;
                        let message = message.as_deref().map(truncate_message);
                        let detail =
                            serde_json::json!({ "reason": reason.as_str(), "message": message });
                        record_event(&tx, &id, "needs_you", &detail, ctx.now_ms)?;
                    }
                }
            }
            // Handled before the transaction.
            Event::ToolDone { .. } => {}
        }
        crate::process_binding::after(&tx, event, ctx, origin, binding_before)?;
        tx.commit()?;
        Ok(())
    }

    /// Read owner and durable binding in one SQLite read snapshot.
    pub fn process_binding(
        &self,
        slot: &Slot,
    ) -> Result<Option<crate::process_binding::ProcessBinding>> {
        let tx = self.conn.unchecked_transaction()?;
        let binding = crate::process_binding::verified_for(&tx, slot)?;
        tx.commit()?;
        Ok(binding)
    }

    /// Current owner and optional binding in one read transaction. The raw
    /// generation remains visible after invalidation so operation tokens cannot
    /// silently cross a newly authorized generation.
    pub fn operation_identity(
        &self,
        slot: &Slot,
    ) -> Result<
        Option<(
            Option<crate::process_binding::ProcessBinding>,
            Option<crate::process_binding::ProcessBinding>,
        )>,
    > {
        let Some((pid, start)) = slot
            .pid
            .zip(slot.pid_start.as_deref().filter(|s| !s.is_empty()))
        else {
            return Ok(None);
        };
        let tx = self.conn.unchecked_transaction()?;
        let count: i64 = tx.query_row(
            "SELECT count(*) FROM slots WHERE pid=?1 AND pid_start=?2 AND status='running'",
            params![pid, start],
            |r| r.get(0),
        )?;
        let current=tx.prepare("SELECT 1 FROM slots WHERE slot_id=?1 AND pid=?2 AND pid_start=?3 AND session_id=?4 AND status='running' AND tmux_socket IS ?5 AND tmux_pane IS ?6")?.exists(params![slot.slot_id,pid,start,slot.session_id,slot.tmux.as_ref().map(|t|&t.socket),slot.tmux.as_ref().map(|t|&t.pane_id)])?;
        let result = if current && count == 1 {
            let raw = crate::process_binding::read(&tx, pid, start)?;
            Some((crate::process_binding::verified_for(&tx, slot)?, raw))
        } else {
            None
        };
        tx.commit()?;
        Ok(result)
    }

    /// Validate the original slot, pane, claim and immutable raw binding in
    /// one snapshot after exit. A normal End may invalidate the state, but it
    /// may not change the owner, current session, origin, hop or generation.
    pub fn stopped_operation_matches(
        &self,
        slot: &Slot,
        claimed_at: i64,
        expected: Option<&crate::process_binding::ProcessBinding>,
    ) -> Result<bool> {
        let Some((pid, start)) = slot.pid.zip(slot.pid_start.as_deref()) else {
            return Ok(false);
        };
        let tx = self.conn.unchecked_transaction()?;
        let current=tx.prepare("SELECT 1 FROM slots WHERE slot_id=?1 AND pid=?2 AND pid_start=?3 AND session_id=?4 AND restore_started_at=?5 AND tmux_socket IS ?6 AND tmux_pane IS ?7")?
            .exists(params![slot.slot_id,pid,start,slot.session_id,claimed_at,slot.tmux.as_ref().map(|t|&t.socket),slot.tmux.as_ref().map(|t|&t.pane_id)])?;
        let other=tx.prepare("SELECT 1 FROM slots WHERE pid=?1 AND pid_start=?2 AND slot_id<>?3 AND status='running'")?.exists(params![pid,start,slot.slot_id])?;
        let actual = crate::process_binding::read(&tx, pid, start)?;
        let same = match (expected, actual) {
            (None, None) => true,
            (Some(expected), Some(mut actual)) => {
                if actual.state == "invalid" {
                    actual.state = expected.state.clone();
                }
                actual == *expected
            }
            _ => false,
        };
        tx.commit()?;
        Ok(current && !other && same)
    }

    /// The slot an event for `session_id` from this process would act on.
    pub fn slot_for_event(&self, session_id: &str, ctx: &Context) -> Result<Option<Slot>> {
        let Some(id) = current_slot(&self.conn, session_id, ctx)? else {
            return Ok(None);
        };
        Ok(self.slots()?.into_iter().find(|s| s.slot_id == id))
    }

    /// The slot that owns its tmux session's name: the earliest-created running
    /// slot in that tmux session (R9: normally the only one).
    pub fn is_tmux_primary(&self, slot: &Slot) -> Result<bool> {
        let Some(t) = slot.tmux.as_ref() else {
            return Ok(false);
        };
        let Some(sid) = t.session_id.as_deref() else {
            return Ok(true);
        };
        let first: Option<String> = self
            .conn
            .query_row(
                "SELECT slot_id FROM slots
                 WHERE tmux_socket = ?1 AND tmux_session_id = ?2 AND status = 'running'
                 ORDER BY created_at, slot_id LIMIT 1",
                params![t.socket, sid],
                |r| r.get(0),
            )
            .optional()?;
        Ok(first.as_deref() == Some(slot.slot_id.as_str()))
    }

    /// Whether an open slot (not closed, not archived) of another
    /// conversation than `slot_id`'s is named `name`.
    pub fn name_taken_by_other(&self, slot_id: &str, name: &str) -> Result<bool> {
        Ok(self
            .conn
            .prepare(
                "SELECT 1 FROM slots o, slots me
                 WHERE me.slot_id = ?1 AND o.slot_id <> me.slot_id
                   AND o.session_id <> me.session_id AND o.name = ?2
                   AND o.status <> 'closed' AND o.archived_at_ms IS NULL LIMIT 1",
            )?
            .exists(params![slot_id, name])?)
    }

    /// Set a name the user chose here (`cc-moss` typed `/rename` for them, or
    /// adopt named it), as is.
    pub fn set_name(&self, slot_id: &str, name: &str) -> Result<()> {
        let tx = self.write_tx()?;
        rename(&tx, slot_id, name, true, crate::slot::now_ms())?;
        tx.commit()?;
        Ok(())
    }

    /// The slot the last SessionStart applied by this handle created, if it did.
    pub fn created_by_last_start(&self) -> Option<&str> {
        self.created.as_deref()
    }

    /// The slot runs in Claude Code's background host (a fork, a job): its
    /// name gives way to the sessions you work in ([`take_title`]), now and
    /// whenever it changes.
    pub fn mark_background(&self, slot_id: &str) -> Result<()> {
        let tx = self.write_tx()?;
        tx.execute(
            "UPDATE slots SET yields_name = 1 WHERE slot_id = ?1",
            [slot_id],
        )?;
        if let Some(now) = slot_name(&tx, slot_id)? {
            let fit = fitted(&tx, slot_id, &now)?;
            if fit != now {
                rename(&tx, slot_id, &fit, true, crate::slot::now_ms())?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Take a name Claude Code reports (a hook payload or the transcript's
    /// last `/rename`) rather than one chosen here: see [`take_title`].
    /// Returns the name the slot has afterwards.
    pub fn take_name(&self, slot_id: &str, name: &str) -> Result<Option<String>> {
        let tx = self.write_tx()?;
        take_title(&tx, slot_id, name, true, crate::slot::now_ms())?;
        let now = slot_name(&tx, slot_id)?;
        tx.commit()?;
        Ok(now)
    }

    /// Take each open slot's name from its transcript's last `/rename`,
    /// and return the slots whose name changed. Claude Code leaves the name
    /// out of hook payloads after `--resume`, and `/rename` itself fires no
    /// hook, so an idle session renamed from the panel would keep its old
    /// name until it next did something.
    ///
    /// `scanned` says how far each slot's transcript was read (slot id →
    /// byte offset); the caller keeps it outside the registry. Writing the
    /// offsets here would change the registry on every look while a session
    /// works, and the app, which refreshes when the registry changes, would
    /// never rest.
    pub fn backfill_names(&self, scanned: &mut HashMap<String, u64>) -> Result<Vec<String>> {
        self.write()?;
        let mut renamed = Vec::new();
        for slot in self.slots()? {
            // Moss keeps the name it was started with.
            if slot.status == Status::Closed || slot.is_moss() {
                continue;
            }
            let Some(path) = slot.transcript_path.as_deref() else {
                continue;
            };
            // Transcripts grow to tens of megabytes: only read what was
            // appended since the last look (an older cc-moss kept the
            // offset in the registry; start from there).
            let from = match scanned.get(&slot.slot_id) {
                Some(&at) => at,
                None => self
                    .conn
                    .query_row(
                        "SELECT name_scanned_to FROM slots WHERE slot_id = ?1",
                        [&slot.slot_id],
                        |r| r.get::<_, i64>(0),
                    )?
                    .max(0) as u64,
            };
            let (title, to) = crate::transcript::custom_title_since(Path::new(path), from);
            scanned.insert(slot.slot_id.clone(), to);
            let Some(title) = title else { continue };
            if self.take_name(&slot.slot_id, &title)? != slot.name {
                renamed.push(slot.slot_id);
            }
        }
        Ok(renamed)
    }

    /// 一次读取安全失败映射；旧会话的数据不会挂到复用后的slot上。
    pub fn api_failures(&self) -> Result<HashMap<String, crate::transcript::ApiFailure>> {
        if !self
            .conn
            .prepare("SELECT 1 FROM sqlite_master WHERE type='table' AND name='api_results'")?
            .exists([])?
        {
            return Ok(HashMap::new());
        }
        let mut stmt = self.conn.prepare(
            "SELECT a.slot_id, a.failure FROM api_results a JOIN slots s ON s.slot_id=a.slot_id
             AND s.session_id=a.session_id JOIN slot_sessions ss ON ss.slot_id=s.slot_id AND ss.session_id=s.session_id AND ss.transcript_path=a.path
             WHERE a.failure IS NOT NULL AND a.cleared=0 AND s.status != 'closed' AND COALESCE(s.end_reason, '') != 'clear'"
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        let mut failures = HashMap::new();
        for row in rows {
            let (id, value) = row?;
            failures.insert(id, serde_json::from_str(&value)?);
        }
        Ok(failures)
    }

    /// 一次加载当前会话的成功模型证据；配置epoch由调用方再次验证。
    pub fn model_evidence(&self) -> Result<HashMap<String, crate::transcript::ModelEvidence>> {
        if !self
            .conn
            .prepare("SELECT 1 FROM pragma_table_info('api_results') WHERE name='model_evidence'")?
            .exists([])?
        {
            return Ok(HashMap::new());
        }
        let mut stmt = self.conn.prepare("SELECT a.slot_id,a.model_evidence FROM api_results a
            JOIN slots s ON s.slot_id=a.slot_id AND s.session_id=a.session_id
            JOIN slot_sessions ss ON ss.slot_id=s.slot_id AND ss.session_id=s.session_id AND ss.transcript_path=a.path
            WHERE a.model_evidence IS NOT NULL AND a.failure IS NULL AND a.cleared=0 AND s.status!='closed'")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        let mut map = HashMap::new();
        for row in rows {
            let (id, value) = row?;
            map.insert(id, serde_json::from_str(&value)?);
        }
        Ok(map)
    }

    /// epoch或文件换代时仅撤销模型证明，不清除实际请求故障。
    pub fn invalidate_model_evidence(&self, slot_id: &str, session_id: &str) -> Result<()> {
        self.write()?.execute("UPDATE api_results SET model_evidence=NULL WHERE slot_id=?1 AND session_id=?2 AND model_evidence IS NOT NULL", params![slot_id,session_id])?;
        Ok(())
    }

    /// 扫描在库外锁下完成；这里只做短事务校验与状态变更。
    /// false表示快照已过期，调用方不得推进扫描缓存。
    pub fn apply_api_result(
        &self,
        slot_id: &str,
        session_id: &str,
        path: &str,
        generation: &str,
        stamp: &str,
        result: &crate::transcript::RequestResult,
    ) -> Result<bool> {
        let tx = self.write_tx()?;
        let current = tx.prepare("SELECT 1 FROM slots s JOIN slot_sessions ss ON ss.slot_id=s.slot_id AND ss.session_id=s.session_id WHERE s.slot_id=?1 AND s.session_id=?2 AND ss.transcript_path=?3 AND s.status != 'closed' AND COALESCE(s.end_reason, '') != 'clear'")?
            .exists(params![slot_id, session_id, path])?;
        if !current
            || crate::transcript::request_file_stamp(Path::new(path))
                .ok()
                .as_deref()
                != Some(stamp)
        {
            return Ok(false);
        }
        struct PreviousResult {
            generation: String,
            stamp: String,
            position: i64,
            failure: Option<String>,
            cleared: bool,
        }
        let old = tx
            .query_row(
                "SELECT generation,stamp,position,failure,cleared FROM api_results
             WHERE slot_id=?1 AND session_id=?2 AND path=?3",
                params![slot_id, session_id, path],
                |r| {
                    Ok(PreviousResult {
                        generation: r.get(0)?,
                        stamp: r.get(1)?,
                        position: r.get(2)?,
                        failure: r.get(3)?,
                        cleared: r.get(4)?,
                    })
                },
            )
            .optional()?;
        if old.as_ref().is_some_and(|r| {
            r.cleared
                || ((r.generation == generation || r.stamp == stamp)
                    && r.position as u64 >= result.position)
        }) {
            return Ok(true);
        }
        let before: Option<crate::transcript::ApiFailure> = old
            .as_ref()
            .and_then(|r| r.failure.as_deref())
            .map(serde_json::from_str)
            .transpose()?;
        let same = match (&before, &result.failure) {
            (Some(a), Some(b)) => a.kind == b.kind && a.status == b.status && a.model == b.model,
            (None, None) => true,
            _ => false,
        };
        let encoded = result
            .failure
            .as_ref()
            .map(serde_json::to_string)
            .transpose()?;
        let evidence = result.evidence.as_ref().filter(|e| {
            result.failure.is_none()
                && e.session_id == session_id
                && e.path == path
                && e.generation == generation
                && e.position == result.position
                && e.at_ms > e.fence_ms
                && e.at_ms <= crate::slot::now_ms()
                && result
                    .success
                    .as_ref()
                    .is_some_and(|s| s.model == e.model && s.at_ms == Some(e.at_ms))
                && crate::provider::safe_model(&e.model)
        });
        let evidence = evidence.map(serde_json::to_string).transpose()?;
        tx.execute(
            "INSERT INTO api_results(slot_id,session_id,path,generation,stamp,position,failure,model_evidence)
            VALUES(?1,?2,?3,?4,?5,?6,?7,?8) ON CONFLICT(slot_id) DO UPDATE SET
            session_id=excluded.session_id,path=excluded.path,generation=excluded.generation,
            stamp=excluded.stamp,position=excluded.position,failure=excluded.failure,model_evidence=excluded.model_evidence,cleared=0",
            params![
                slot_id,
                session_id,
                path,
                generation,
                stamp,
                i64::try_from(result.position)?,
                encoded,
                evidence
            ],
        )?;
        if !same {
            let kind = if result.failure.is_some() {
                "api-failed"
            } else {
                "api-recovered"
            };
            let detail = result
                .failure
                .as_ref()
                .map(serde_json::to_value)
                .transpose()?
                .unwrap_or_else(empty);
            record_event(&tx, slot_id, kind, &detail, crate::slot::now_ms())?;
        }
        tx.commit()?;
        Ok(true)
    }

    /// What a session last did, from its transcript when the hooks missed
    /// it: the prompt's preview and when, if later than what is recorded.
    /// True when it changed anything.
    pub fn refresh_activity(&self, slot_id: &str, prompt: &str, at_ms: i64) -> Result<bool> {
        let preview = crate::slot::prompt_preview(prompt);
        let changed = self.write()?.execute(
            "UPDATE slots SET last_prompt = COALESCE(?2, last_prompt), last_active_at = ?3
             WHERE slot_id = ?1 AND last_active_at < ?3",
            params![slot_id, preview, at_ms],
        )?;
        Ok(changed == 1)
    }

    /// Whether Claude is working on a prompt (from outside the hooks).
    pub fn set_busy(&self, slot_id: &str, busy: bool) -> Result<()> {
        self.write()?.execute(
            "UPDATE slots SET busy = ?2 WHERE slot_id = ?1",
            params![slot_id, busy],
        )?;
        Ok(())
    }

    /// Persist a slot's latest context window usage snapshot (`context_usage_json`).
    pub fn set_context_usage(&self, slot_id: &str, usage: &SlotContextUsage) -> Result<()> {
        let encoded = serde_json::to_string(usage)?;
        self.write()?.execute(
            "UPDATE slots SET context_usage_json = ?2 WHERE slot_id = ?1",
            params![slot_id, encoded],
        )?;
        Ok(())
    }

    /// Toggle whether non-urgent subordinate `Stop` completion notices are muted for `slot_id`.
    pub fn set_stop_notify_muted(&self, slot_id: &str, muted: bool) -> Result<()> {
        self.write()?.execute(
            "UPDATE slots SET stop_notify_muted = ?2 WHERE slot_id = ?1",
            params![slot_id, if muted { 1i64 } else { 0i64 }],
        )?;
        Ok(())
    }

    /// Persist a validated OSC 7501 [`ActivityState`] token for a running slot.
    ///
    /// Enforces a write lock (`BEGIN IMMEDIATE`), refuses read-only / newer-schema
    /// registries, updates only `status = 'running'` rows, and guards against
    /// out-of-order stale timestamps (`osc_updated_at IS NULL OR osc_updated_at <= now_ms`).
    /// Returns `Ok(true)` if the row was updated.
    pub fn apply_osc_status(
        &self,
        slot_id: &str,
        state: ActivityState,
        now_ms: i64,
    ) -> Result<bool> {
        let tx = self.write_tx()?;
        let changed = tx.execute(
            "UPDATE slots
                SET osc_state = ?2, osc_updated_at = ?3
              WHERE slot_id = ?1
                AND status = 'running'
                AND (osc_updated_at IS NULL OR osc_updated_at <= ?3)",
            params![slot_id, state.as_db_str(), now_ms],
        )?;
        tx.commit()?;
        Ok(changed == 1)
    }

    /// Clear any persisted OSC 7501 state for `slot_id`.
    pub fn clear_osc_status(&self, slot_id: &str) -> Result<()> {
        let tx = self.write_tx()?;
        tx.execute(
            "UPDATE slots
                SET osc_state = NULL, osc_updated_at = NULL
              WHERE slot_id = ?1
                AND (osc_state IS NOT NULL OR osc_updated_at IS NOT NULL)",
            [slot_id],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Replace a slot's notes.
    pub fn set_notes(&self, slot_id: &str, notes: &Notes) -> Result<()> {
        self.write()?.execute(
            "UPDATE slots SET note_goal = ?2, note_state = ?3, note_text = ?4 WHERE slot_id = ?1",
            params![slot_id, notes.goal, notes.state, notes.note],
        )?;
        Ok(())
    }

    /// The user does not want this session back: drop it from restore candidates.
    pub fn close_by_user(&self, slot_id: &str, now_ms: i64) -> Result<()> {
        let tx = self.write_tx()?;
        let changed = tx.execute(
            "UPDATE slots SET status = 'closed', end_reason = 'closed-by-user', ended_at = ?2,
               attention = NULL, osc_state = NULL, osc_updated_at = NULL
             WHERE slot_id = ?1",
            params![slot_id, now_ms],
        )?;
        if changed == 1 {
            record_event(&tx, slot_id, "closed", &empty(), now_ms)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Record what cc-moss runs this session as (`moss`).
    pub fn set_role(&self, slot_id: &str, role: &str) -> Result<()> {
        self.write()?.execute(
            "UPDATE slots SET role = ?2 WHERE slot_id = ?1",
            params![slot_id, role],
        )?;
        Ok(())
    }

    /// Close every open slot with `role` that ran on the tmux server named
    /// `socket` (`tmux -L`), except the session `keep` (an old Moss, once a
    /// new one runs): they are never offered for restore. A slot of that role
    /// elsewhere is not Moss's to close. How many were closed.
    pub fn close_role(
        &self,
        role: &str,
        socket: &str,
        keep: Option<&str>,
        reason: &str,
        now_ms: i64,
    ) -> Result<usize> {
        let conn = self.write()?;
        let mut stmt = conn.prepare(
            "SELECT slot_id, tmux_socket, session_id FROM slots
             WHERE role = ?1 AND status <> 'closed'",
        )?;
        let open: Vec<(String, Option<String>, String)> = stmt
            .query_map(params![role], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let mut closed = 0;
        for (slot_id, tmux_socket, session_id) in open {
            // `$TMUX` names the server by its socket path: …/tmux-501/<socket>.
            let on_socket = tmux_socket.as_deref().is_some_and(|path| {
                std::path::Path::new(path).file_name() == Some(std::ffi::OsStr::new(socket))
            });
            if !on_socket || keep == Some(session_id.as_str()) {
                continue;
            }
            closed += conn.execute(
                "UPDATE slots SET status = 'closed', end_reason = ?2, ended_at = ?3,
                   attention = NULL, busy = 0, osc_state = NULL, osc_updated_at = NULL
                 WHERE slot_id = ?1 AND status <> 'closed'",
                params![slot_id, reason, now_ms],
            )?;
        }
        Ok(closed)
    }

    /// Mark every open slot with `role` on `socket` as intentionally stopping
    /// (`restore_started_at = now_ms`) so a `SessionEnd(other)` hook fired by
    /// `tmux kill-session` / `SIGTERM` during an intentional stop or restart
    /// does not emit a false `interrupted` alert.
    pub fn mark_role_stopping(&self, role: &str, socket: &str, now_ms: i64) -> Result<usize> {
        let conn = self.write()?;
        let mut stmt = conn.prepare(
            "SELECT slot_id, tmux_socket FROM slots
             WHERE role = ?1 AND status <> 'closed'",
        )?;
        let open: Vec<(String, Option<String>)> = stmt
            .query_map(params![role], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let mut marked = 0;
        for (slot_id, tmux_socket) in open {
            let on_socket = tmux_socket.as_deref().is_some_and(|path| {
                std::path::Path::new(path).file_name() == Some(std::ffi::OsStr::new(socket))
            });
            if !on_socket {
                continue;
            }
            marked += conn.execute(
                "UPDATE slots SET restore_started_at = ?2
                 WHERE slot_id = ?1 AND status <> 'closed'",
                params![slot_id, now_ms],
            )?;
        }
        Ok(marked)
    }

    /// `cc-moss restore` launched this slot; SessionStart clears the mark.
    pub fn mark_restore_started(&self, slot_id: &str, now_ms: i64) -> Result<()> {
        self.write()?.execute(
            "UPDATE slots SET restore_started_at = ?2 WHERE slot_id = ?1",
            params![slot_id, now_ms],
        )?;
        Ok(())
    }

    /// Atomically claim a slot for restoring, against the snapshot `planned`
    /// was taken from: any hook activity since then (a resume elsewhere, a
    /// prompt) or a claim within the pending window makes the claim fail, so
    /// a conversation that came back on its own is never launched twice.
    pub fn claim_restore(&self, planned: &Slot, now_ms: i64) -> Result<bool> {
        let changed = self.write()?.execute(
            "UPDATE slots SET restore_started_at = :now
             WHERE slot_id = :slot AND session_id = :sid
               AND pid IS :pid AND pid_start IS :pid_start AND last_active_at = :active
               AND provider_started IS :provider_started
               AND (restore_started_at IS NULL OR restore_started_at < :now - :window)",
            named_params! {
                ":now": now_ms,
                ":slot": planned.slot_id,
                ":sid": planned.session_id,
                ":pid": planned.pid,
                ":pid_start": planned.pid_start,
                ":active": planned.last_active_at_ms,
                ":provider_started": planned.provider_started,
                ":window": crate::restore::PENDING_WINDOW_MS,
            },
        )?;
        Ok(changed == 1)
    }

    /// Record the process `cc-moss restore` just launched, so liveness (not a
    /// timer) protects it from being restored again.
    pub fn set_restored_process(
        &self,
        slot_id: &str,
        pid: u32,
        pid_start: Option<&str>,
        tmux: &TmuxLoc,
        now_ms: i64,
    ) -> Result<()> {
        // last_active_at moves too: a pid recorded after boot must look it.
        let encoded_handle = HostHandle::from_tmux_loc(tmux).encode();
        let tx = self.write_tx()?;
        let changed = tx.execute(
            "UPDATE slots SET pid = ?2, pid_start = ?3, status = 'running', busy = 0, end_reason = NULL,
               ended_at = NULL, tmux_socket = ?4, tmux_session_id = ?5, tmux_session_name = ?6,
               tmux_pane = ?7, backend = 'tmux', host_handle = ?8,
               last_active_at = ?9, attention = NULL,
               osc_state = NULL, osc_updated_at = NULL, lost_reported_at = NULL,
               archived_at_ms = NULL
             WHERE slot_id = ?1",
            params![
                slot_id,
                pid,
                pid_start,
                tmux.socket,
                tmux.session_id,
                tmux.session_name,
                tmux.pane_id,
                encoded_handle,
                now_ms
            ],
        )?;
        if changed == 1 {
            record_event(&tx, slot_id, "restored", &empty(), now_ms)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// After a restore, older interrupted copies of the same conversation are
    /// superseded: close them so they stop being listed.
    pub fn close_superseded(&self, keep: &str, session_id: &str, now_ms: i64) -> Result<()> {
        self.write()?.execute(
            "UPDATE slots SET status = 'closed', end_reason = 'switched', ended_at = ?3,
               osc_state = NULL, osc_updated_at = NULL
             WHERE slot_id <> ?1 AND session_id = ?2 AND status <> 'closed'
               AND restore_started_at IS NULL",
            params![keep, session_id, now_ms],
        )?;
        Ok(())
    }

    /// Close, quietly, every copy of a conversation that is not running
    /// while another copy of it runs (a second Claude Code on the same
    /// session that was closed): it can't be restored and only gets in the
    /// way. `end_reason` is `superseded`; no event, no news. `status` is
    /// each slot's status as shown. The slot ids closed.
    pub fn close_superseded_duplicates(
        &self,
        status: &dyn Fn(&Slot) -> Status,
        now_ms: i64,
    ) -> Result<Vec<String>> {
        let slots = self.slots()?;
        let shown: Vec<(Status, &Slot)> = slots.iter().map(|s| (status(s), s)).collect();
        let live: std::collections::HashSet<&str> = shown
            .iter()
            .filter(|(st, _)| *st == Status::Running)
            .map(|(_, s)| s.session_id.as_str())
            .collect();
        let mut closed = Vec::new();
        for (st, slot) in &shown {
            if *st == Status::Interrupted
                && slot.status != Status::Closed
                && !slot.is_moss()
                && live.contains(slot.session_id.as_str())
            {
                let changed = self.write()?.execute(
                    "UPDATE slots SET status = 'closed', end_reason = 'superseded', ended_at = ?2,
                       attention = NULL, busy = 0, osc_state = NULL, osc_updated_at = NULL,
                       lost_reported_at = COALESCE(lost_reported_at, ?2)
                     WHERE slot_id = ?1 AND status <> 'closed'",
                    params![slot.slot_id, now_ms],
                )?;
                if changed == 1 {
                    closed.push(slot.slot_id.clone());
                }
            }
        }
        Ok(closed)
    }

    /// Release only this operation's claim, never a newer launch or process.
    pub fn clear_restore_claim(&self, planned: &Slot, claimed_at_ms: i64) -> Result<bool> {
        let changed = self.write()?.execute(
            "UPDATE slots SET restore_started_at = NULL
             WHERE slot_id = :slot AND session_id = :sid
               AND pid IS :pid AND pid_start IS :start AND restore_started_at = :claimed",
            named_params! {
                ":slot": planned.slot_id, ":sid": planned.session_id,
                ":pid": planned.pid, ":start": planned.pid_start, ":claimed": claimed_at_ms,
            },
        )?;
        Ok(changed == 1)
    }

    /// Undo [`Registry::mark_restore_started`] when the launch failed.
    pub fn clear_restore_started(&self, slot_id: &str) -> Result<()> {
        self.write()?.execute(
            "UPDATE slots SET restore_started_at = NULL WHERE slot_id = ?1",
            [slot_id],
        )?;
        Ok(())
    }

    /// Rebind an open slot to a newly observed live process (e.g. after `cc-moss restart`
    /// resumes an `agy --conversation <id>` session that emits no `SessionStart` hook, or
    /// when `reconcile` detects a live `presence/<id>.lock` holder for a slot whose old PID
    /// exited). Clears `restore_started_at`, `end_reason`, `ended_at`, and `lost_reported_at`
    /// without creating a duplicate slot or resetting user metadata.
    pub fn rebind_live_pid(
        &self,
        slot_id: &str,
        pid: u32,
        pid_start: Option<&str>,
        now_ms: i64,
    ) -> Result<bool> {
        let tx = self.write_tx()?;
        let changed = tx.execute(
            "UPDATE slots SET pid = ?2, pid_start = ?3, status = 'running', end_reason = NULL,
               ended_at = NULL, restore_started_at = NULL, lost_reported_at = NULL,
               last_active_at = MAX(last_active_at, ?4)
             WHERE slot_id = ?1 AND status <> 'closed'",
            params![slot_id, pid, pid_start, now_ms],
        )?;
        tx.commit()?;
        Ok(changed == 1)
    }

    /// Record the tmux session name after cc-moss renamed it.
    pub fn set_tmux_session_name(&self, slot_id: &str, name: &str) -> Result<()> {
        let tx = self.write_tx()?;
        let changed = tx.execute(
            "UPDATE slots SET tmux_session_name = ?2 \
             WHERE slot_id = ?1 AND COALESCE(tmux_session_name, '') <> ?2",
            params![slot_id, name],
        )?;
        if changed == 1 {
            struct Row {
                backend: Option<String>,
                socket: Option<String>,
                session_id: Option<String>,
                pane: Option<String>,
                raw_handle: Option<String>,
            }
            let row = tx
                .query_row(
                    "SELECT backend, tmux_socket, tmux_session_id, tmux_pane, host_handle \
                     FROM slots WHERE slot_id = ?1",
                    [slot_id],
                    |r| {
                        Ok(Row {
                            backend: r.get(0)?,
                            socket: r.get(1)?,
                            session_id: r.get(2)?,
                            pane: r.get(3)?,
                            raw_handle: r.get(4)?,
                        })
                    },
                )
                .optional()?;
            if let Some(Row {
                backend,
                socket,
                session_id,
                pane,
                raw_handle,
            }) = row
            {
                let updated = match raw_handle.as_deref().and_then(HostHandle::decode) {
                    Some(mut h) if h.backend == BackendKind::Tmux => {
                        h.session_name = Some(name.to_string());
                        Some(h)
                    }
                    Some(_) => None,
                    None if backend.as_deref() == Some(BackendKind::Tmux.as_str()) => {
                        match (socket, pane) {
                            (Some(socket), Some(pane_id)) => {
                                Some(HostHandle::from_tmux_loc(&TmuxLoc {
                                    socket,
                                    session_id,
                                    session_name: Some(name.to_string()),
                                    pane_id,
                                }))
                            }
                            _ => None,
                        }
                    }
                    None => None,
                };
                if let Some(handle) = updated {
                    tx.execute(
                        "UPDATE slots SET backend = 'tmux', host_handle = ?2 WHERE slot_id = ?1",
                        params![slot_id, handle.encode()],
                    )?;
                }
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Record or clear the backend-neutral [`HostHandle`] for `slot_id`.
    /// Respects both `read_only` and [`NewerSchema`] write protection.
    pub fn set_host_handle(&self, slot_id: &str, handle: Option<&HostHandle>) -> Result<()> {
        let conn = self.write()?;
        match handle {
            Some(h) => {
                conn.execute(
                    "UPDATE slots SET backend = ?2, host_handle = ?3 WHERE slot_id = ?1",
                    params![slot_id, h.backend.as_str(), h.encode()],
                )?;
            }
            None => {
                conn.execute(
                    "UPDATE slots SET host_handle = NULL WHERE slot_id = ?1",
                    params![slot_id],
                )?;
            }
        }
        Ok(())
    }

    /// Put these sessions in the archive; `by` is `auto` or `you`. Running
    /// ones and Moss are never archived, whatever the caller says. One
    /// `archived {count, by}` event for the lot (not tied to one session:
    /// its slot id is empty). Returns the slot ids archived.
    pub fn archive(
        &self,
        slot_ids: &[String],
        by: &str,
        is_running: &dyn Fn(&Slot) -> bool,
        now_ms: i64,
    ) -> Result<Vec<String>> {
        self.write()?;
        // Whether each runs is asked outside the lock (it spawns `ps`)...
        let before = self.slots()?;
        let idle: Vec<&Slot> = before
            .iter()
            .filter(|s| slot_ids.contains(&s.slot_id))
            .filter(|s| !s.is_moss() && !s.is_archived() && !is_running(s))
            .collect();
        let tx = self.write_tx()?;
        // ...and holds only for a slot nothing touched since: one that a
        // hook brought back meanwhile (a resume) is left alone.
        let now = read_slots(&tx)?;
        let mut done = Vec::new();
        for slot in idle {
            let same = now.iter().any(|n| {
                n.slot_id == slot.slot_id
                    && n.pid == slot.pid
                    && n.pid_start == slot.pid_start
                    && n.status == slot.status
                    && n.last_active_at_ms == slot.last_active_at_ms
                    && !n.is_archived()
            });
            if !same {
                continue;
            }
            let changed = tx.execute(
                "UPDATE slots SET archived_at_ms = ?2, archived_by = ?3
                 WHERE slot_id = ?1 AND archived_at_ms IS NULL",
                params![slot.slot_id, now_ms, by],
            )?;
            if changed == 1 {
                done.push(slot.slot_id.clone());
            }
        }
        if !done.is_empty() {
            let detail = serde_json::json!({ "count": done.len(), "by": by, "slot_ids": done });
            record_event(&tx, GLOBAL, "archived", &detail, now_ms)?;
        }
        tx.commit()?;
        Ok(done)
    }

    /// Archive dead (`!is_running`) historical Moss slots (`is_moss() == true`),
    /// leaving running Moss and non-Moss slots untouched. Re-verifies each
    /// slot's identity and Moss role inside the write transaction and records
    /// the standard `archived {count, by, slot_ids}` event.
    pub fn archive_superseded_moss(
        &self,
        slot_ids: &[String],
        by: &str,
        is_running: &dyn Fn(&Slot) -> bool,
        now_ms: i64,
    ) -> Result<Vec<String>> {
        self.write()?;
        let before = self.slots()?;
        let dead_moss: Vec<&Slot> = before
            .iter()
            .filter(|s| slot_ids.contains(&s.slot_id))
            .filter(|s| s.is_moss() && !s.is_archived() && !is_running(s))
            .collect();
        let tx = self.write_tx()?;
        let now = read_slots(&tx)?;
        let mut done = Vec::new();
        for slot in dead_moss {
            let same = now.iter().any(|n| {
                n.slot_id == slot.slot_id
                    && n.is_moss()
                    && n.pid == slot.pid
                    && n.pid_start == slot.pid_start
                    && n.status == slot.status
                    && n.last_active_at_ms == slot.last_active_at_ms
                    && !n.is_archived()
            });
            if !same {
                continue;
            }
            let changed = tx.execute(
                "UPDATE slots SET archived_at_ms = ?2, archived_by = ?3
                 WHERE slot_id = ?1 AND archived_at_ms IS NULL AND role = ?4",
                params![slot.slot_id, now_ms, by, crate::moss::ROLE],
            )?;
            if changed == 1 {
                done.push(slot.slot_id.clone());
            }
        }
        if !done.is_empty() {
            let detail = serde_json::json!({ "count": done.len(), "by": by, "slot_ids": done });
            record_event(&tx, GLOBAL, "archived", &detail, now_ms)?;
        }
        tx.commit()?;
        Ok(done)
    }

    /// Take these sessions out of the archive, back into the list; one
    /// `unarchived {by}` event each. Returns the slot ids brought back.
    pub fn unarchive(&self, slot_ids: &[String], by: &str, now_ms: i64) -> Result<Vec<String>> {
        let tx = self.write_tx()?;
        let mut done = Vec::new();
        for id in slot_ids {
            // One that had ended comes back as something to bring back:
            // the list leaves ended sessions out, so it would vanish. Quietly:
            // it is marked as told, so nobody hears it dropped.
            let changed = tx.execute(
                "UPDATE slots SET archived_at_ms = NULL,
                   status = CASE status WHEN 'closed' THEN 'interrupted' ELSE status END,
                   lost_reported_at = CASE status WHEN 'closed' THEN COALESCE(lost_reported_at, ?2)
                                      ELSE lost_reported_at END
                 WHERE slot_id = ?1 AND archived_at_ms IS NOT NULL",
                params![id, now_ms],
            )?;
            if changed == 1 {
                record_event(
                    &tx,
                    id,
                    "unarchived",
                    &serde_json::json!({ "by": by }),
                    now_ms,
                )?;
                done.push(id.clone());
            }
        }
        tx.commit()?;
        Ok(done)
    }

    /// Forget archived sessions for good: their rows, their session ids
    /// and their events go. Only archived ones are touched, whatever the
    /// caller passes; the caller checks that none runs (a process gone
    /// without a SessionEnd is still recorded as running). Returns the slot
    /// ids removed.
    pub fn purge(&self, slot_ids: &[String]) -> Result<Vec<String>> {
        let tx = self.write_tx()?;
        let mut done = Vec::new();
        for id in slot_ids {
            let archived = tx
                .query_row(
                    "SELECT archived_at_ms IS NOT NULL FROM slots WHERE slot_id = ?1",
                    [id],
                    |r| r.get::<_, bool>(0),
                )
                .optional()?
                .unwrap_or(false);
            if !archived {
                continue;
            }
            tx.execute("DELETE FROM events WHERE slot_id = ?1", [id])?;
            tx.execute("DELETE FROM api_results WHERE slot_id = ?1", [id])?;
            tx.execute("DELETE FROM slot_sessions WHERE slot_id = ?1", [id])?;
            tx.execute("DELETE FROM slots WHERE slot_id = ?1", [id])?;
            done.push(id.clone());
        }
        tx.commit()?;
        Ok(done)
    }

    /// The transcripts of `slot_id` (one per session id it ran) that no
    /// other session in the registry uses: what may go with it.
    pub fn own_transcripts(&self, slot_id: &str, leaving: &[String]) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare(
            "SELECT ss.session_id, ss.transcript_path FROM slot_sessions ss
              WHERE ss.slot_id = ?1 AND ss.transcript_path IS NOT NULL",
        )?;
        let rows: Vec<(String, String)> = stmt
            .query_map([slot_id], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let mut shared = self.conn.prepare(
            "SELECT slot_id FROM slot_sessions WHERE session_id = ?1
             UNION SELECT slot_id FROM slots WHERE session_id = ?1",
        )?;
        let mut out = Vec::new();
        for (session_id, path) in rows {
            let users: Vec<String> = shared
                .query_map([&session_id], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            if users.iter().all(|u| u == slot_id || leaving.contains(u)) && !out.contains(&path) {
                out.push(path);
            }
        }
        Ok(out)
    }

    /// The provider a session started with, and the keys seen so far
    /// (both JSON, from [`crate::provider`]: never a key's value).
    pub fn set_provider(&self, slot_id: &str, started: &str, seen: &str) -> Result<()> {
        self.write()?.execute(
            "UPDATE slots SET provider_started = ?2, provider_seen_keys = ?3 WHERE slot_id = ?1",
            params![slot_id, started, seen],
        )?;
        Ok(())
    }

    /// The provider key names a session has seen (JSON array).
    pub fn set_provider_seen(&self, slot_id: &str, seen: &str) -> Result<()> {
        self.write()?.execute(
            "UPDATE slots SET provider_seen_keys = ?2 WHERE slot_id = ?1",
            params![slot_id, seen],
        )?;
        Ok(())
    }

    /// Record one event for a session.
    pub fn record(
        &self,
        slot_id: &str,
        kind: &str,
        detail: &serde_json::Value,
        now_ms: i64,
    ) -> Result<()> {
        record_event(self.write()?, slot_id, kind, detail, now_ms)
    }

    /// Record an event about no one session (`slot_id` empty).
    pub fn record_global(&self, kind: &str, detail: &serde_json::Value, now_ms: i64) -> Result<()> {
        record_event(self.write()?, GLOBAL, kind, detail, now_ms)
    }

    /// All slots, oldest first.
    pub fn slots(&self) -> Result<Vec<Slot>> {
        // One read transaction so slots and their session ids are one snapshot.
        let tx = self.conn.unchecked_transaction()?;
        let slots = read_slots(&tx)?;
        tx.commit()?;
        Ok(slots)
    }

    /// Public helper to clear any stale `attention` mark for `session_id`
    /// (for example right when an Ask/PermissionRequest answer is delivered)
    /// and stamp `attention_cleared_at_ms` so a racing late `Notification` hook
    /// within the guard window does not re-apply stale attention.
    pub fn clear_attention_for_session(&self, session_id: &str) -> Result<()> {
        self.clear_attention_for_session_at(session_id, crate::slot::now_ms())
    }

    /// Deterministic timestamp variant of [`Self::clear_attention_for_session`].
    pub fn clear_attention_for_session_at(&self, session_id: &str, now_ms: i64) -> Result<()> {
        let tx = self.write_tx()?;
        tx.execute(
            "UPDATE slots
                SET attention = NULL, attention_cleared_at_ms = ?2
              WHERE session_id = ?1",
            params![session_id, now_ms],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// The PostToolUse fast path: clear the attention mark of the slot(s)
    /// whose current id is `session_id`, writing only when one is set.
    fn clear_attention_of(&self, session_id: &str) -> Result<()> {
        let marked = self
            .conn
            .prepare_cached(
                "SELECT 1 FROM slots WHERE session_id = ?1 AND attention IS NOT NULL LIMIT 1",
            )?
            .exists([session_id])?;
        if marked {
            self.conn.execute(
                "UPDATE slots SET attention = NULL WHERE session_id = ?1 AND attention IS NOT NULL",
                [session_id],
            )?;
        }
        Ok(())
    }

    /// The terminal process `pid` handed this slot's conversation to a
    /// background job that no longer runs (`/resume` in Claude Code 2.1.314
    /// parks it there; an idle job retires). The terminal now shows another
    /// session, so it no longer speaks for this one: the slot lets go of it.
    /// One that never said a word is simply over; any other stopped and can
    /// come back. Nothing when the slot runs another process by now.
    pub fn release_process(&self, slot_id: &str, pid: u32, now_ms: i64) -> Result<bool> {
        let tx = self.write_tx()?;
        let held: Option<Option<u32>> = tx
            .query_row(
                "SELECT pid FROM slots WHERE slot_id = ?1 AND status = 'running'",
                [slot_id],
                |r| r.get(0),
            )
            .optional()?;
        let Some(Some(held)) = held else {
            return Ok(false);
        };
        if held != pid {
            return Ok(false);
        }
        tx.execute(
            "UPDATE slots SET pid = NULL, pid_start = NULL, busy = 0, osc_state = NULL, osc_updated_at = NULL WHERE slot_id = ?1",
            [slot_id],
        )?;
        set_tmux(&tx, slot_id, None)?;
        clear_attention(&tx, slot_id)?;
        let detail = serde_json::json!({ "reason": "moved" });
        if never_spoke(&tx, slot_id, true)? {
            tx.execute(
                "UPDATE slots SET status = 'closed', end_reason = 'moved', ended_at = ?2
                 WHERE slot_id = ?1",
                params![slot_id, now_ms],
            )?;
            record_event(&tx, slot_id, "ended", &detail, now_ms)?;
        } else {
            tx.execute(
                "UPDATE slots SET status = 'interrupted', end_reason = 'moved', ended_at = ?2
                 WHERE slot_id = ?1",
                params![slot_id, now_ms],
            )?;
            record_interrupted(&tx, slot_id, &detail, now_ms)?;
        }
        tx.commit()?;
        Ok(true)
    }

    /// Forget where a slot ran in tmux: its session runs outside tmux now
    /// (in Claude Code's background supervisor).
    pub fn clear_tmux(&self, slot_id: &str) -> Result<()> {
        set_tmux(self.write()?, slot_id, None)
    }

    /// Record that a running slot's process is gone without a SessionEnd
    /// (SIGKILL, power loss). Once per interruption: nothing is recorded when
    /// the slot's latest event already is `interrupted`.
    pub fn record_lost(&self, slot_id: &str, now_ms: i64) -> Result<bool> {
        self.record_lost_of(slot_id, None, now_ms)
    }

    /// [`Registry::record_lost`] for the process `pid` that was seen gone:
    /// nothing when the slot runs another process by now (restarted).
    pub fn record_lost_of(&self, slot_id: &str, pid: Option<u32>, now_ms: i64) -> Result<bool> {
        let tx = self.write_tx()?;
        if let Some(seen) = pid {
            let now: Option<u32> = tx
                .query_row("SELECT pid FROM slots WHERE slot_id = ?1", [slot_id], |r| {
                    r.get(0)
                })
                .optional()?
                .flatten();
            if now != Some(seen) {
                return Ok(false);
            }
        }
        // On its way back (`restart`, `restore`): not lost.
        let returning = tx
            .query_row(
                "SELECT restore_started_at FROM slots WHERE slot_id = ?1",
                [slot_id],
                |r| r.get::<_, Option<i64>>(0),
            )
            .optional()?
            .flatten()
            .is_some_and(|t| now_ms - t < crate::restore::PENDING_WINDOW_MS);
        if returning {
            return Ok(false);
        }
        if close_if_silent(&tx, slot_id, Some("process-gone"), now_ms)? {
            tx.commit()?;
            return Ok(false);
        }
        let detail = serde_json::json!({ "reason": "process-gone" });
        let recorded = record_interrupted(&tx, slot_id, &detail, now_ms)?;
        clear_attention(&tx, slot_id)?;
        clear_osc(&tx, slot_id)?;
        tx.commit()?;
        Ok(recorded)
    }

    /// Whether this slot has already been recorded as interrupted since it
    /// last started or restored (`lost_reported_at IS NOT NULL`).
    pub fn is_lost_reported(&self, slot_id: &str) -> Result<bool> {
        let reported: Option<i64> = self
            .conn
            .query_row(
                "SELECT lost_reported_at FROM slots WHERE slot_id = ?1",
                [slot_id],
                |r| r.get(0),
            )
            .optional()?
            .flatten();
        Ok(reported.is_some())
    }

    /// Close a stopped slot that never heard a word from the user (F62), as
    /// one an older cc-moss left interrupted. Recorded as `ended`, which is
    /// no news for Moss. Running, archived and Moss slots stay as they are;
    /// the caller has seen its process gone. Whether it closed it.
    pub fn close_silent(&self, slot_id: &str, now_ms: i64) -> Result<bool> {
        let tx = self.write_tx()?;
        let closed = close_if_silent(&tx, slot_id, None, now_ms)?;
        tx.commit()?;
        Ok(closed)
    }

    /// Drop events recorded before `before_ms`. Returns how many went.
    pub fn prune_events(&self, before_ms: i64) -> Result<usize> {
        Ok(self
            .write()?
            .execute("DELETE FROM events WHERE at < ?1", [before_ms])?)
    }

    /// [`Registry::prune_events`], but only once the oldest event is `slack_ms`
    /// past the cut, so pruning happens in batches instead of on every look
    /// (each prune changes the registry and wakes the app).
    pub fn prune_events_batched(&self, before_ms: i64, slack_ms: i64) -> Result<usize> {
        if !has_events_table(&self.conn)? {
            return Ok(0);
        }
        let oldest: Option<i64> = self
            .conn
            .query_row("SELECT MIN(at) FROM events", [], |r| r.get(0))?;
        match oldest {
            Some(at) if at < before_ms - slack_ms => self.prune_events(before_ms),
            _ => Ok(0),
        }
    }

    /// Events after `since` in order, at most `limit`; without `since`, the
    /// latest [`RECENT_EVENTS`] (also capped by `limit`), oldest first.
    pub fn events(&self, since: Option<i64>, limit: usize) -> Result<Vec<SessionEvent>> {
        self.events_filtered(since, None, limit)
    }

    /// Events filtered by optional `slot_id` and `since`, oldest first, capped
    /// at `limit`. Uses the `events_slot(slot_id, seq)` index when `slot_id`
    /// is given.
    pub fn events_filtered(
        &self,
        since: Option<i64>,
        slot_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<SessionEvent>> {
        if !has_events_table(&self.conn)? || limit == 0 {
            // A registry from a newer cc-moss, opened read-only, may lack it.
            return Ok(Vec::new());
        }
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let select = "SELECT e.seq, e.slot_id, s.name, e.kind, e.detail, e.at
                        FROM events e LEFT JOIN slots s ON s.slot_id = e.slot_id";
        let mut rows = match (since, slot_id) {
            (Some(since), None) => {
                let mut stmt = self.conn.prepare(&format!(
                    "{select} WHERE e.seq > ?1 ORDER BY e.seq LIMIT ?2"
                ))?;
                let rows = stmt.query_map(params![since, limit], read_event)?;
                rows.collect::<rusqlite::Result<Vec<_>>>()?
            }
            (None, None) => {
                let recent = limit.min(RECENT_EVENTS as i64);
                let mut stmt = self
                    .conn
                    .prepare(&format!("{select} ORDER BY e.seq DESC LIMIT ?1"))?;
                let rows = stmt.query_map([recent], read_event)?;
                rows.collect::<rusqlite::Result<Vec<_>>>()?
            }
            (Some(since), Some(slot_id)) => {
                let mut stmt = self.conn.prepare(&format!(
                    "{select} WHERE e.slot_id = ?1 AND e.seq > ?2 ORDER BY e.seq LIMIT ?3"
                ))?;
                let rows = stmt.query_map(params![slot_id, since, limit], read_event)?;
                rows.collect::<rusqlite::Result<Vec<_>>>()?
            }
            (None, Some(slot_id)) => {
                let recent = limit.min(RECENT_EVENTS as i64);
                let mut stmt = self.conn.prepare(&format!(
                    "{select} WHERE e.slot_id = ?1 ORDER BY e.seq DESC LIMIT ?2"
                ))?;
                let rows = stmt.query_map(params![slot_id, recent], read_event)?;
                rows.collect::<rusqlite::Result<Vec<_>>>()?
            }
        };
        rows.sort_by_key(|e| e.seq);
        Ok(rows)
    }

    /// One slot's events between two times (Unix ms, both included), oldest
    /// first. Bounded by slot and time, for looking back at one moment.
    pub fn events_between(
        &self,
        slot_id: &str,
        from_ms: i64,
        to_ms: i64,
    ) -> Result<Vec<SessionEvent>> {
        if !has_events_table(&self.conn)? {
            return Ok(Vec::new());
        }
        let mut stmt = self.conn.prepare_cached(
            "SELECT e.seq, e.slot_id, s.name, e.kind, e.detail, e.at
               FROM events e LEFT JOIN slots s ON s.slot_id = e.slot_id
              WHERE e.slot_id = ?1 AND e.at BETWEEN ?2 AND ?3 ORDER BY e.seq LIMIT 50",
        )?;
        let rows = stmt.query_map(params![slot_id, from_ms, to_ms], read_event)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// The latest `limit` events for `slot_id`, oldest first.
    pub fn slot_events(&self, slot_id: &str, limit: usize) -> Result<Vec<SessionEvent>> {
        if !has_events_table(&self.conn)? || limit == 0 {
            return Ok(Vec::new());
        }
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let mut stmt = self.conn.prepare_cached(
            "SELECT e.seq, e.slot_id, s.name, e.kind, e.detail, e.at
               FROM events e LEFT JOIN slots s ON s.slot_id = e.slot_id
              WHERE e.slot_id = ?1 ORDER BY e.seq DESC LIMIT ?2",
        )?;
        let mut rows = stmt
            .query_map(params![slot_id, limit], read_event)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        rows.sort_by_key(|e| e.seq);
        Ok(rows)
    }

    /// The highest sequence number ever handed out, 0 when there is none.
    /// Pruning does not lower it: SQLite keeps AUTOINCREMENT's high-water
    /// mark in `sqlite_sequence`.
    pub fn last_event_seq(&self) -> Result<i64> {
        if !has_events_table(&self.conn)? {
            return Ok(0);
        }
        let max: i64 =
            self.conn
                .query_row("SELECT COALESCE(MAX(seq), 0) FROM events", [], |r| r.get(0))?;
        let has_sequence = self
            .conn
            .prepare_cached(
                "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'sqlite_sequence'",
            )?
            .exists([])?;
        let high: Option<i64> = if has_sequence {
            self.conn
                .query_row(
                    "SELECT seq FROM sqlite_sequence WHERE name = 'events'",
                    [],
                    |r| r.get(0),
                )
                .optional()?
        } else {
            None
        };
        Ok(max.max(high.unwrap_or(0)))
    }
}

/// One row of the event stream.
#[derive(Debug, Clone, PartialEq)]
pub struct SessionEvent {
    /// Increases by one or more with every event; never reused.
    pub seq: i64,
    pub slot_id: String,
    /// The slot's current name.
    pub name: Option<String>,
    pub kind: String,
    pub detail: serde_json::Value,
    pub at_ms: i64,
}

fn read_event(r: &rusqlite::Row) -> rusqlite::Result<SessionEvent> {
    let detail: String = r.get(4)?;
    Ok(SessionEvent {
        seq: r.get(0)?,
        slot_id: r.get(1)?,
        name: r.get(2)?,
        kind: r.get(3)?,
        detail: serde_json::from_str(&detail).unwrap_or_else(|_| serde_json::json!({})),
        at_ms: r.get(5)?,
    })
}

fn has_events_table(conn: &Connection) -> Result<bool> {
    Ok(conn
        .prepare_cached("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'events'")?
        .exists([])?)
}

/// The slot id of an event about no one session (`provider-changed`, an
/// automatic `archived`).
pub const GLOBAL: &str = "";

fn empty() -> serde_json::Value {
    serde_json::json!({})
}

/// The first [`MESSAGE_MAX`] characters of an agent message.
pub fn truncate_message(message: &str) -> String {
    message.chars().take(MESSAGE_MAX).collect()
}

/// Append one event for `slot_id`, in the caller's transaction.
fn record_event(
    conn: &Connection,
    slot_id: &str,
    kind: &str,
    detail: &serde_json::Value,
    at_ms: i64,
) -> Result<()> {
    conn.prepare_cached("INSERT INTO events (slot_id, kind, detail, at) VALUES (?1, ?2, ?3, ?4)")?
        .execute(params![slot_id, kind, detail.to_string(), at_ms])?;
    Ok(())
}

/// Record `interrupted` once per interruption, whoever notices it first.
/// The mark lives on the slot (`lost_reported_at`), not in the events, so
/// pruning old events does not make an old crash news again; a new process
/// for the slot (SessionStart, restore, adoption) clears it.
fn record_interrupted(
    conn: &Connection,
    slot_id: &str,
    detail: &serde_json::Value,
    at_ms: i64,
) -> Result<bool> {
    let fresh = conn.execute(
        "UPDATE slots SET lost_reported_at = ?2 WHERE slot_id = ?1 AND lost_reported_at IS NULL",
        params![slot_id, at_ms],
    )?;
    if fresh == 0 {
        return Ok(false);
    }
    record_event(conn, slot_id, "interrupted", detail, at_ms)?;
    Ok(true)
}

/// Whether a slot never heard a word from the user: no prompt the hooks
/// saw, and none in any of its transcripts (an adopted slot's are only
/// there). Only a recorded transcript that is gone counts as empty; one
/// that can't be read proves nothing. With no transcript on record the
/// answer is `unrecorded`: nothing is proven when a session exits, while a
/// terminal letting go of a conversation that left with a background job
/// goes by the prompts alone, as it always has.
fn never_spoke(conn: &Connection, slot_id: &str, unrecorded: bool) -> Result<bool> {
    let prompt: Option<String> = conn
        .query_row(
            "SELECT last_prompt FROM slots WHERE slot_id = ?1",
            [slot_id],
            |r| r.get(0),
        )
        .optional()?
        .flatten();
    if prompt.is_some_and(|p| !p.is_empty()) {
        return Ok(false);
    }
    let mut stmt = conn.prepare(
        "SELECT transcript_path FROM slot_sessions
         WHERE slot_id = ?1 AND transcript_path IS NOT NULL",
    )?;
    let paths = stmt
        .query_map([slot_id], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if paths.is_empty() {
        return Ok(unrecorded);
    }
    Ok(paths
        .iter()
        .all(|p| match crate::transcript::has_prompt(Path::new(p)) {
            Ok(said) => !said,
            Err(e) => e.kind() == std::io::ErrorKind::NotFound,
        }))
}

/// [`never_spoke`] for a slot whose exit is in question: not already
/// closed, not archived, not Moss, without a name (one you named is kept),
/// and not on its way back (`restart`, `restore`).
fn silent(conn: &Connection, slot_id: &str, now_ms: i64) -> Result<bool> {
    let row: Option<(bool, Option<i64>)> = conn
        .query_row(
            "SELECT status <> 'closed' AND archived_at_ms IS NULL
                    AND COALESCE(role, '') <> ?2 AND COALESCE(name, '') = '',
                    restore_started_at
             FROM slots WHERE slot_id = ?1",
            params![slot_id, crate::moss::ROLE],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((open, restoring)) = row else {
        return Ok(false);
    };
    let returning = restoring.is_some_and(|t| now_ms - t < crate::restore::PENDING_WINDOW_MS);
    Ok(open && !returning && never_spoke(conn, slot_id, false)?)
}

/// Close a [`silent`] slot that stopped, recorded as `ended` (no news for
/// Moss). `reason` replaces the end reason when given.
fn close_if_silent(
    conn: &Connection,
    slot_id: &str,
    reason: Option<&str>,
    now_ms: i64,
) -> Result<bool> {
    if !silent(conn, slot_id, now_ms)? {
        return Ok(false);
    }
    conn.execute(
        "UPDATE slots SET status = 'closed', end_reason = COALESCE(?2, end_reason),
           ended_at = COALESCE(ended_at, ?3), busy = 0, osc_state = NULL, osc_updated_at = NULL
         WHERE slot_id = ?1",
        params![slot_id, reason, now_ms],
    )?;
    clear_attention(conn, slot_id)?;
    let raw: Option<String> = conn.query_row(
        "SELECT end_reason FROM slots WHERE slot_id = ?1",
        [slot_id],
        |r| r.get(0),
    )?;
    let detail = serde_json::json!({ "reason": raw, "silent": true });
    record_event(conn, slot_id, "ended", &detail, now_ms)?;
    Ok(true)
}

fn slot_name(conn: &Connection, slot_id: &str) -> Result<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT name FROM slots WHERE slot_id = ?1",
            [slot_id],
            |r| r.get::<_, Option<String>>(0),
        )
        .optional()?
        .flatten()
        .filter(|n| !n.is_empty()))
}

/// Names of the other open slots (not closed, not archived) of other
/// conversations than `slot_id`'s.
fn names_taken(conn: &Connection, slot_id: &str) -> Result<Vec<String>> {
    let mut stmt = conn.prepare(
        "SELECT o.name FROM slots o, slots me
         WHERE me.slot_id = ?1 AND o.slot_id <> me.slot_id
           AND o.session_id <> me.session_id AND o.name IS NOT NULL
           AND o.status <> 'closed' AND o.archived_at_ms IS NULL",
    )?;
    let taken = stmt
        .query_map([slot_id], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(taken)
}

/// `title`, or `title-2`, `title-3`… if another open slot has it.
fn fitted(conn: &Connection, slot_id: &str, title: &str) -> Result<String> {
    Ok(crate::naming::unique(
        title,
        &names_taken(conn, slot_id)?,
        None,
    ))
}

fn yields_name(conn: &Connection, slot_id: &str) -> Result<bool> {
    Ok(conn
        .query_row(
            "SELECT yields_name FROM slots WHERE slot_id = ?1",
            [slot_id],
            |r| r.get::<_, bool>(0),
        )
        .optional()?
        .unwrap_or(false))
}

/// The name a new slot is born with. A fork reports its parent's name,
/// written into its own transcript under its own id (Claude Code 2.1.319):
/// numbered `-2`, `-3` like `cc-moss new`. A slot whose name had to be
/// numbered gives way from then on ([`take_title`]).
fn birth_title(conn: &Connection, slot_id: &str, title: &str) -> Result<()> {
    let title = crate::naming::clean_name(title);
    if title.is_empty() {
        return Ok(());
    }
    let fit = fitted(conn, slot_id, &title)?;
    if fit != title {
        conn.execute(
            "UPDATE slots SET yields_name = 1 WHERE slot_id = ?1",
            [slot_id],
        )?;
    }
    rename(conn, slot_id, &fit, false, 0)
}

/// A name Claude Code reports for a slot later (hook payload, transcript).
/// A slot that gives way (background, or numbered at birth) keeps a name no
/// other open slot has: `title` numbered as needed, or its current name
/// while that is still `title` or that number, so repeated reports change
/// nothing. Any other slot takes `title` as is: it is your `/rename` (the
/// hook warns when the name is taken), and a slot that gives way and holds
/// the name is renumbered instead.
fn take_title(
    conn: &Connection,
    slot_id: &str,
    title: &str,
    announce: bool,
    at_ms: i64,
) -> Result<()> {
    let title = crate::naming::clean_name(title);
    if title.is_empty() {
        return Ok(());
    }
    if yields_name(conn, slot_id)? {
        let fit = fitted(conn, slot_id, &title)?;
        let now = slot_name(conn, slot_id)?;
        if now.as_deref() == Some(fit.as_str()) || now.as_deref() == Some(title.as_str()) {
            return Ok(());
        }
        return rename(conn, slot_id, &fit, announce, at_ms);
    }
    rename(conn, slot_id, &title, announce, at_ms)?;
    make_way(conn, slot_id, &title, at_ms)
}

/// Renumber the slots that give way and hold `name`, now that `slot_id`
/// (one you work in) took it.
fn make_way(conn: &Connection, slot_id: &str, name: &str, at_ms: i64) -> Result<()> {
    let mut stmt = conn.prepare(
        "SELECT o.slot_id FROM slots o, slots me
         WHERE me.slot_id = ?1 AND o.slot_id <> me.slot_id
           AND o.session_id <> me.session_id AND o.name = ?2 AND o.yields_name = 1
           AND o.status <> 'closed' AND o.archived_at_ms IS NULL",
    )?;
    let holders = stmt
        .query_map(params![slot_id, name], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for other in holders {
        let fit = fitted(conn, &other, name)?;
        rename(conn, &other, &fit, true, at_ms)?;
    }
    Ok(())
}

/// Set a slot's name; a change is recorded as `renamed` when `announce`.
fn rename(conn: &Connection, slot_id: &str, name: &str, announce: bool, at_ms: i64) -> Result<()> {
    // Names come from hook payloads and transcripts: no control or hidden
    // characters get in (they could fake a line or a name in the panel).
    let name = &crate::naming::clean_name(name);
    if name.is_empty() {
        return Ok(());
    }
    let from: Option<String> = conn
        .query_row(
            "SELECT name FROM slots WHERE slot_id = ?1",
            [slot_id],
            |r| r.get(0),
        )
        .optional()?
        .flatten();
    if from.as_deref() == Some(name) {
        return Ok(());
    }
    conn.execute(
        "UPDATE slots SET name = ?2 WHERE slot_id = ?1",
        params![slot_id, name],
    )?;
    if announce {
        let detail = serde_json::json!({ "from": from, "to": name });
        record_event(conn, slot_id, "renamed", &detail, at_ms)?;
    }
    Ok(())
}

fn clear_attention(conn: &Connection, slot_id: &str) -> Result<()> {
    conn.execute(
        "UPDATE slots SET attention = NULL WHERE slot_id = ?1 AND attention IS NOT NULL",
        [slot_id],
    )?;
    Ok(())
}

fn clear_osc(conn: &Connection, slot_id: &str) -> Result<()> {
    conn.execute(
        "UPDATE slots SET osc_state = NULL, osc_updated_at = NULL
         WHERE slot_id = ?1 AND (osc_state IS NOT NULL OR osc_updated_at IS NOT NULL)",
        [slot_id],
    )?;
    Ok(())
}

#[derive(Debug, Default, Clone, Copy)]
struct OptionalSlotColumns {
    osc_state: bool,
    osc_updated_at: bool,
    backend: bool,
    host_handle: bool,
    context_usage_json: bool,
    stop_notify_muted: bool,
}

#[cfg(test)]
fn has_osc_columns(conn: &Connection) -> Result<(bool, bool)> {
    let cols = optional_slot_columns(conn)?;
    Ok((cols.osc_state, cols.osc_updated_at))
}

fn optional_slot_columns(conn: &Connection) -> Result<OptionalSlotColumns> {
    let mut stmt = conn.prepare(
        "SELECT name FROM pragma_table_info('slots')
          WHERE name IN (
            'osc_state',
            'osc_updated_at',
            'backend',
            'host_handle',
            'context_usage_json',
            'stop_notify_muted'
          )",
    )?;
    let mut cols = OptionalSlotColumns::default();
    let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
    for col in rows {
        match col?.as_str() {
            "osc_state" => cols.osc_state = true,
            "osc_updated_at" => cols.osc_updated_at = true,
            "backend" => cols.backend = true,
            "host_handle" => cols.host_handle = true,
            "context_usage_json" => cols.context_usage_json = true,
            "stop_notify_muted" => cols.stop_notify_muted = true,
            _ => {}
        }
    }
    Ok(cols)
}

fn read_slots(conn: &Connection) -> Result<Vec<Slot>> {
    // Read-only handles (e.g. `whoami`, `wait`, `events --follow`) do not run
    // `ensure_columns`; tolerate legacy v2 DBs missing incremental columns.
    let cols = optional_slot_columns(conn)?;
    let osc_state_col = if cols.osc_state { "osc_state" } else { "NULL" };
    let osc_updated_at_col = if cols.osc_updated_at {
        "osc_updated_at"
    } else {
        "NULL"
    };
    let backend_col = if cols.backend { "backend" } else { "'tmux'" };
    let host_handle_col = if cols.host_handle {
        "host_handle"
    } else {
        "NULL"
    };
    let context_usage_col = if cols.context_usage_json {
        "context_usage_json"
    } else {
        "NULL"
    };
    let stop_notify_muted_col = if cols.stop_notify_muted {
        "stop_notify_muted"
    } else {
        "0"
    };
    let query = format!(
        "SELECT slot_id, agent, session_id, name, cwd, pid, pid_start,
                tmux_socket, tmux_session_id, tmux_session_name, tmux_pane,
                status, end_reason, created_at, last_active_at, ended_at,
                note_goal, note_state, note_text, launch_args, restore_started_at, busy, last_prompt,
                attention,
                (SELECT transcript_path FROM slot_sessions ss
                  WHERE ss.slot_id = slots.slot_id AND ss.session_id = slots.session_id),
                role, archived_at_ms, provider_started, provider_seen_keys, archived_by,
                {osc_state_col}, {osc_updated_at_col}, {backend_col}, {host_handle_col},
                {context_usage_col}, {stop_notify_muted_col}
         FROM slots ORDER BY created_at, slot_id"
    );
    let mut stmt = conn.prepare(&query)?;
    let rows = stmt.query_map([], |r| {
        let socket: Option<String> = r.get(7)?;
        let pane: Option<String> = r.get(10)?;
        let tmux = match (socket, pane) {
            (Some(socket), Some(pane_id)) => Some(TmuxLoc {
                socket,
                session_id: r.get(8)?,
                session_name: r.get(9)?,
                pane_id,
            }),
            _ => None,
        };
        let status: String = r.get(11)?;
        let backend_raw: Option<String> = r.get(32)?;
        let backend = backend_raw
            .as_deref()
            .and_then(BackendKind::parse)
            .unwrap_or_default();
        let context_usage_raw: Option<String> = r.get(34)?;
        let context_usage = context_usage_raw
            .as_deref()
            .and_then(|s| serde_json::from_str::<SlotContextUsage>(s).ok());
        let stop_notify_muted = r.get::<_, i64>(35).unwrap_or(0) != 0;
        Ok(Slot {
            slot_id: r.get(0)?,
            agent: r.get(1)?,
            session_id: r.get(2)?,
            session_ids: Vec::new(),
            name: r.get(3)?,
            cwd: r.get(4)?,
            pid: r.get(5)?,
            pid_start: r.get(6)?,
            tmux,
            status: Status::parse(&status),
            end_reason: r.get(12)?,
            notes: Notes {
                goal: r.get(16)?,
                state: r.get(17)?,
                note: r.get(18)?,
            },
            launch_args: serde_json::from_str(&r.get::<_, String>(19)?).unwrap_or_default(),
            restore_started_at_ms: r.get(20)?,
            busy: r.get(21)?,
            last_prompt: r.get(22)?,
            attention: r.get(23)?,
            transcript_path: r.get(24)?,
            role: r.get(25)?,
            created_at_ms: r.get(13)?,
            last_active_at_ms: r.get(14)?,
            ended_at_ms: r.get(15)?,
            archived_at_ms: r.get(26)?,
            provider_started: r.get(27)?,
            provider_seen_keys: r.get(28)?,
            archived_by: r.get(29)?,
            osc_state: r.get(30)?,
            osc_updated_at_ms: r.get(31)?,
            backend,
            host_handle: r.get(33)?,
            context_usage,
            stop_notify_muted,
        })
    })?;
    let mut slots = rows.collect::<rusqlite::Result<Vec<_>>>()?;
    let mut ids =
        conn.prepare("SELECT session_id FROM slot_sessions WHERE slot_id=?1 ORDER BY seq")?;
    for s in &mut slots {
        s.session_ids = ids
            .query_map([&s.slot_id], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
    }
    Ok(slots)
}

/// Switch to WAL once. Changing the journal mode needs an exclusive lock and
/// does not wait on the busy timeout, so concurrent first opens retry.
fn enable_wal(conn: &Connection) -> Result<()> {
    let mut last_err = None;
    for attempt in 0..20 {
        let mode: rusqlite::Result<String> =
            conn.pragma_query_value(None, "journal_mode", |r| r.get(0));
        match mode {
            Ok(m) if m.eq_ignore_ascii_case("wal") => return Ok(()),
            Ok(_) => match conn
                .pragma_update_and_check(None, "journal_mode", "WAL", |r| r.get::<_, String>(0))
            {
                Ok(m) if m.eq_ignore_ascii_case("wal") => return Ok(()),
                Ok(m) => last_err = Some(anyhow::anyhow!("journal_mode stayed {m}")),
                Err(e) => last_err = Some(e.into()),
            },
            Err(e) => last_err = Some(e.into()),
        }
        std::thread::sleep(Duration::from_millis(10 + attempt * 5));
    }
    Err(last_err
        .unwrap_or_else(|| anyhow::anyhow!("could not enable WAL"))
        .context("enable WAL"))
}

// ---------------------------------------------------------------- moss-team org graph

impl Registry {
    /// Read all persisted `moss-team` member records (empty when the table has
    /// not yet been created on an older read-only database).
    pub fn team_members(&self) -> Result<Vec<TeamMember>> {
        if !has_table(&self.conn, "team_members")? {
            return Ok(Vec::new());
        }
        let mut stmt = self.conn.prepare(
            "SELECT slot_id, parent_slot_id, org_role, team_group, enrolled, org_rev, injected_rev, updated_at_ms
               FROM team_members
              ORDER BY updated_at_ms DESC",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok(TeamMember {
                    slot_id: r.get(0)?,
                    parent_slot_id: r.get(1)?,
                    org_role: r.get(2)?,
                    team_group: r.get(3)?,
                    enrolled: r.get::<_, i64>(4)? != 0,
                    org_rev: r.get(5)?,
                    injected_rev: r.get(6)?,
                    updated_at_ms: r.get(7)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Read one `moss-team` member record by `slot_id`.
    pub fn team_member(&self, slot_id: &str) -> Result<Option<TeamMember>> {
        if !has_table(&self.conn, "team_members")? {
            return Ok(None);
        }
        Ok(self
            .conn
            .query_row(
                "SELECT slot_id, parent_slot_id, org_role, team_group, enrolled, org_rev, injected_rev, updated_at_ms
                   FROM team_members WHERE slot_id = ?1",
                [slot_id],
                |r| {
                    Ok(TeamMember {
                        slot_id: r.get(0)?,
                        parent_slot_id: r.get(1)?,
                        org_role: r.get(2)?,
                        team_group: r.get(3)?,
                        enrolled: r.get::<_, i64>(4)? != 0,
                        org_rev: r.get(5)?,
                        injected_rev: r.get(6)?,
                        updated_at_ms: r.get(7)?,
                    })
                },
            )
            .optional()?)
    }

    /// Read all lateral `moss-team` collaboration links.
    pub fn team_links(&self) -> Result<Vec<TeamLink>> {
        if !has_table(&self.conn, "team_links")? {
            return Ok(Vec::new());
        }
        let mut stmt = self.conn.prepare(
            "SELECT from_slot_id, to_slot_id, kind, note, created_at_ms
               FROM team_links
              ORDER BY created_at_ms ASC",
        )?;
        let rows = stmt
            .query_map([], |r| {
                let kind_raw: String = r.get(2)?;
                Ok(TeamLink {
                    from_slot_id: r.get(0)?,
                    to_slot_id: r.get(1)?,
                    kind: LinkKind::parse(&kind_raw),
                    note: r.get(3)?,
                    created_at_ms: r.get(4)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Enroll (or update) a session in `moss-team` and bump its `org_rev` so the
    /// next Claude/AGY hook injects its updated org charter cleanly.
    ///
    /// Rejects missing/closed/archived/Moss slots, unenrolled/dead parents,
    /// self-parenting, and ancestor cycles (`A -> B -> A`).
    pub fn team_enroll(
        &self,
        slot_id: &str,
        parent_slot_id: Option<&str>,
        org_role: Option<&str>,
        team_group: Option<&str>,
        now_ms: i64,
    ) -> Result<TeamMember> {
        let normalized_parent = parent_slot_id
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(MOSS_ROOT_ID);
        if normalized_parent == slot_id {
            anyhow::bail!("a session cannot report to itself");
        }
        let role = org_role.and_then(|r| sanitize_label(r, MAX_LABEL_CHARS));
        let group = team_group.and_then(|g| sanitize_label(g, MAX_LABEL_CHARS));

        let tx = self.write_tx()?;
        validate_active_non_moss_slot(&tx, slot_id)?;
        if normalized_parent != MOSS_ROOT_ID {
            validate_parent_enrolled(&tx, normalized_parent)?;
            validate_no_team_cycle(&tx, slot_id, normalized_parent)?;
        }
        type ExistingTeamEnrollRow = (
            Option<String>,
            Option<String>,
            Option<String>,
            i64,
            i64,
            i64,
        );
        let existing: Option<ExistingTeamEnrollRow> = tx
            .query_row(
                "SELECT parent_slot_id, org_role, team_group, enrolled, org_rev, injected_rev
                   FROM team_members WHERE slot_id = ?1",
                [slot_id],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                    ))
                },
            )
            .optional()?;
        let prev_parent = existing
            .as_ref()
            .filter(|(_, _, _, en, _, _)| *en != 0)
            .and_then(|(p, _, _, _, _, _)| p.clone());
        let (final_role, final_group, next_rev, injected_rev) = match existing {
            Some((_, prev_role, prev_group, _, prev_rev, prev_inj)) => (
                role.or(prev_role),
                group.or(prev_group),
                prev_rev.saturating_add(1),
                prev_inj,
            ),
            None => (role, group, 1, 0),
        };
        let parent_db = Some(normalized_parent.to_string());
        tx.execute(
            "INSERT INTO team_members
               (slot_id, parent_slot_id, org_role, team_group, enrolled, org_rev, injected_rev, updated_at_ms)
             VALUES (?1, ?2, ?3, ?4, 1, ?5, ?6, ?7)
             ON CONFLICT(slot_id) DO UPDATE SET
               parent_slot_id = excluded.parent_slot_id,
               org_role = excluded.org_role,
               team_group = excluded.team_group,
               enrolled = 1,
               org_rev = excluded.org_rev,
               updated_at_ms = excluded.updated_at_ms",
            params![
                slot_id,
                parent_db,
                final_role,
                final_group,
                next_rev,
                injected_rev,
                now_ms
            ],
        )?;
        // Bump new parent (and former parent if changed) so they learn about
        // subordinate roster updates on their next turn.
        if prev_parent.as_deref() != Some(normalized_parent) {
            if let Some(old_p) = prev_parent.as_deref() {
                if old_p != MOSS_ROOT_ID {
                    let _ = tx.execute(
                        "UPDATE team_members SET org_rev = org_rev + 1, updated_at_ms = ?2
                          WHERE slot_id = ?1 AND enrolled = 1",
                        params![old_p, now_ms],
                    );
                }
            }
        }
        if normalized_parent != MOSS_ROOT_ID {
            let _ = tx.execute(
                "UPDATE team_members SET org_rev = org_rev + 1, updated_at_ms = ?2
                  WHERE slot_id = ?1 AND enrolled = 1",
                params![normalized_parent, now_ms],
            );
        }
        tx.commit()?;
        Ok(TeamMember {
            slot_id: slot_id.to_string(),
            parent_slot_id: parent_db,
            org_role: final_role,
            team_group: final_group,
            enrolled: true,
            org_rev: next_rev,
            injected_rev,
            updated_at_ms: now_ms,
        })
    }

    /// Update an enrolled member's parent, role, and/or group (patch semantics:
    /// `None` leaves the field unchanged; `Some("")` clears role/group or resets
    /// parent to `moss`). Fails closed if `slot_id` is not currently enrolled.
    pub fn team_update_member(
        &self,
        slot_id: &str,
        parent_slot_id: Option<&str>,
        org_role: Option<&str>,
        team_group: Option<&str>,
        now_ms: i64,
    ) -> Result<TeamMember> {
        let tx = self.write_tx()?;
        type ExistingTeamUpdateRow = (
            Option<String>,
            Option<String>,
            Option<String>,
            i64,
            i64,
            i64,
        );
        let existing: Option<ExistingTeamUpdateRow> = tx
            .query_row(
                "SELECT parent_slot_id, org_role, team_group, enrolled, org_rev, injected_rev
                   FROM team_members WHERE slot_id = ?1",
                [slot_id],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                    ))
                },
            )
            .optional()?;
        let Some((prev_parent, prev_role, prev_group, prev_enrolled, prev_rev, injected_rev)) =
            existing
        else {
            anyhow::bail!("session `{slot_id}` is not enrolled in moss-team; enroll it first");
        };
        if prev_enrolled == 0 {
            anyhow::bail!("session `{slot_id}` is not enrolled in moss-team; enroll it first");
        }

        let next_parent = match parent_slot_id {
            Some(raw) => {
                let p = raw.trim();
                let target = if p.is_empty() { MOSS_ROOT_ID } else { p };
                if target == slot_id {
                    anyhow::bail!("a session cannot report to itself");
                }
                if target != MOSS_ROOT_ID {
                    validate_parent_enrolled(&tx, target)?;
                    validate_no_team_cycle(&tx, slot_id, target)?;
                }
                Some(target.to_string())
            }
            None => prev_parent
                .clone()
                .or_else(|| Some(MOSS_ROOT_ID.to_string())),
        };
        let next_role = match org_role {
            Some(raw) => sanitize_label(raw, MAX_LABEL_CHARS),
            None => prev_role.clone(),
        };
        let next_group = match team_group {
            Some(raw) => sanitize_label(raw, MAX_LABEL_CHARS),
            None => prev_group.clone(),
        };
        let changed = prev_parent != next_parent
            || prev_role != next_role
            || prev_group != next_group
            || prev_rev == 0;
        let next_rev = if changed {
            prev_rev.saturating_add(1)
        } else {
            prev_rev
        };
        tx.execute(
            "UPDATE team_members
                SET parent_slot_id = ?2,
                    org_role = ?3,
                    team_group = ?4,
                    org_rev = ?5,
                    updated_at_ms = ?6
              WHERE slot_id = ?1 AND enrolled = 1",
            params![
                slot_id,
                next_parent,
                next_role,
                next_group,
                next_rev,
                now_ms
            ],
        )?;
        if prev_parent != next_parent {
            for p in [prev_parent.as_deref(), next_parent.as_deref()]
                .into_iter()
                .flatten()
            {
                if p != MOSS_ROOT_ID {
                    let _ = tx.execute(
                        "UPDATE team_members SET org_rev = org_rev + 1, updated_at_ms = ?2
                          WHERE slot_id = ?1 AND enrolled = 1",
                        params![p, now_ms],
                    );
                }
            }
        }
        tx.commit()?;
        Ok(TeamMember {
            slot_id: slot_id.to_string(),
            parent_slot_id: next_parent,
            org_role: next_role,
            team_group: next_group,
            enrolled: true,
            org_rev: next_rev,
            injected_rev,
            updated_at_ms: now_ms,
        })
    }

    /// Remove a session from active org enrollment (moves it back to unmanaged/orphan).
    /// Any direct subordinates are re-parented to `moss`, former parent and linked peers
    /// receive an `org_rev` bump, and stale `org_role` / `team_group` are cleared.
    pub fn team_unenroll(&self, slot_id: &str, now_ms: i64) -> Result<()> {
        let tx = self.write_tx()?;
        let prev_parent: Option<String> = tx
            .query_row(
                "SELECT parent_slot_id FROM team_members WHERE slot_id = ?1 AND enrolled = 1",
                [slot_id],
                |r| r.get(0),
            )
            .optional()?
            .flatten();

        let mut linked_peers: Vec<String> = {
            let mut stmt = tx.prepare(
                "SELECT from_slot_id, to_slot_id FROM team_links
                  WHERE from_slot_id = ?1 OR to_slot_id = ?1",
            )?;
            let rows = stmt
                .query_map([slot_id], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let mut out = Vec::new();
            for (a, b) in rows {
                let other = if a == slot_id { b } else { a };
                if other != slot_id && !out.contains(&other) {
                    out.push(other);
                }
            }
            out
        };
        if let Some(p) = prev_parent.as_deref().map(str::trim) {
            if !p.is_empty()
                && p != MOSS_ROOT_ID
                && p != slot_id
                && !linked_peers.iter().any(|x| x == p)
            {
                linked_peers.push(p.to_string());
            }
        }

        tx.execute(
            "UPDATE team_members SET parent_slot_id = ?2, org_rev = org_rev + 1, updated_at_ms = ?3
              WHERE parent_slot_id = ?1 AND enrolled = 1",
            params![slot_id, MOSS_ROOT_ID, now_ms],
        )?;
        tx.execute(
            "DELETE FROM team_links WHERE from_slot_id = ?1 OR to_slot_id = ?1",
            [slot_id],
        )?;
        for affected in &linked_peers {
            let _ = tx.execute(
                "UPDATE team_members SET org_rev = org_rev + 1, updated_at_ms = ?2
                  WHERE slot_id = ?1 AND enrolled = 1",
                params![affected, now_ms],
            );
        }
        tx.execute(
            "UPDATE team_members
                SET enrolled = 0, parent_slot_id = NULL, org_role = NULL, team_group = NULL, updated_at_ms = ?2
              WHERE slot_id = ?1",
            params![slot_id, now_ms],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Add a symmetric lateral collaboration link between two active enrolled
    /// non-Moss sessions and bump both sessions' `org_rev` so they receive the
    /// updated peer roster.
    pub fn team_add_link(
        &self,
        slot_a: &str,
        slot_b: &str,
        kind: LinkKind,
        note: Option<&str>,
        now_ms: i64,
    ) -> Result<TeamLink> {
        if slot_a.trim().is_empty() || slot_b.trim().is_empty() {
            anyhow::bail!("both session ids are required");
        }
        if slot_a == slot_b {
            anyhow::bail!("cannot link a session to itself");
        }
        let (from, to) = canonical_peer_pair(slot_a, slot_b);
        let clean_note = note.and_then(|n| sanitize_label(n, MAX_NOTE_CHARS));
        let tx = self.write_tx()?;
        validate_active_enrolled_member(&tx, from)?;
        validate_active_enrolled_member(&tx, to)?;
        tx.execute(
            "INSERT INTO team_links (from_slot_id, to_slot_id, kind, note, created_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(from_slot_id, to_slot_id, kind) DO UPDATE SET
               note = excluded.note,
               created_at_ms = excluded.created_at_ms",
            params![from, to, kind.as_str(), clean_note, now_ms],
        )?;
        for sid in [from, to] {
            let _ = tx.execute(
                "UPDATE team_members SET org_rev = org_rev + 1, updated_at_ms = ?2
                  WHERE slot_id = ?1 AND enrolled = 1",
                params![sid, now_ms],
            );
        }
        tx.commit()?;
        Ok(TeamLink {
            from_slot_id: from.to_string(),
            to_slot_id: to.to_string(),
            kind,
            note: clean_note,
            created_at_ms: now_ms,
        })
    }

    /// Remove any lateral link between `slot_a` and `slot_b`.
    pub fn team_remove_link(&self, slot_a: &str, slot_b: &str, now_ms: i64) -> Result<usize> {
        let (from, to) = canonical_peer_pair(slot_a, slot_b);
        let tx = self.write_tx()?;
        let removed = tx.execute(
            "DELETE FROM team_links
              WHERE (from_slot_id = ?1 AND to_slot_id = ?2)
                 OR (from_slot_id = ?2 AND to_slot_id = ?1)",
            params![from, to],
        )?;
        if removed > 0 {
            for sid in [from, to] {
                let _ = tx.execute(
                    "UPDATE team_members SET org_rev = org_rev + 1, updated_at_ms = ?2
                      WHERE slot_id = ?1 AND enrolled = 1",
                    params![sid, now_ms],
                );
            }
        }
        tx.commit()?;
        Ok(removed)
    }

    /// Ensure `org_rev > injected_rev` for an enrolled member so a forced sync
    /// (`cc-moss team sync --force` / `POST /api/v1/team/sync { force: true }`)
    /// triggers charter re-injection on the very next hook.
    pub fn team_prepare_force_sync(&self, slot_id: &str) -> Result<bool> {
        let tx = self.write_tx()?;
        let changed = tx.execute(
            "UPDATE team_members
                SET injected_rev = CASE WHEN org_rev > 0 THEN org_rev - 1 ELSE 0 END
              WHERE slot_id = ?1 AND enrolled = 1 AND injected_rev >= org_rev",
            [slot_id],
        )?;
        tx.commit()?;
        Ok(changed == 1)
    }

    /// Persist a one-time `cc-moss new` org launch intent and return its CSPRNG
    /// reservation token. Prunes expired intents atomically inside `BEGIN IMMEDIATE`.
    pub fn team_create_launch_intent(
        &self,
        expected_slot_id: Option<&str>,
        parent_slot_id: &str,
        org_role: Option<&str>,
        team_group: Option<&str>,
        peers: &[String],
        now_ms: i64,
    ) -> Result<String> {
        let normalized_parent = {
            let p = parent_slot_id.trim();
            if p.is_empty() {
                MOSS_ROOT_ID
            } else {
                p
            }
        };
        let clean_role = org_role.and_then(|r| sanitize_label(r, MAX_LABEL_CHARS));
        let clean_group = team_group.and_then(|g| sanitize_label(g, MAX_LABEL_CHARS));
        let mut clean_peers = Vec::new();
        for p in peers {
            let trimmed = p.trim();
            if !trimmed.is_empty() && !clean_peers.iter().any(|x| x == trimmed) {
                clean_peers.push(trimmed.to_string());
            }
        }
        let peers_json = serde_json::to_string(&clean_peers)?;
        let token = format!(
            "{}{}",
            crate::slack::untrusted::generate_boundary_id(),
            crate::slack::untrusted::generate_boundary_id()
        );
        let tx = self.write_tx()?;
        let cutoff = now_ms.saturating_sub(TEAM_LAUNCH_INTENT_TTL_MS);
        tx.execute(
            "DELETE FROM team_launch_intents WHERE created_at_ms < ?1",
            [cutoff],
        )?;
        tx.execute(
            "INSERT INTO team_launch_intents
               (token, expected_slot_id, parent_slot_id, org_role, team_group, peers_json, created_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                token,
                expected_slot_id,
                normalized_parent,
                clean_role,
                clean_group,
                peers_json,
                now_ms
            ],
        )?;
        tx.commit()?;
        Ok(token)
    }

    /// Atomically consume a one-time `team_launch_intents` reservation inside
    /// `BEGIN IMMEDIATE`. Returns `Ok(None)` when the token is missing, expired,
    /// already consumed, or bound to a different `expected_slot_id`.
    pub fn team_consume_launch_intent(
        &self,
        token: &str,
        actual_slot_id: &str,
        now_ms: i64,
    ) -> Result<Option<TeamLaunchIntent>> {
        let trimmed = token.trim();
        if trimmed.is_empty() {
            return Ok(None);
        }
        let tx = self.write_tx()?;
        if !has_table(&tx, "team_launch_intents")? {
            return Ok(None);
        }
        type IntentRow = (
            Option<String>,
            String,
            Option<String>,
            Option<String>,
            String,
            i64,
        );
        let row: Option<IntentRow> = tx
            .query_row(
                "SELECT expected_slot_id, parent_slot_id, org_role, team_group, peers_json, created_at_ms
                   FROM team_launch_intents WHERE token = ?1",
                [trimmed],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                    ))
                },
            )
            .optional()?;
        let Some((
            expected_slot_id,
            parent_slot_id,
            org_role,
            team_group,
            peers_json,
            created_at_ms,
        )) = row
        else {
            return Ok(None);
        };
        let expired = now_ms.saturating_sub(created_at_ms) > TEAM_LAUNCH_INTENT_TTL_MS
            || created_at_ms > now_ms.saturating_add(60_000);
        if expired {
            tx.execute(
                "DELETE FROM team_launch_intents WHERE token = ?1",
                [trimmed],
            )?;
            tx.commit()?;
            return Ok(None);
        }
        if let Some(ref exp) = expected_slot_id {
            if exp != actual_slot_id {
                return Ok(None);
            }
        }
        tx.execute(
            "DELETE FROM team_launch_intents WHERE token = ?1",
            [trimmed],
        )?;
        tx.commit()?;
        let peers: Vec<String> = serde_json::from_str(&peers_json).unwrap_or_default();
        Ok(Some(TeamLaunchIntent {
            token: trimmed.to_string(),
            expected_slot_id,
            parent_slot_id,
            org_role,
            team_group,
            peers,
            created_at_ms,
        }))
    }

    /// Delete an unused launch intent (e.g. when spawning the process failed).
    pub fn team_delete_launch_intent(&self, token: &str) -> Result<()> {
        let trimmed = token.trim();
        if trimmed.is_empty() {
            return Ok(());
        }
        let tx = self.write_tx()?;
        if has_table(&tx, "team_launch_intents")? {
            tx.execute(
                "DELETE FROM team_launch_intents WHERE token = ?1",
                [trimmed],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Record that `slot_id`'s hook has injected org charter revision `rev`.
    pub fn team_mark_injected(&self, slot_id: &str, rev: i64) -> Result<()> {
        let conn = self.write()?;
        conn.execute(
            "UPDATE team_members SET injected_rev = MAX(injected_rev, ?2) WHERE slot_id = ?1",
            params![slot_id, rev],
        )?;
        Ok(())
    }

    /// Return `true` when `candidate_slot_id` is an enrolled strict descendant
    /// of `ancestor_slot_id` in the `moss-team` hierarchy (walking up to 64 hops).
    pub fn team_is_descendant(
        &self,
        ancestor_slot_id: &str,
        candidate_slot_id: &str,
    ) -> Result<bool> {
        if ancestor_slot_id.is_empty()
            || candidate_slot_id.is_empty()
            || ancestor_slot_id == candidate_slot_id
        {
            return Ok(false);
        }
        if !has_table(&self.conn, "team_members")? {
            return Ok(false);
        }
        let mut cursor = candidate_slot_id.to_string();
        let mut hops = 0usize;
        while cursor != MOSS_ROOT_ID && hops < 64 {
            let row: Option<(Option<String>, i64)> = self
                .conn
                .query_row(
                    "SELECT parent_slot_id, enrolled FROM team_members WHERE slot_id = ?1",
                    [&cursor],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            let Some((parent_opt, enrolled)) = row else {
                return Ok(false);
            };
            if enrolled == 0 {
                return Ok(false);
            }
            match parent_opt.as_deref().map(str::trim) {
                Some(p) if !p.is_empty() => {
                    if p == ancestor_slot_id {
                        return Ok(true);
                    }
                    cursor = p.to_string();
                }
                _ => return Ok(false),
            }
            hops += 1;
        }
        Ok(false)
    }

    /// Return `true` when `candidate_slot_id` is `root_slot_id` itself or an
    /// enrolled strict descendant of `root_slot_id`.
    pub fn team_is_in_subtree(&self, root_slot_id: &str, candidate_slot_id: &str) -> Result<bool> {
        if root_slot_id == candidate_slot_id {
            return Ok(true);
        }
        self.team_is_descendant(root_slot_id, candidate_slot_id)
    }
}

fn has_table(conn: &Connection, table: &str) -> Result<bool> {
    Ok(conn
        .prepare("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1")?
        .exists([table])?)
}

fn validate_active_non_moss_slot(conn: &Connection, slot_id: &str) -> Result<()> {
    let row: Option<(String, Option<i64>, Option<String>)> = conn
        .query_row(
            "SELECT status, archived_at_ms, role FROM slots WHERE slot_id = ?1",
            [slot_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let Some((status, archived_at_ms, role)) = row else {
        anyhow::bail!("session `{slot_id}` does not exist");
    };
    if role.as_deref() == Some(crate::moss::ROLE) {
        anyhow::bail!("moss-kube cannot be enrolled or linked as a subordinate session");
    }
    if status == "closed" || archived_at_ms.is_some() {
        anyhow::bail!("session `{slot_id}` is closed or archived");
    }
    Ok(())
}

fn validate_active_enrolled_member(conn: &Connection, slot_id: &str) -> Result<()> {
    validate_active_non_moss_slot(conn, slot_id)?;
    let enrolled: Option<i64> = conn
        .query_row(
            "SELECT enrolled FROM team_members WHERE slot_id = ?1",
            [slot_id],
            |r| r.get(0),
        )
        .optional()?;
    if enrolled != Some(1) {
        anyhow::bail!("session `{slot_id}` is not enrolled in moss-team; enroll it first");
    }
    Ok(())
}

fn validate_parent_enrolled(conn: &Connection, parent_slot_id: &str) -> Result<()> {
    let row: Option<(i64, String, Option<i64>, Option<String>)> = conn
        .query_row(
            "SELECT m.enrolled, s.status, s.archived_at_ms, s.role
               FROM team_members m
               JOIN slots s ON s.slot_id = m.slot_id
              WHERE m.slot_id = ?1",
            [parent_slot_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    let Some((enrolled, status, archived_at_ms, role)) = row else {
        anyhow::bail!(
            "parent session `{parent_slot_id}` is not enrolled in moss-team; enroll it first or attach under `moss`"
        );
    };
    if enrolled != 1 {
        anyhow::bail!(
            "parent session `{parent_slot_id}` is not enrolled in moss-team; enroll it first or attach under `moss`"
        );
    }
    if role.as_deref() == Some(crate::moss::ROLE) {
        anyhow::bail!("use `moss` as the root parent instead of Moss's slot id");
    }
    if status == "closed" || archived_at_ms.is_some() {
        anyhow::bail!(
            "parent session `{parent_slot_id}` is closed or archived and cannot act as a superior"
        );
    }
    Ok(())
}

fn validate_no_team_cycle(conn: &Connection, slot_id: &str, new_parent: &str) -> Result<()> {
    let mut cursor = new_parent.to_string();
    let mut hops = 0usize;
    while cursor != MOSS_ROOT_ID {
        if hops >= 64 {
            anyhow::bail!("team hierarchy exceeds max depth (64) or contains a cycle");
        }
        if cursor == slot_id {
            anyhow::bail!("org hierarchy cycle detected: `{new_parent}` is already a descendant of `{slot_id}`");
        }
        let next: Option<Option<String>> = conn
            .query_row(
                "SELECT parent_slot_id FROM team_members WHERE slot_id = ?1",
                [&cursor],
                |r| r.get(0),
            )
            .optional()?;
        match next.flatten() {
            Some(p) if !p.is_empty() => cursor = p,
            _ => break,
        }
        hops += 1;
    }
    Ok(())
}

/// Fields that arrived after schema 1 was first released. The database stays
/// readable by older binaries because they ignore columns they do not ask for,
/// so missing columns are added in place.
fn ensure_columns(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS api_results (
        slot_id TEXT PRIMARY KEY, session_id TEXT NOT NULL, path TEXT NOT NULL,
        generation TEXT NOT NULL, stamp TEXT NOT NULL, position INTEGER NOT NULL,
        failure TEXT, cleared INTEGER NOT NULL DEFAULT 0
    )",
    )?;

    if !conn
        .prepare("SELECT 1 FROM pragma_table_info('api_results') WHERE name='model_evidence'")?
        .exists([])?
    {
        if let Err(error) =
            conn.execute_batch("ALTER TABLE api_results ADD COLUMN model_evidence TEXT")
        {
            // 并发首次打开可先由其他连接完成迁移；只忽略已确实存在的列。
            if !conn
                .prepare(
                    "SELECT 1 FROM pragma_table_info('api_results') WHERE name='model_evidence'",
                )?
                .exists([])?
            {
                return Err(error.into());
            }
        }
    }

    for (column, ddl) in [
        ("restore_started_at", "restore_started_at INTEGER"),
        ("busy", "busy INTEGER NOT NULL DEFAULT 0"),
        ("last_prompt", "last_prompt TEXT"),
        (
            "name_scanned_to",
            "name_scanned_to INTEGER NOT NULL DEFAULT 0",
        ),
        // After 0.1.1: why the session waits for the user, if it does.
        ("attention", "attention TEXT"),
        // After 0.1.1: when this slot's current interruption was reported.
        ("lost_reported_at", "lost_reported_at INTEGER"),
        // After 0.2.2: what cc-moss runs the session as (`moss`).
        ("role", "role TEXT"),
        // After 0.3.0: when the session was archived (none: in the list).
        ("archived_at_ms", "archived_at_ms INTEGER"),
        // Who archived it: `auto`, `you` or `moss`.
        ("archived_by", "archived_by TEXT"),
        // After 0.3.0: the API provider the session started with (key
        // names, host and models as JSON; never a key's value), and every
        // provider key name seen in the settings while it ran.
        ("provider_started", "provider_started TEXT"),
        ("provider_seen_keys", "provider_seen_keys TEXT"),
        // After 0.3.9: the slot gives way when another wants its name
        // (background, or numbered at birth).
        ("yields_name", "yields_name INTEGER NOT NULL DEFAULT 0"),
        // Protocol-first status layer (OSC 7501): canonical ActivityState token and timestamp.
        ("osc_state", "osc_state TEXT"),
        ("osc_updated_at", "osc_updated_at INTEGER"),
        // Pluggable host multiplexer backend (default: tmux) and serialized HostHandle JSON.
        ("backend", "backend TEXT NOT NULL DEFAULT 'tmux'"),
        ("host_handle", "host_handle TEXT"),
        // Timestamp of explicit attention clearing (fast-deny Notification race guard).
        ("attention_cleared_at_ms", "attention_cleared_at_ms INTEGER"),
        // Round 2 (008-moss-team): context window usage JSON and per-slot Stop mute toggle.
        ("context_usage_json", "context_usage_json TEXT"),
        (
            "stop_notify_muted",
            "stop_notify_muted INTEGER NOT NULL DEFAULT 0",
        ),
    ] {
        let present = conn
            .prepare("SELECT 1 FROM pragma_table_info('slots') WHERE name = ?1")?
            .exists([column])?;
        if !present {
            // Another process may add it first; that is fine.
            let _ = conn.execute_batch(&format!("ALTER TABLE slots ADD COLUMN {ddl}"));
        }
    }
    // After 0.1.1: the event stream. Added without a version bump: 0.1.x reads and
    // writes the slots as before and simply records no events.
    if !has_events_table(conn)? {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS events (
               seq INTEGER PRIMARY KEY AUTOINCREMENT,
               slot_id TEXT NOT NULL,
               kind TEXT NOT NULL,
               detail TEXT NOT NULL DEFAULT '{}',
               at INTEGER NOT NULL
             );
             CREATE INDEX IF NOT EXISTS events_slot ON events(slot_id, seq);
             CREATE INDEX IF NOT EXISTS events_at ON events(at);",
        )?;
    }
    // 008-moss-team: Host-mode org hierarchy & peer collaboration graph.
    // Added idempotently without bumping SCHEMA_VERSION so older binaries keep reading slots cleanly.
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS team_members (
           slot_id        TEXT PRIMARY KEY,
           parent_slot_id TEXT,
           org_role       TEXT,
           team_group     TEXT,
           enrolled       INTEGER NOT NULL DEFAULT 1,
           org_rev        INTEGER NOT NULL DEFAULT 1,
           injected_rev   INTEGER NOT NULL DEFAULT 0,
           updated_at_ms  INTEGER NOT NULL
         );
         CREATE INDEX IF NOT EXISTS team_members_parent ON team_members(parent_slot_id);
         CREATE TABLE IF NOT EXISTS team_links (
           from_slot_id  TEXT NOT NULL,
           to_slot_id    TEXT NOT NULL,
           kind          TEXT NOT NULL DEFAULT 'peer',
           note          TEXT,
           created_at_ms INTEGER NOT NULL,
           PRIMARY KEY (from_slot_id, to_slot_id, kind)
         );
         CREATE INDEX IF NOT EXISTS team_links_to ON team_links(to_slot_id);
         CREATE TABLE IF NOT EXISTS team_launch_intents (
           token            TEXT PRIMARY KEY,
           expected_slot_id TEXT,
           parent_slot_id   TEXT NOT NULL,
           org_role         TEXT,
           team_group       TEXT,
           peers_json       TEXT NOT NULL DEFAULT '[]',
           created_at_ms    INTEGER NOT NULL
         );",
    )?;
    Ok(())
}

fn migrate(conn: &mut Connection) -> Result<()> {
    let version: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if version >= SCHEMA_VERSION {
        return Ok(());
    }
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    // Re-check inside the write lock: another hook may have migrated first.
    let version: i64 = tx.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if version < 1 {
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS slots (
               slot_id TEXT PRIMARY KEY,
               agent TEXT NOT NULL,
               session_id TEXT NOT NULL,
               name TEXT,
               cwd TEXT NOT NULL,
               pid INTEGER,
               pid_start TEXT,
               tmux_socket TEXT,
               tmux_session_id TEXT,
               tmux_session_name TEXT,
               tmux_pane TEXT,
               launch_args TEXT NOT NULL DEFAULT '[]',
               note_goal TEXT,
               note_state TEXT,
               note_text TEXT,
               status TEXT NOT NULL CHECK (status IN ('running','closed','interrupted')),
               restore_started_at INTEGER,
               busy INTEGER NOT NULL DEFAULT 0,
               last_prompt TEXT,
               name_scanned_to INTEGER NOT NULL DEFAULT 0,
               end_reason TEXT,
               created_at INTEGER NOT NULL,
               last_active_at INTEGER NOT NULL,
               ended_at INTEGER
             );
             CREATE INDEX IF NOT EXISTS slots_pid ON slots(pid, status);
             CREATE TABLE IF NOT EXISTS slot_sessions (
               slot_id TEXT NOT NULL REFERENCES slots(slot_id),
               session_id TEXT NOT NULL,
               seq INTEGER NOT NULL,
               transcript_path TEXT,
               PRIMARY KEY (slot_id, session_id)
             );
             CREATE INDEX IF NOT EXISTS slot_sessions_session ON slot_sessions(session_id);
             PRAGMA user_version = 1;",
        )?;
    }
    if version < 2 {
        crate::process_binding::migrate(&tx)?;
        tx.pragma_update(None, "user_version", 2)?;
    }
    tx.commit()?;
    Ok(())
}

/// SQL predicate "this row belongs to the calling process". A process is its
/// pid *and* its start time: if either side's start time is unknown we cannot
/// tell a reused pid from the same process, so the answer is no.
const SAME_PROCESS: &str =
    "(pid = :pid AND pid_start IS NOT NULL AND :pid_start IS NOT NULL AND pid_start = :pid_start)";

fn sql(template: &str) -> String {
    template.replace("{SAME}", SAME_PROCESS)
}

/// A slot that has ever used `session_id`. If several have (two processes on
/// one conversation), prefer the caller's own, then the most recently active.
fn slot_by_session(conn: &Connection, session_id: &str, ctx: &Context) -> Result<Option<String>> {
    Ok(conn
        .query_row(
            &sql(
                "SELECT s.slot_id FROM slot_sessions ss JOIN slots s ON s.slot_id = ss.slot_id
                  WHERE ss.session_id = :sid
                  ORDER BY {SAME} DESC, s.last_active_at DESC LIMIT 1",
            ),
            named_params! {":sid": session_id, ":pid": ctx.pid, ":pid_start": ctx.pid_start},
            |r| r.get(0),
        )
        .optional()?)
}

/// The slot whose *current* id is `session_id`, preferring the caller's own
/// slot when two processes share a conversation.
fn current_slot(conn: &Connection, session_id: &str, ctx: &Context) -> Result<Option<String>> {
    Ok(conn
        .query_row(
            &sql("SELECT slot_id FROM slots WHERE session_id = :sid
                  ORDER BY {SAME} DESC, last_active_at DESC LIMIT 1"),
            named_params! {":sid": session_id, ":pid": ctx.pid, ":pid_start": ctx.pid_start},
            |r| r.get(0),
        )
        .optional()?)
}

/// The running slot of the calling process (strict identity), else the
/// running slot in the same tmux pane.
fn running_slot_of_process(conn: &Connection, ctx: &Context) -> Result<Option<String>> {
    let by_process = conn
        .query_row(
            &sql(
                "SELECT slot_id FROM slots WHERE status = 'running' AND {SAME}
                  ORDER BY last_active_at DESC LIMIT 1",
            ),
            named_params! {":pid": ctx.pid, ":pid_start": ctx.pid_start},
            |r| r.get(0),
        )
        .optional()?;
    if by_process.is_some() {
        return Ok(by_process);
    }
    let Some(t) = ctx.tmux.as_ref() else {
        return Ok(None);
    };
    // Pane ids restart at %0 with a new tmux server, so the pane alone is not
    // an identity: use it only when the pids cannot prove a different process.
    Ok(conn
        .query_row(
            "SELECT slot_id FROM slots
             WHERE tmux_socket = :socket AND tmux_pane = :pane AND status = 'running'
               AND (:pid IS NULL OR pid IS NULL
                    OR (pid = :pid AND (pid_start IS NULL OR :pid_start IS NULL)))
             ORDER BY last_active_at DESC LIMIT 1",
            named_params! {":socket": t.socket, ":pane": t.pane_id, ":pid": ctx.pid, ":pid_start": ctx.pid_start},
            |r| r.get(0),
        )
        .optional()?)
}

struct Owner {
    status: String,
    pid: Option<u32>,
    pid_start: Option<String>,
    same_process: bool,
    restore_started_at: Option<i64>,
}

fn owner(conn: &Connection, slot_id: &str, ctx: &Context) -> Result<Owner> {
    Ok(conn.query_row(
        &sql("SELECT status, pid, pid_start, {SAME}, restore_started_at
              FROM slots WHERE slot_id = :slot"),
        named_params! {":slot": slot_id, ":pid": ctx.pid, ":pid_start": ctx.pid_start},
        |r| {
            Ok(Owner {
                status: r.get(0)?,
                pid: r.get(1)?,
                pid_start: r.get(2)?,
                same_process: r.get::<_, Option<bool>>(3)?.unwrap_or(false),
                restore_started_at: r.get(4)?,
            })
        },
    )?)
}

/// True if the slot is running under a different process that is still alive.
fn owned_by_other_live_process(
    conn: &Connection,
    slot_id: &str,
    ctx: &Context,
    is_alive: IsAlive,
    adopt_restore: bool,
) -> Result<bool> {
    let o = owner(conn, slot_id, ctx)?;
    let just_restored = o
        .restore_started_at
        .is_some_and(|t| ctx.now_ms - t < crate::restore::PENDING_WINDOW_MS);
    if adopt_restore && just_restored {
        // `cc-moss restore` launched this slot moments ago; its SessionStart
        // may come from a wrapper's child rather than the pane process we
        // recorded. Only that resume, and only within the window, may adopt.
        return Ok(false);
    }
    Ok(o.status == "running"
        && !o.same_process
        && o.pid
            .is_some_and(|pid| is_alive(pid, o.pid_start.as_deref())))
}

/// One process runs one conversation: other running slots of exactly this
/// process were switched away from (F11). Unknown start times close nothing.
fn close_other_slots_of_process(conn: &Connection, keep: &str, ctx: &Context) -> Result<()> {
    conn.execute(
        &sql("UPDATE slots SET status = 'closed', end_reason = 'switched', ended_at = :now,
                osc_state = NULL, osc_updated_at = NULL
              WHERE slot_id <> :keep AND status = 'running' AND {SAME}"),
        named_params! {":keep": keep, ":now": ctx.now_ms, ":pid": ctx.pid, ":pid_start": ctx.pid_start},
    )?;
    Ok(())
}

/// Record activity. An event from a *different* process on a slot that is not
/// held by a live process means a SessionStart(resume) was lost: adopt the
/// caller so the slot is not offered for restore again. The slot's own
/// process never revives a closed slot.
fn touch_and_repair(
    conn: &Connection,
    slot_id: &str,
    ctx: &Context,
    is_alive: IsAlive,
) -> Result<()> {
    conn.execute(
        "UPDATE slots SET last_active_at = ?2 WHERE slot_id = ?1",
        params![slot_id, ctx.now_ms],
    )?;
    let Some(pid) = ctx.pid else { return Ok(()) };
    let o = owner(conn, slot_id, ctx)?;
    if o.same_process || owned_by_other_live_process(conn, slot_id, ctx, is_alive, false)? {
        return Ok(());
    }
    if o.status == "running"
        && o.pid == Some(pid)
        && (o.pid_start.is_none() || ctx.pid_start.is_none())
    {
        // Same pid, identity unprovable: leave it alone rather than guess.
        return Ok(());
    }
    conn.execute(
        "UPDATE slots SET pid = ?2, pid_start = ?3, status = 'running', end_reason = NULL, ended_at = NULL,
           restore_started_at = NULL, lost_reported_at = NULL, archived_at_ms = NULL,
           osc_state = NULL, osc_updated_at = NULL
         WHERE slot_id = ?1",
        params![slot_id, pid, ctx.pid_start],
    )?;
    if ctx.tmux.is_some() {
        set_tmux(conn, slot_id, ctx.tmux.as_ref())?;
    }
    Ok(())
}

/// Where a slot runs in tmux; `None` forgets it. A location whose session
/// id or name could not be looked up (the hook's lookup is best effort)
/// keeps what was known about the same socket and pane, rather than
/// erasing what restore or an earlier hook recorded.
fn set_tmux(conn: &Connection, slot_id: &str, tmux: Option<&TmuxLoc>) -> Result<()> {
    let Some(loc) = tmux else {
        conn.execute(
            "UPDATE slots SET
               tmux_socket = NULL, tmux_session_id = NULL, tmux_session_name = NULL,
               tmux_pane = NULL, host_handle = NULL
             WHERE slot_id = ?1",
            [slot_id],
        )?;
        return Ok(());
    };
    struct ExistingTmux {
        socket: Option<String>,
        session_id: Option<String>,
        session_name: Option<String>,
        pane: Option<String>,
    }
    let existing = conn
        .query_row(
            "SELECT tmux_socket, tmux_session_id, tmux_session_name, tmux_pane
               FROM slots WHERE slot_id = ?1",
            [slot_id],
            |r| {
                Ok(ExistingTmux {
                    socket: r.get(0)?,
                    session_id: r.get(1)?,
                    session_name: r.get(2)?,
                    pane: r.get(3)?,
                })
            },
        )
        .optional()?;
    let Some(ExistingTmux {
        socket: existing_socket,
        session_id: existing_sid,
        session_name: existing_sname,
        pane: existing_pane,
    }) = existing
    else {
        return Ok(());
    };
    let same_pane = existing_socket.as_deref() == Some(loc.socket.as_str())
        && existing_pane.as_deref() == Some(loc.pane_id.as_str());
    let merged_sid = loc
        .session_id
        .clone()
        .or_else(|| same_pane.then_some(existing_sid).flatten());
    let merged_sname = loc
        .session_name
        .clone()
        .or_else(|| same_pane.then_some(existing_sname).flatten());
    let merged = TmuxLoc {
        socket: loc.socket.clone(),
        session_id: merged_sid.clone(),
        session_name: merged_sname.clone(),
        pane_id: loc.pane_id.clone(),
    };
    let encoded_handle = HostHandle::from_tmux_loc(&merged).encode();
    conn.execute(
        "UPDATE slots SET
           tmux_socket = ?2, tmux_session_id = ?3, tmux_session_name = ?4,
           tmux_pane = ?5, backend = 'tmux', host_handle = ?6
         WHERE slot_id = ?1",
        params![
            slot_id,
            loc.socket,
            merged_sid,
            merged_sname,
            loc.pane_id,
            encoded_handle,
        ],
    )?;
    Ok(())
}

fn record_session(
    conn: &Connection,
    slot_id: &str,
    session_id: &str,
    transcript_path: Option<&str>,
) -> Result<()> {
    conn.execute(
        "INSERT INTO slot_sessions (session_id, slot_id, seq, transcript_path)
         VALUES (?1, ?2, (SELECT COALESCE(MAX(seq), 0) + 1 FROM slot_sessions WHERE slot_id=?2), ?3)
         ON CONFLICT(slot_id, session_id) DO UPDATE SET
           transcript_path=COALESCE(excluded.transcript_path, slot_sessions.transcript_path)",
        params![session_id, slot_id, transcript_path],
    )?;
    Ok(())
}

fn preview(prompt: &str) -> Option<String> {
    crate::slot::prompt_preview(prompt)
}

/// Adopt a caller-provided [`SlotHint`] for a brand-new slot only when:
/// 1. `hint.expected_session_id` is non-empty and strictly equals `session_id`;
/// 2. `hint.slot_id` is a canonical 26-character uppercase ULID with no control chars;
/// 3. no row in `slots` already carries that `slot_id`.
///
/// Otherwise silently fall back to a freshly generated ULID so subshells or
/// subagents that inherit `CC_MOSS_SLOT_ID` can never hijack or collide with
/// an existing slot.
fn resolve_new_slot_id(
    tx: &rusqlite::Transaction<'_>,
    session_id: &str,
    hint: Option<&SlotHint>,
) -> Result<String> {
    if let Some(hint) = hint {
        if !hint.expected_session_id.is_empty()
            && hint.expected_session_id == session_id
            && is_canonical_ulid(&hint.slot_id)
        {
            let exists: bool = tx
                .query_row(
                    "SELECT 1 FROM slots WHERE slot_id = ?1 LIMIT 1",
                    [&hint.slot_id],
                    |_| Ok(()),
                )
                .optional()?
                .is_some();
            if !exists {
                return Ok(hint.slot_id.clone());
            }
        }
    }
    Ok(generate_slot_id())
}

fn is_canonical_ulid(raw: &str) -> bool {
    raw.len() == 26
        && !raw.chars().any(char::is_control)
        && Ulid::from_string(raw)
            .ok()
            .is_some_and(|u| u.to_string() == raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_ctx(now_ms: i64, pid: u32) -> Context {
        Context {
            pid: Some(pid),
            pid_start: Some(format!("start-{pid}")),
            tmux: None,
            launch_args: None,
            provider: None,
            now_ms,
        }
    }

    #[test]
    fn events_filtered_filters_by_slot_since_and_limit_using_index() {
        let mut reg = Registry::open_in_memory().unwrap();
        let mut now = 1_000_000;
        reg.apply(
            &Event::Start {
                source: StartSource::Startup,
                session_id: "S-A".into(),
                cwd: "/work/a".into(),
                title: Some("job-a".into()),
                transcript_path: None,
            },
            &test_ctx(now, 101),
        )
        .unwrap();
        now += 10;
        reg.apply(
            &Event::Start {
                source: StartSource::Startup,
                session_id: "S-B".into(),
                cwd: "/work/b".into(),
                title: Some("job-b".into()),
                transcript_path: None,
            },
            &test_ctx(now, 102),
        )
        .unwrap();

        for _ in 0..3 {
            now += 10;
            reg.apply(
                &Event::Prompt {
                    session_id: "S-A".into(),
                    title: None,
                    prompt: None,
                },
                &test_ctx(now, 101),
            )
            .unwrap();
            now += 10;
            reg.apply(
                &Event::Stop {
                    session_id: "S-A".into(),
                },
                &test_ctx(now, 101),
            )
            .unwrap();
            now += 10;
            reg.apply(
                &Event::Prompt {
                    session_id: "S-B".into(),
                    title: None,
                    prompt: None,
                },
                &test_ctx(now, 102),
            )
            .unwrap();
            now += 10;
            reg.apply(
                &Event::Stop {
                    session_id: "S-B".into(),
                },
                &test_ctx(now, 102),
            )
            .unwrap();
        }

        let slots = reg.slots().unwrap();
        let slot_a = slots
            .iter()
            .find(|s| s.name.as_deref() == Some("job-a"))
            .unwrap()
            .slot_id
            .clone();
        let slot_b = slots
            .iter()
            .find(|s| s.name.as_deref() == Some("job-b"))
            .unwrap()
            .slot_id
            .clone();

        // Parity with events() when slot_id is None.
        assert_eq!(
            reg.events(Some(0), 500).unwrap(),
            reg.events_filtered(Some(0), None, 500).unwrap()
        );

        // Slot-filtered query returns only slot_a events in ascending seq order.
        let a_all = reg.events_filtered(Some(0), Some(&slot_a), 500).unwrap();
        assert_eq!(a_all.len(), 7);
        assert!(a_all.iter().all(|e| e.slot_id == slot_a));
        assert!(a_all.windows(2).all(|w| w[0].seq < w[1].seq));

        // Pagination with since + limit for slot_a.
        let a_page1 = reg
            .events_filtered(Some(a_all[1].seq), Some(&slot_a), 2)
            .unwrap();
        assert_eq!(a_page1, a_all[2..4]);

        // Without since: latest N for slot_b, oldest first.
        let b_all = reg.events_filtered(Some(0), Some(&slot_b), 500).unwrap();
        assert_eq!(b_all.len(), 7);
        assert!(b_all.iter().all(|e| e.slot_id == slot_b));
        let b_latest2 = reg.events_filtered(None, Some(&slot_b), 2).unwrap();
        assert_eq!(b_latest2, b_all[5..]);

        // limit == 0 and unknown slot return empty.
        assert!(reg
            .events_filtered(Some(0), Some(&slot_a), 0)
            .unwrap()
            .is_empty());
        assert!(reg
            .events_filtered(Some(0), Some("01MISSING"), 500)
            .unwrap()
            .is_empty());

        // Verify SQLite uses the events_slot index for slot-filtered queries.
        let mut plan_stmt = reg
            .conn
            .prepare(
                "EXPLAIN QUERY PLAN
                 SELECT e.seq, e.slot_id, s.name, e.kind, e.detail, e.at
                   FROM events e LEFT JOIN slots s ON s.slot_id = e.slot_id
                  WHERE e.slot_id = ?1 AND e.seq > ?2 ORDER BY e.seq LIMIT ?3",
            )
            .unwrap();
        let details: Vec<String> = plan_stmt
            .query_map(params![slot_a, 0i64, 50i64], |r| r.get::<_, String>(3))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert!(
            details.iter().any(|d| d.contains("events_slot")),
            "expected query plan to use events_slot index: {details:?}"
        );
    }

    #[test]
    fn slot_hint_adopted_on_exact_match() {
        let mut reg = Registry::open_in_memory().unwrap();
        let wanted = generate_slot_id();
        let hint = SlotHint {
            slot_id: wanted.clone(),
            expected_session_id: "sess-exact-1".into(),
        };
        reg.apply_with_hint(
            &Event::Start {
                source: StartSource::Startup,
                session_id: "sess-exact-1".into(),
                cwd: "/work/a".into(),
                title: Some("exact".into()),
                transcript_path: None,
            },
            &test_ctx(1_000_000, 101),
            &|_, _| false,
            Some(&hint),
        )
        .unwrap();

        let slots = reg.slots().unwrap();
        assert_eq!(slots.len(), 1);
        assert_eq!(slots[0].slot_id, wanted);
        assert_eq!(slots[0].session_id, "sess-exact-1");
    }

    #[test]
    fn slot_hint_rejected_on_mismatched_session_or_existing_slot_or_invalid_ulid() {
        let mut reg = Registry::open_in_memory().unwrap();
        let parent_slot = generate_slot_id();

        // 1. Seed parent slot with exact hint.
        let parent_hint = SlotHint {
            slot_id: parent_slot.clone(),
            expected_session_id: "sess-parent".into(),
        };
        reg.apply_with_hint(
            &Event::Start {
                source: StartSource::Startup,
                session_id: "sess-parent".into(),
                cwd: "/work/parent".into(),
                title: Some("parent".into()),
                transcript_path: None,
            },
            &test_ctx(1_000_000, 200),
            &|_, _| false,
            Some(&parent_hint),
        )
        .unwrap();

        // 2. Subshell inherits parent's CC_MOSS_SLOT_ID & CC_MOSS_SESSION_ID but starts a new session_id.
        reg.apply_with_hint(
            &Event::Start {
                source: StartSource::Startup,
                session_id: "sess-child".into(),
                cwd: "/work/child".into(),
                title: Some("child".into()),
                transcript_path: None,
            },
            &test_ctx(1_000_010, 201),
            &|pid, _| pid == 200,
            Some(&parent_hint),
        )
        .unwrap();

        // 3. Collision: another live process starts the SAME session_id with the same hint.slot_id
        //    (`owned_by_other_live_process` forces a brand-new slot; must NOT collide with parent_slot).
        reg.apply_with_hint(
            &Event::Start {
                source: StartSource::Startup,
                session_id: "sess-parent".into(),
                cwd: "/work/parent".into(),
                title: Some("parent-clone".into()),
                transcript_path: None,
            },
            &test_ctx(1_000_020, 202),
            &|pid, _| pid == 200,
            Some(&parent_hint),
        )
        .unwrap();

        // 4. Empty expected_session_id, malformed, lowercase, and control-char slot IDs are rejected.
        let bad_hints = [
            (
                "sess-empty-exp",
                SlotHint {
                    slot_id: generate_slot_id(),
                    expected_session_id: String::new(),
                },
            ),
            (
                "sess-lower",
                SlotHint {
                    slot_id: generate_slot_id().to_ascii_lowercase(),
                    expected_session_id: "sess-lower".into(),
                },
            ),
            (
                "sess-short",
                SlotHint {
                    slot_id: "NOT_A_ULID".into(),
                    expected_session_id: "sess-short".into(),
                },
            ),
            (
                "sess-ctrl",
                SlotHint {
                    slot_id: format!("{}\n", &generate_slot_id()[..25]),
                    expected_session_id: "sess-ctrl".into(),
                },
            ),
            (
                "sess-empty-id",
                SlotHint {
                    slot_id: String::new(),
                    expected_session_id: "sess-empty-id".into(),
                },
            ),
        ];
        for (i, (sid, bad)) in bad_hints.iter().enumerate() {
            reg.apply_with_hint(
                &Event::Start {
                    source: StartSource::Startup,
                    session_id: (*sid).into(),
                    cwd: "/work/bad".into(),
                    title: None,
                    transcript_path: None,
                },
                &test_ctx(1_000_100 + (i as i64) * 10, 300 + i as u32),
                &|_, _| false,
                Some(bad),
            )
            .unwrap();
            let found = reg
                .slots()
                .unwrap()
                .into_iter()
                .find(|s| s.session_id == *sid)
                .unwrap();
            assert_ne!(
                found.slot_id, bad.slot_id,
                "invalid hint `{}` must not be adopted for {sid}",
                bad.slot_id
            );
            assert!(is_canonical_ulid(&found.slot_id));
        }

        let slots = reg.slots().unwrap();
        let parent = slots.iter().find(|s| s.pid == Some(200)).unwrap();
        let child = slots.iter().find(|s| s.pid == Some(201)).unwrap();
        let clone = slots.iter().find(|s| s.pid == Some(202)).unwrap();
        assert_eq!(parent.slot_id, parent_slot);
        assert_ne!(child.slot_id, parent_slot);
        assert_ne!(clone.slot_id, parent_slot);
        assert_ne!(child.slot_id, clone.slot_id);
        assert!(is_canonical_ulid(&child.slot_id));
        assert!(is_canonical_ulid(&clone.slot_id));
    }

    #[test]
    fn slot_hint_preserves_existing_slot_on_resume_and_clear() {
        let mut reg = Registry::open_in_memory().unwrap();
        let orig_slot = generate_slot_id();
        let other_hint = SlotHint {
            slot_id: generate_slot_id(),
            expected_session_id: "sess-orig".into(),
        };

        reg.apply_with_hint(
            &Event::Start {
                source: StartSource::Startup,
                session_id: "sess-orig".into(),
                cwd: "/work/r".into(),
                title: Some("resumable".into()),
                transcript_path: None,
            },
            &test_ctx(1_000_000, 400),
            &|_, _| false,
            Some(&SlotHint {
                slot_id: orig_slot.clone(),
                expected_session_id: "sess-orig".into(),
            }),
        )
        .unwrap();

        // Resume existing slot with a different hint: must keep orig_slot.
        reg.apply_with_hint(
            &Event::Start {
                source: StartSource::Resume,
                session_id: "sess-orig".into(),
                cwd: "/work/r".into(),
                title: None,
                transcript_path: None,
            },
            &test_ctx(1_000_010, 401),
            &|_, _| false,
            Some(&other_hint),
        )
        .unwrap();

        // Clear rotates session_id inside the same process slot: must keep orig_slot.
        reg.apply_with_hint(
            &Event::Start {
                source: StartSource::Clear,
                session_id: "sess-after-clear".into(),
                cwd: "/work/r".into(),
                title: None,
                transcript_path: None,
            },
            &test_ctx(1_000_020, 401),
            &|pid, _| pid == 401,
            Some(&SlotHint {
                slot_id: generate_slot_id(),
                expected_session_id: "sess-after-clear".into(),
            }),
        )
        .unwrap();

        let slots = reg.slots().unwrap();
        assert_eq!(slots.len(), 1);
        assert_eq!(slots[0].slot_id, orig_slot);
        assert_eq!(slots[0].session_id, "sess-after-clear");
    }

    #[test]
    fn ensure_columns_adds_osc_columns_to_legacy_db_without_bumping_schema() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("registry.db");

        // Create a populated v2 DB, then strip the new OSC columns to simulate a legacy v2 DB.
        {
            let mut reg = Registry::open(&db_path).unwrap();
            reg.apply(
                &Event::Start {
                    source: StartSource::Startup,
                    session_id: "sess-legacy-1".into(),
                    cwd: "/work/legacy".into(),
                    title: Some("legacy".into()),
                    transcript_path: None,
                },
                &test_ctx(1_000_000, 501),
            )
            .unwrap();
        }
        {
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch(
                "ALTER TABLE slots DROP COLUMN osc_state;
                 ALTER TABLE slots DROP COLUMN osc_updated_at;",
            )
            .unwrap();
            assert_eq!(has_osc_columns(&conn).unwrap(), (false, false));
            let ver: i64 = conn
                .pragma_query_value(None, "user_version", |r| r.get(0))
                .unwrap();
            assert_eq!(ver, SCHEMA_VERSION);
        }

        // Read-only open on an unmigrated legacy v2 DB must not crash and reads None for OSC columns.
        {
            let ro = Registry::open_read_only(&db_path).unwrap();
            let slots = ro.slots().unwrap();
            assert_eq!(slots.len(), 1);
            assert_eq!(slots[0].session_id, "sess-legacy-1");
            assert_eq!(slots[0].osc_state, None);
            assert_eq!(slots[0].osc_updated_at_ms, None);
        }

        // Opening read-write migrates columns in place without bumping SCHEMA_VERSION.
        let reg = Registry::open(&db_path).unwrap();
        assert_eq!(has_osc_columns(&reg.conn).unwrap(), (true, true));
        let ver: i64 = reg
            .conn
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap();
        assert_eq!(ver, 2);

        let slots = reg.slots().unwrap();
        assert_eq!(slots.len(), 1);
        assert_eq!(slots[0].osc_state, None);
        assert_eq!(slots[0].osc_updated_at_ms, None);
        assert!(reg
            .apply_osc_status(&slots[0].slot_id, ActivityState::Working, 1_005_000)
            .unwrap());
        let after = reg.slots().unwrap();
        assert_eq!(after[0].osc_state.as_deref(), Some("working"));
        assert_eq!(after[0].osc_updated_at_ms, Some(1_005_000));
    }

    #[test]
    fn osc_status_roundtrip_and_monotonic_guard() {
        use crate::event::AttentionReason;

        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("registry.db");
        let changed_stamp = dir.path().join(CHANGED_FILE);

        let slot_id = {
            let mut reg = Registry::open(&db_path).unwrap();
            reg.apply(
                &Event::Start {
                    source: StartSource::Startup,
                    session_id: "sess-osc-1".into(),
                    cwd: "/work/osc".into(),
                    title: Some("osc-worker".into()),
                    transcript_path: None,
                },
                &test_ctx(1_000_000, 601),
            )
            .unwrap();
            reg.slots().unwrap()[0].slot_id.clone()
        };

        // Remove stamp before testing apply_osc_status Drop touch.
        let _ = std::fs::remove_file(&changed_stamp);
        assert!(!changed_stamp.exists());

        {
            let reg = Registry::open(&db_path).unwrap();
            // 1. Write initial OSC state.
            assert!(reg
                .apply_osc_status(&slot_id, ActivityState::Working, 1_010_000)
                .unwrap());
            let s = &reg.slots().unwrap()[0];
            assert_eq!(s.osc_state.as_deref(), Some("working"));
            assert_eq!(s.osc_updated_at_ms, Some(1_010_000));

            // 2. Out-of-order older timestamp is rejected and does not overwrite.
            assert!(!reg
                .apply_osc_status(&slot_id, ActivityState::Idle, 1_009_999)
                .unwrap());
            let s = &reg.slots().unwrap()[0];
            assert_eq!(s.osc_state.as_deref(), Some("working"));
            assert_eq!(s.osc_updated_at_ms, Some(1_010_000));

            // 3. Equal and newer timestamps succeed, storing canonical db tokens.
            assert!(reg
                .apply_osc_status(
                    &slot_id,
                    ActivityState::Blocked(AttentionReason::Permission),
                    1_010_000,
                )
                .unwrap());
            assert!(reg
                .apply_osc_status(
                    &slot_id,
                    ActivityState::Blocked(AttentionReason::Question),
                    1_020_000,
                )
                .unwrap());
            let s = &reg.slots().unwrap()[0];
            assert_eq!(s.osc_state.as_deref(), Some("blocked:question"));
            assert_eq!(s.osc_updated_at_ms, Some(1_020_000));
        }
        // Drop touched registry.changed after successful OSC writes.
        assert!(changed_stamp.exists());

        // 4. Read-only handle rejects both apply_osc_status and clear_osc_status.
        {
            let ro = Registry::open_read_only(&db_path).unwrap();
            assert!(ro
                .apply_osc_status(&slot_id, ActivityState::Idle, 1_030_000)
                .is_err());
            assert!(ro.clear_osc_status(&slot_id).is_err());
        }

        // 5. Event::End automatically clears osc_state and osc_updated_at; closed slot rejects further OSC updates.
        {
            let mut reg = Registry::open(&db_path).unwrap();
            reg.apply(
                &Event::End {
                    session_id: "sess-osc-1".into(),
                    reason: EndReason::Closed("prompt_input_exit".into()),
                },
                &test_ctx(1_030_000, 601),
            )
            .unwrap();
            let s = &reg.slots().unwrap()[0];
            assert_eq!(s.status, Status::Closed);
            assert_eq!(s.osc_state, None);
            assert_eq!(s.osc_updated_at_ms, None);

            assert!(!reg
                .apply_osc_status(&slot_id, ActivityState::Working, 1_040_000)
                .unwrap());
            let s = &reg.slots().unwrap()[0];
            assert_eq!(s.osc_state, None);
            assert_eq!(s.osc_updated_at_ms, None);

            // 6. Reviving via Event::Start keeps OSC clean; release_process and clear_osc_status also clear OSC.
            reg.apply(
                &Event::Start {
                    source: StartSource::Resume,
                    session_id: "sess-osc-1".into(),
                    cwd: "/work/osc".into(),
                    title: None,
                    transcript_path: None,
                },
                &test_ctx(1_050_000, 602),
            )
            .unwrap();
            assert!(reg
                .apply_osc_status(&slot_id, ActivityState::Working, 1_060_000)
                .unwrap());
            reg.clear_osc_status(&slot_id).unwrap();
            let s = &reg.slots().unwrap()[0];
            assert_eq!(s.osc_state, None);
            assert_eq!(s.osc_updated_at_ms, None);

            assert!(reg
                .apply_osc_status(&slot_id, ActivityState::Working, 1_070_000)
                .unwrap());
            assert!(reg.release_process(&slot_id, 602, 1_080_000).unwrap());
            let s = &reg.slots().unwrap()[0];
            assert_eq!(s.osc_state, None);
            assert_eq!(s.osc_updated_at_ms, None);
        }
    }

    #[test]
    fn osc_status_cleared_on_lost_repair_silent_and_superseded_lifecycle_paths() {
        let mut reg = Registry::open_in_memory().unwrap();
        let find_slot = |reg: &Registry, sid: &str| {
            reg.slots()
                .unwrap()
                .into_iter()
                .find(|s| s.session_id == sid)
                .unwrap()
        };

        // 1. record_lost_of (spoken slot) clears osc_state / osc_updated_at.
        reg.apply(
            &Event::Start {
                source: StartSource::Startup,
                session_id: "sess-lost".into(),
                cwd: "/work/lost".into(),
                title: Some("lost".into()),
                transcript_path: None,
            },
            &test_ctx(1_000_000, 701),
        )
        .unwrap();
        reg.apply(
            &Event::Prompt {
                session_id: "sess-lost".into(),
                title: None,
                prompt: Some("hello".into()),
            },
            &test_ctx(1_001_000, 701),
        )
        .unwrap();
        let lost_id = find_slot(&reg, "sess-lost").slot_id;
        assert!(reg
            .apply_osc_status(&lost_id, ActivityState::Working, 1_002_000)
            .unwrap());
        assert!(reg.record_lost_of(&lost_id, Some(701), 1_003_000).unwrap());
        let after_lost = find_slot(&reg, "sess-lost");
        assert_eq!(after_lost.osc_state, None);
        assert_eq!(after_lost.osc_updated_at_ms, None);

        // 2. touch_and_repair (new process reclaims a slot whose previous PID died) clears OSC.
        reg.apply(
            &Event::Start {
                source: StartSource::Startup,
                session_id: "sess-repair".into(),
                cwd: "/work/repair".into(),
                title: Some("repair".into()),
                transcript_path: None,
            },
            &test_ctx(2_000_000, 702),
        )
        .unwrap();
        let repair_id = find_slot(&reg, "sess-repair").slot_id;
        assert!(reg
            .apply_osc_status(&repair_id, ActivityState::Working, 2_001_000)
            .unwrap());
        reg.apply_with(
            &Event::Prompt {
                session_id: "sess-repair".into(),
                title: None,
                prompt: Some("repaired".into()),
            },
            &test_ctx(2_002_000, 703),
            &|_, _| false,
        )
        .unwrap();
        let after_repair = find_slot(&reg, "sess-repair");
        assert_eq!(after_repair.pid, Some(703));
        assert_eq!(after_repair.status, Status::Running);
        assert_eq!(after_repair.osc_state, None);
        assert_eq!(after_repair.osc_updated_at_ms, None);

        // 3a. close_if_silent via close_silent clears OSC (unnamed slot with empty transcript).
        let silent_dir = tempfile::tempdir().unwrap();
        let empty_transcript_a = silent_dir.path().join("silent-a.jsonl");
        std::fs::write(&empty_transcript_a, "").unwrap();
        reg.apply(
            &Event::Start {
                source: StartSource::Startup,
                session_id: "sess-silent-direct".into(),
                cwd: "/work/silent".into(),
                title: None,
                transcript_path: Some(empty_transcript_a.to_string_lossy().into_owned()),
            },
            &test_ctx(3_000_000, 704),
        )
        .unwrap();
        let silent_direct_id = find_slot(&reg, "sess-silent-direct").slot_id;
        assert!(reg
            .apply_osc_status(&silent_direct_id, ActivityState::Working, 3_001_000)
            .unwrap());
        assert!(reg.close_silent(&silent_direct_id, 3_002_000).unwrap());
        let after_silent_direct = find_slot(&reg, "sess-silent-direct");
        assert_eq!(after_silent_direct.status, Status::Closed);
        assert_eq!(after_silent_direct.osc_state, None);
        assert_eq!(after_silent_direct.osc_updated_at_ms, None);

        // 3b. close_if_silent via record_lost_of on a never-spoken slot clears OSC.
        let empty_transcript_b = silent_dir.path().join("silent-b.jsonl");
        std::fs::write(&empty_transcript_b, "").unwrap();
        reg.apply(
            &Event::Start {
                source: StartSource::Startup,
                session_id: "sess-silent-lost".into(),
                cwd: "/work/silent".into(),
                title: None,
                transcript_path: Some(empty_transcript_b.to_string_lossy().into_owned()),
            },
            &test_ctx(3_100_000, 705),
        )
        .unwrap();
        let silent_lost_id = find_slot(&reg, "sess-silent-lost").slot_id;
        assert!(reg
            .apply_osc_status(&silent_lost_id, ActivityState::Working, 3_101_000)
            .unwrap());
        assert!(!reg
            .record_lost_of(&silent_lost_id, Some(705), 3_102_000)
            .unwrap());
        let after_silent_lost = find_slot(&reg, "sess-silent-lost");
        assert_eq!(after_silent_lost.status, Status::Closed);
        assert_eq!(
            after_silent_lost.end_reason.as_deref(),
            Some("process-gone")
        );
        assert_eq!(after_silent_lost.osc_state, None);
        assert_eq!(after_silent_lost.osc_updated_at_ms, None);

        // 4. close_superseded clears OSC on superseded copies of the same session.
        reg.apply(
            &Event::Start {
                source: StartSource::Startup,
                session_id: "sess-superseded".into(),
                cwd: "/work/sup".into(),
                title: Some("sup".into()),
                transcript_path: None,
            },
            &test_ctx(4_000_000, 706),
        )
        .unwrap();
        let sup_id = find_slot(&reg, "sess-superseded").slot_id;
        assert!(reg
            .apply_osc_status(&sup_id, ActivityState::Working, 4_001_000)
            .unwrap());
        reg.close_superseded("01JKEEP0000000000000000000", "sess-superseded", 4_002_000)
            .unwrap();
        let after_sup = find_slot(&reg, "sess-superseded");
        assert_eq!(after_sup.status, Status::Closed);
        assert_eq!(after_sup.end_reason.as_deref(), Some("switched"));
        assert_eq!(after_sup.osc_state, None);
        assert_eq!(after_sup.osc_updated_at_ms, None);
    }

    #[test]
    fn team_invariants_unenroll_cascades_cycle_cap_clear_reset_and_attention_race_guard() {
        use crate::event::AttentionReason;

        let mut reg = Registry::open_in_memory().unwrap();
        let seed = |reg: &mut Registry, sid: &str, name: &str, pid: u32, now: i64| -> String {
            reg.apply(
                &Event::Start {
                    source: StartSource::Startup,
                    session_id: sid.into(),
                    cwd: format!("/work/{name}"),
                    title: Some(name.into()),
                    transcript_path: None,
                },
                &test_ctx(now, pid),
            )
            .unwrap();
            reg.slots()
                .unwrap()
                .into_iter()
                .find(|s| s.session_id == sid)
                .unwrap()
                .slot_id
        };

        let mut now = 5_000_000;
        let a = seed(&mut reg, "s-a", "alpha", 801, now);
        let b = seed(&mut reg, "s-b", "beta", 802, now);
        let c = seed(&mut reg, "s-c", "gamma", 803, now);
        let d = seed(&mut reg, "s-d", "delta", 804, now);
        let closed_slot = seed(&mut reg, "s-closed", "closed-one", 805, now);
        let moss_slot = seed(&mut reg, "s-moss", "Moss", 806, now);
        reg.set_role(&moss_slot, crate::moss::ROLE).unwrap();
        reg.close_by_user(&closed_slot, now).unwrap();

        // 1. team_update_member fails closed on unenrolled slot.
        assert!(reg
            .team_update_member(&a, Some(MOSS_ROOT_ID), Some("leader"), None, now)
            .is_err());
        assert!(reg.team_member(&a).unwrap().is_none());

        // 2. Enrolling Moss or closed slot is rejected.
        assert!(reg
            .team_enroll(&moss_slot, Some(MOSS_ROOT_ID), None, None, now)
            .is_err());
        assert!(reg
            .team_enroll(&closed_slot, Some(MOSS_ROOT_ID), None, None, now)
            .is_err());

        // 3. Enroll A -> B -> C and peer D, then test org_rev no-op guard.
        let ma = reg
            .team_enroll(&a, Some(MOSS_ROOT_ID), Some("leader"), Some("core"), now)
            .unwrap();
        let mb = reg
            .team_enroll(&b, Some(&a), Some("manager"), Some("core"), now)
            .unwrap();
        let _mc = reg
            .team_enroll(&c, Some(&b), Some("worker"), Some("core"), now)
            .unwrap();
        let _md = reg
            .team_enroll(&d, Some(MOSS_ROOT_ID), Some("peer"), Some("web"), now)
            .unwrap();
        assert_eq!(ma.org_rev, 1);
        assert_eq!(mb.org_rev, 1);

        // No-op update must NOT bump org_rev.
        let b_before = reg.team_member(&b).unwrap().unwrap().org_rev;
        let b_same = reg
            .team_update_member(&b, None, Some("manager"), Some("core"), now + 10)
            .unwrap();
        assert_eq!(b_same.org_rev, b_before);

        // 4. team_add_link rejects unenrolled / Moss / closed endpoints, succeeds for enrolled active slots.
        let unenrolled = seed(&mut reg, "s-un", "orphan", 807, now);
        assert!(reg
            .team_add_link(&b, &unenrolled, LinkKind::Peer, None, now)
            .is_err());
        assert!(reg
            .team_add_link(&b, &moss_slot, LinkKind::Peer, None, now)
            .is_err());
        assert!(reg
            .team_add_link(&b, &closed_slot, LinkKind::Peer, None, now)
            .is_err());
        reg.team_add_link(&b, &d, LinkKind::Peer, Some("sync"), now)
            .unwrap();

        // 5. team_unenroll cascades: bumps former parent (A) & former peer (D),
        //    re-parents subordinate (C) to moss, and clears role/group on B.
        let a_rev_before = reg.team_member(&a).unwrap().unwrap().org_rev;
        let d_rev_before = reg.team_member(&d).unwrap().unwrap().org_rev;
        let c_rev_before = reg.team_member(&c).unwrap().unwrap().org_rev;
        reg.team_unenroll(&b, now + 20).unwrap();
        let b_after = reg.team_member(&b).unwrap().unwrap();
        assert!(!b_after.enrolled);
        assert_eq!(b_after.parent_slot_id, None);
        assert_eq!(b_after.org_role, None);
        assert_eq!(b_after.team_group, None);
        assert!(reg.team_member(&a).unwrap().unwrap().org_rev > a_rev_before);
        assert!(reg.team_member(&d).unwrap().unwrap().org_rev > d_rev_before);
        let c_after = reg.team_member(&c).unwrap().unwrap();
        assert_eq!(c_after.parent_slot_id.as_deref(), Some(MOSS_ROOT_ID));
        assert!(c_after.org_rev > c_rev_before);
        // Updating previously-unenrolled B fails closed!
        assert!(reg
            .team_update_member(&b, Some(MOSS_ROOT_ID), Some("worker"), None, now + 30)
            .is_err());

        // 6. validate_no_team_cycle fails CLOSED at depth >= 64.
        let mut prev = a.clone();
        for idx in 0..64 {
            let sid = format!("s-chain-{idx}");
            let slot_id = seed(
                &mut reg,
                &sid,
                &format!("chain-{idx}"),
                900 + idx as u32,
                now,
            );
            reg.team_enroll(&slot_id, Some(&prev), None, None, now)
                .unwrap();
            prev = slot_id;
        }
        let deep = seed(&mut reg, "s-deep", "deep", 999, now);
        assert!(
            reg.team_enroll(&deep, Some(&prev), None, None, now)
                .is_err(),
            "depth >= 64 must fail closed"
        );

        // 7. Event::Start(Clear | Compact) resets injected_rev = 0.
        let a_rev = reg.team_member(&a).unwrap().unwrap().org_rev;
        reg.team_mark_injected(&a, a_rev).unwrap();
        assert!(!reg.team_member(&a).unwrap().unwrap().needs_injection());
        now += 100;
        reg.apply(
            &Event::Start {
                source: StartSource::Clear,
                session_id: "s-a-cleared".into(),
                cwd: "/work/alpha".into(),
                title: None,
                transcript_path: None,
            },
            &test_ctx(now, 801),
        )
        .unwrap();
        let a_after_clear = reg.team_member(&a).unwrap().unwrap();
        assert_eq!(a_after_clear.injected_rev, 0);
        assert!(a_after_clear.needs_injection());

        reg.team_mark_injected(&a, a_after_clear.org_rev).unwrap();
        now += 100;
        reg.apply(
            &Event::Start {
                source: StartSource::Compact,
                session_id: "s-a-cleared".into(),
                cwd: "/work/alpha".into(),
                title: None,
                transcript_path: None,
            },
            &test_ctx(now, 801),
        )
        .unwrap();
        assert_eq!(reg.team_member(&a).unwrap().unwrap().injected_rev, 0);

        // 8. Fast-Deny Notification race guard: clear_attention_for_session_at
        //    suppresses immediate racing Event::Attention within 3s, allows after window.
        let t0 = 6_000_000;
        reg.clear_attention_for_session_at("s-a-cleared", t0)
            .unwrap();
        reg.apply(
            &Event::Attention {
                session_id: "s-a-cleared".into(),
                reason: AttentionReason::Permission,
                message: Some("late notification".into()),
            },
            &test_ctx(t0 + 500, 801),
        )
        .unwrap();
        let slot_suppressed = reg
            .slots()
            .unwrap()
            .into_iter()
            .find(|s| s.slot_id == a)
            .unwrap();
        assert_eq!(
            slot_suppressed.attention, None,
            "late notification within guard window must be suppressed"
        );

        // After the 3s guard window, a real attention event succeeds.
        reg.apply(
            &Event::Attention {
                session_id: "s-a-cleared".into(),
                reason: AttentionReason::Question,
                message: Some("real question".into()),
            },
            &test_ctx(t0 + ATTENTION_CLEAR_GUARD_MS + 1, 801),
        )
        .unwrap();
        let slot_allowed = reg
            .slots()
            .unwrap()
            .into_iter()
            .find(|s| s.slot_id == a)
            .unwrap();
        assert_eq!(slot_allowed.attention.as_deref(), Some("question"));

        // 9. One-time team_launch_intents create, consume-once, expected_slot_id & TTL checks.
        let tok = reg
            .team_create_launch_intent(
                Some(&a),
                MOSS_ROOT_ID,
                Some("worker"),
                Some("core"),
                std::slice::from_ref(&d),
                t0,
            )
            .unwrap();
        // Wrong slot_id does NOT consume token.
        assert!(reg
            .team_consume_launch_intent(&tok, &d, t0 + 1_000)
            .unwrap()
            .is_none());
        // Matching slot_id consumes atomically once.
        let intent = reg
            .team_consume_launch_intent(&tok, &a, t0 + 1_000)
            .unwrap()
            .expect("intent consumed");
        assert_eq!(intent.parent_slot_id, MOSS_ROOT_ID);
        assert_eq!(intent.org_role.as_deref(), Some("worker"));
        assert_eq!(intent.peers, vec![d.clone()]);
        // Replay fails.
        assert!(reg
            .team_consume_launch_intent(&tok, &a, t0 + 2_000)
            .unwrap()
            .is_none());
        // Expired intent returns None and is purged.
        let expired_tok = reg
            .team_create_launch_intent(None, MOSS_ROOT_ID, None, None, &[], t0)
            .unwrap();
        assert!(reg
            .team_consume_launch_intent(&expired_tok, &a, t0 + TEAM_LAUNCH_INTENT_TTL_MS + 1)
            .unwrap()
            .is_none());
    }

    #[test]
    fn legacy_v2_db_without_context_usage_and_mute_columns_opens_cleanly() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("registry.db");

        // Construct a legacy SCHEMA_VERSION=2 database lacking `context_usage_json`
        // and `stop_notify_muted`.
        {
            let conn = Connection::open(&db_path).unwrap();
            conn.pragma_update(None, "user_version", SCHEMA_VERSION)
                .unwrap();
            conn.execute_batch(
                "CREATE TABLE slots (
                    slot_id TEXT PRIMARY KEY,
                    agent TEXT NOT NULL,
                    session_id TEXT NOT NULL,
                    name TEXT,
                    cwd TEXT NOT NULL,
                    pid INTEGER,
                    pid_start TEXT,
                    tmux_socket TEXT,
                    tmux_session_id TEXT,
                    tmux_session_name TEXT,
                    tmux_pane TEXT,
                    status TEXT NOT NULL,
                    end_reason TEXT,
                    created_at INTEGER NOT NULL,
                    last_active_at INTEGER NOT NULL,
                    ended_at INTEGER,
                    note_goal TEXT,
                    note_state TEXT,
                    note_text TEXT,
                    launch_args TEXT NOT NULL DEFAULT '[]',
                    restore_started_at INTEGER,
                    busy INTEGER NOT NULL DEFAULT 0,
                    last_prompt TEXT,
                    name_scanned_to INTEGER NOT NULL DEFAULT 0,
                    attention TEXT,
                    lost_reported_at INTEGER,
                    role TEXT,
                    archived_at_ms INTEGER,
                    archived_by TEXT,
                    provider_started TEXT,
                    provider_seen_keys TEXT,
                    yields_name INTEGER NOT NULL DEFAULT 0,
                    osc_state TEXT,
                    osc_updated_at INTEGER,
                    backend TEXT NOT NULL DEFAULT 'tmux',
                    host_handle TEXT,
                    attention_cleared_at_ms INTEGER
                );
                CREATE TABLE slot_sessions (
                    slot_id TEXT NOT NULL,
                    session_id TEXT NOT NULL,
                    seq INTEGER NOT NULL,
                    transcript_path TEXT,
                    PRIMARY KEY (slot_id, session_id)
                );
                INSERT INTO slots (slot_id, agent, session_id, name, cwd, status, created_at, last_active_at)
                VALUES ('01JLEGACY00000000000000001', 'claude', 'sess-legacy', 'legacy-worker', '/tmp/work', 'running', 1000, 2000);
                INSERT INTO slot_sessions (slot_id, session_id, seq, transcript_path)
                VALUES ('01JLEGACY00000000000000001', 'sess-legacy', 1, NULL);",
            )
            .unwrap();
        }

        // 1. Read-only open MUST tolerate missing columns without running ALTER TABLE.
        let ro = Registry::open_read_only(&db_path).unwrap();
        let ro_slots = ro.slots().unwrap();
        assert_eq!(ro_slots.len(), 1);
        assert_eq!(ro_slots[0].context_usage, None);
        assert!(!ro_slots[0].stop_notify_muted);
        let usage = SlotContextUsage {
            used_tokens: 108_400,
            window_tokens: 200_000,
            pct: 54,
            tier_notified: 50,
            updated_at_ms: 3_000,
        };
        assert!(ro
            .set_context_usage("01JLEGACY00000000000000001", &usage)
            .is_err());
        assert!(ro
            .set_stop_notify_muted("01JLEGACY00000000000000001", true)
            .is_err());
        drop(ro);

        // 2. Writable open auto-adds both columns while preserving SCHEMA_VERSION = 2.
        let rw = Registry::open(&db_path).unwrap();
        let version: i64 = rw
            .conn
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION);
        rw.set_context_usage("01JLEGACY00000000000000001", &usage)
            .unwrap();
        rw.set_stop_notify_muted("01JLEGACY00000000000000001", true)
            .unwrap();

        let slots = rw.slots().unwrap();
        assert_eq!(slots[0].context_usage.as_ref(), Some(&usage));
        assert!(slots[0].stop_notify_muted);

        rw.set_stop_notify_muted("01JLEGACY00000000000000001", false)
            .unwrap();
        assert!(!rw.slots().unwrap()[0].stop_notify_muted);
    }

    #[test]
    fn rebind_live_pid_updates_pid_and_clears_restore_and_interrupted_state() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("registry.db");
        let mut reg = Registry::open(&db).unwrap();
        let ctx = Context {
            now_ms: 1_000,
            pid: Some(11111),
            pid_start: Some("old-start".into()),
            tmux: None,
            launch_args: None,
            provider: None,
        };
        reg.apply(
            &Event::Start {
                source: StartSource::Startup,
                session_id: "conv-agy-1".into(),
                cwd: "/tmp/demo".into(),
                title: Some("worker-alpha".into()),
                transcript_path: None,
            },
            &ctx,
        )
        .unwrap();
        let slot = reg.slots().unwrap().pop().unwrap();
        assert!(reg.claim_restore(&slot, 2_000).unwrap());
        reg.record_lost_of(&slot.slot_id, Some(11111), 3_000)
            .unwrap();

        assert!(reg
            .rebind_live_pid(&slot.slot_id, 22222, Some("new-start"), 4_000)
            .unwrap());
        let after = reg.slots().unwrap().pop().unwrap();
        assert_eq!(after.pid, Some(22222));
        assert_eq!(after.pid_start.as_deref(), Some("new-start"));
        assert_eq!(after.status, Status::Running);
        assert!(after.restore_started_at_ms.is_none());
        assert!(after.ended_at_ms.is_none());
        assert!(after.end_reason.is_none());
        assert_eq!(after.name.as_deref(), Some("worker-alpha"));
    }

    #[test]
    fn session_end_closed_during_restart_window_coerces_to_interrupted_without_ended_event() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("registry.db");
        let mut reg = Registry::open(&db).unwrap();
        let base_ctx = Context {
            now_ms: 10_000,
            pid: Some(4242),
            pid_start: Some("start-4242".into()),
            tmux: None,
            launch_args: None,
            provider: None,
        };
        reg.apply(
            &Event::Start {
                source: StartSource::Startup,
                session_id: "conv-restart-1".into(),
                cwd: "/tmp/demo".into(),
                title: Some("worker-restart".into()),
                transcript_path: None,
            },
            &base_ctx,
        )
        .unwrap();
        let slot = reg.slots().unwrap().pop().unwrap();
        assert!(reg.claim_restore(&slot, 11_000).unwrap());

        // SIGTERM during `cc-moss restart` makes agy emit `SessionEnd(Closed("other"))`
        // inside PENDING_WINDOW_MS: must coerce to Interrupted and emit no ended/interrupted event.
        let end_ctx = Context {
            now_ms: 11_500,
            ..base_ctx.clone()
        };
        reg.apply(
            &Event::End {
                session_id: "conv-restart-1".into(),
                reason: EndReason::Closed("other".into()),
            },
            &end_ctx,
        )
        .unwrap();

        let after = reg.slots().unwrap().pop().unwrap();
        assert_eq!(after.status, Status::Interrupted);
        let events = reg
            .events_filtered(Some(0), Some(&slot.slot_id), 50)
            .unwrap();
        assert!(
            !events
                .iter()
                .any(|e| e.kind == "ended" || e.kind == "interrupted"),
            "restart window must suppress ended/interrupted events, got: {events:?}"
        );

        // Outside PENDING_WINDOW_MS, `SessionEnd(Closed)` still marks Closed and emits `ended`.
        let expired_ctx = Context {
            now_ms: 11_000 + crate::restore::PENDING_WINDOW_MS + 1_000,
            ..base_ctx
        };
        reg.apply(
            &Event::End {
                session_id: "conv-restart-1".into(),
                reason: EndReason::Closed("prompt_input_exit".into()),
            },
            &expired_ctx,
        )
        .unwrap();

        let closed = reg.slots().unwrap().pop().unwrap();
        assert_eq!(closed.status, Status::Closed);
        let events_after = reg
            .events_filtered(Some(0), Some(&slot.slot_id), 50)
            .unwrap();
        assert!(
            events_after.iter().any(|e| e.kind == "ended"),
            "expired restart window should emit ended event, got: {events_after:?}"
        );
    }

    #[test]
    fn archive_superseded_moss_archives_only_dead_moss_slots() {
        let mut reg = Registry::open_in_memory().unwrap();
        let make_ctx = |pid: u32, now_ms: i64| Context {
            pid: Some(pid),
            pid_start: Some(format!("start-{pid}")),
            tmux: None,
            launch_args: None,
            provider: None,
            now_ms,
        };
        for (sid, pid) in [
            ("moss-live", 101),
            ("moss-dead", 102),
            ("regular-dead", 103),
        ] {
            reg.apply_with(
                &Event::Start {
                    source: StartSource::Startup,
                    session_id: sid.into(),
                    cwd: "/tmp/demo".into(),
                    title: Some(sid.into()),
                    transcript_path: None,
                },
                &make_ctx(pid, 1_000),
                &|_, _| true,
            )
            .unwrap();
        }
        let slot_id_of = |sid: &str| {
            reg.slots()
                .unwrap()
                .into_iter()
                .find(|s| s.session_id == sid)
                .unwrap()
                .slot_id
        };
        let live_id = slot_id_of("moss-live");
        let dead_id = slot_id_of("moss-dead");
        let regular_id = slot_id_of("regular-dead");
        reg.set_role(&live_id, crate::moss::ROLE).unwrap();
        reg.set_role(&dead_id, crate::moss::ROLE).unwrap();

        // Standard archive() still refuses Moss slots even when dead.
        let standard = reg
            .archive(std::slice::from_ref(&dead_id), "you", &|_| false, 2_000)
            .unwrap();
        assert!(standard.is_empty());

        // archive_superseded_moss() archives dead Moss only, skipping running Moss and non-Moss.
        let archived = reg
            .archive_superseded_moss(
                &[live_id.clone(), dead_id.clone(), regular_id.clone()],
                "auto",
                &|s| s.slot_id == live_id,
                3_000,
            )
            .unwrap();
        assert_eq!(archived, vec![dead_id.clone()]);

        let by_id: std::collections::HashMap<_, _> = reg
            .slots()
            .unwrap()
            .into_iter()
            .map(|s| (s.slot_id.clone(), s))
            .collect();
        assert!(!by_id[&live_id].is_archived());
        assert!(by_id[&dead_id].is_archived());
        assert_eq!(by_id[&dead_id].archived_by.as_deref(), Some("auto"));
        assert!(!by_id[&regular_id].is_archived());

        let events = reg.events(None, 20).unwrap();
        assert!(events
            .iter()
            .any(|e| e.kind == "archived" && e.detail["by"] == "auto" && e.detail["count"] == 1));
    }
}
