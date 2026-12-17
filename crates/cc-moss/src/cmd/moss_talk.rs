//! The daemon's side of talking to Moss: it types the inbox into Moss's
//! terminal one message at a time, takes each reply from Moss's transcript
//! into chat.jsonl, and tells Moss what happens to the other sessions.
//! The rules are in `moss_core::moss::{inbox, reply, digest, markers}`; this
//! file talks to tmux, the registry and the files.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use moss_core::agent::AgentKind;
use moss_core::moss::chat::{self, Line};
use moss_core::moss::digest::{self, Change, Digest};
use moss_core::moss::inbox::{self, InFlight, Outcome, Pane};
use moss_core::moss::progress::{self, TurnPhase, TurnProgress, PROGRESS_SCHEMA};
use moss_core::moss::reply::{self, Claim, Timing, Verdict};
use moss_core::moss::slash::{self, Slash};
use moss_core::moss::{self, markers};
use moss_core::proactive::{
    enqueue_notice, is_heartbeat_ok_or_silent, new_notice_id, ProactiveNotice, ProactiveNoticeKind,
    PROACTIVE_NOTICE_SCHEMA,
};
use moss_core::registry::Registry;
use moss_core::slack::policy::sanitize_outbound;
use moss_core::slack::step_up::{
    clear_turn_taint_for_plane, record_turn_taint_for_plane, TurnTaint, OWNER_MAIN_PLANE,
};
use moss_core::slot::{now_ms, rfc3339, Status};
use moss_core::tmux::CaptureOptions;
use moss_core::transcript::TranscriptActivity;

use super::moss::{isolated_tmux, test_millis};

/// How often the inbox is looked at while nothing is in flight.
const INBOX_EVERY: Duration = Duration::from_millis(250);
/// How often the registry is read for Moss's transcript and session news.
const REGISTRY_EVERY: Duration = Duration::from_secs(2);
/// tmux buffer the daemon pastes from.
const BUFFER: &str = "cc-moss-inbox";
/// Minimum time a transcript must remain unmodified before a pane-verified
/// idle empty prompt overrides a stale `turn_open == Some(true)` (defense in
/// depth for aborted turns whose error never reached the JSONL transcript).
const STALE_OPEN_TURN_GRACE: Duration = Duration::from_secs(15);
/// How often live `<home>/turn-progress.json` is refreshed during an active turn.
const PROGRESS_WRITE_EVERY: Duration = Duration::from_secs(2);
/// Retry interval for `Escape` while unwinding an out-of-band abort.
const IN_FLIGHT_CLAIM_FILE: &str = "in-flight-claim.json";
const IN_FLIGHT_CLAIM_SCHEMA: u32 = 1;
/// Maximum age for resuming a persisted in-flight claim across a daemon restart.
const IN_FLIGHT_RESUME_MAX_AGE_MS: i64 = 15 * 60 * 1000;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct PersistedClaim {
    schema: u32,
    sent: InFlight,
    transcript: PathBuf,
    from: u64,
}
const ABORT_ESCAPE_RETRY_MS: i64 = 2_000;
/// Maximum `Escape` key attempts during an out-of-band abort unwind.
const ABORT_MAX_ESCAPES: u8 = 3;
/// Grace period (15s) to wait for transcript/pane confirmation before releasing
/// `aborting` (while keeping `turn-taint.json` armed if the backend turn is still open).
const ABORT_GRACE_MS: i64 = 15_000;
/// Timeout extension increment while a long-running tool / `moss act` is actively executing.
const LONG_TURN_EXTEND_STEP: Duration = Duration::from_secs(60);
/// Hard ceiling for `no_start` / long-turn timeout extensions (5 minutes).
const LONG_TURN_EXTEND_CEILING: Duration = Duration::from_secs(5 * 60);
/// Freshness window (60s) for treating `agent-status.json` / `turn-progress.json` as active progress.
const LONG_TURN_ACTIVE_WINDOW_MS: i64 = 60_000;

/// Extension state tracked alongside the active [`Claim`] so long-running tool turns
/// (e.g. a 61s `act restart`) extend their deadline instead of cutting off mid-flight.
#[derive(Debug, Clone)]
struct ClaimExtState {
    initial_from: u64,
    current_timing: Timing,
    last_screen_hash: Option<u64>,
}

fn hash_screen_plain(screen: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    inbox::plain(screen).hash(&mut h);
    h.finish()
}

fn has_active_act_request(home: &Path) -> bool {
    let actions_dir = moss_core::moss::act::dir(home);
    if actions_dir
        .join(super::act::ACTION_RUNNING_MARKER)
        .is_file()
    {
        return true;
    }
    let Ok(dir) = moss_core::moss::dir::Dir::open(home, "actions") else {
        return false;
    };
    dir.files("json")
        .into_iter()
        .any(|name| !name.ends_with(".result.json"))
}

fn is_extendable_timeout_reason(why: &str) -> bool {
    why == "the message never showed up in Moss's transcript" || why == "no reply from Moss in time"
}

/// Active out-of-band abort unwind state: keeps `turn-taint.json` armed and
/// blocks next-message dispatch until the backend turn actually closes/idles.
#[derive(Debug, Clone)]
struct AbortingTurn {
    msg_id: String,
    started_at_ms: i64,
    last_escape_ms: i64,
    escape_attempts: u8,
}

/// Moss's terminal through tmux, found by its role mark.
pub struct TmuxPane<'a> {
    socket: &'a str,
    /// A file only the daemon writes, for `load-buffer`.
    scratch: PathBuf,
    target: Option<String>,
}

impl<'a> TmuxPane<'a> {
    pub fn new(socket: &'a str, state: &Path) -> TmuxPane<'a> {
        TmuxPane {
            socket,
            scratch: moss_core::daemon::Paths::new(state)
                .dir
                .join("moss-paste.txt"),
            target: None,
        }
    }

    fn target(&mut self) -> Result<String, String> {
        if let Some(t) = &self.target {
            return Ok(t.clone());
        }
        let seen = super::moss::look(self.socket);
        let id = seen
            .live
            .first()
            .cloned()
            .ok_or_else(|| "Moss's tmux session is not there".to_string())?;
        self.target = Some(id.clone());
        Ok(id)
    }
}

impl Pane for TmuxPane<'_> {
    fn paste(&mut self, text: &str) -> Result<(), String> {
        let target = self.target()?;
        // From a file: a long message would not fit in one tmux command.
        isolated_tmux(self.socket)
            .paste_text(&target, BUFFER, &self.scratch, text)
            .map_err(|e| format!("{e:#}"))
    }

    fn screen(&mut self) -> Result<String, String> {
        let target = self.target()?;
        isolated_tmux(self.socket)
            .capture_pane(
                &target,
                CaptureOptions {
                    escape_sequences: true,
                    start_line: None,
                },
            )
            .map_err(|e| format!("{e:#}"))
    }

    fn key(&mut self, key: &str) -> Result<(), String> {
        let target = self.target()?;
        isolated_tmux(self.socket)
            .send_key(&target, key)
            .map_err(|e| format!("{e:#}"))
    }

    fn wait(&mut self, how_long: Duration) {
        std::thread::sleep(how_long);
    }

    fn attached(&mut self) -> Option<bool> {
        // Moss's server is its own: any client is someone at its terminal.
        isolated_tmux(self.socket).has_clients()
    }

    fn mark(&mut self) -> Option<i64> {
        let target = self.target().ok()?;
        let (history, cursor) = isolated_tmux(self.socket).pane_history_cursor(&target)?;
        Some(history + cursor)
    }

    fn screen_since(&mut self, mark: i64) -> Result<String, String> {
        let target = self.target()?;
        let tmux = isolated_tmux(self.socket);
        let history = tmux
            .pane_history_size(&target)
            .ok_or_else(|| "tmux did not say its history size".to_string())?;
        // Lines above the visible screen are negative.
        tmux.capture_pane(
            &target,
            CaptureOptions {
                escape_sequences: true,
                start_line: Some(mark - history),
            },
        )
        .map_err(|e| format!("{e:#}"))
    }

    fn fit(&mut self, columns: u32, rows: u32) {
        let Ok(target) = self.target() else {
            return;
        };
        let tmux = isolated_tmux(self.socket);
        let Some((w, h)) = tmux.window_size(&target) else {
            return;
        };
        if w >= columns && h >= rows {
            return;
        }
        // A Moss started before cc-moss sized it. On its window only (see
        // `launch_moss`): tmux 3.5 and older crash on a server-wide one.
        let _ = tmux.resize_window_manual(&target, columns.max(w), rows.max(h));
    }
}

/// A `/compact` running in Moss's terminal.
struct Compacting {
    id: String,
    since: Instant,
}

/// The longest a `/compact` is waited for.
const COMPACT_LIMIT: Duration = Duration::from_secs(5 * 60);

/// Metadata tracked for an active `KIND_HEARTBEAT` / `KIND_CRON` / `KIND_DELEGATION` /
/// `KIND_CALLBACK` / `KIND_STEP_UP_RESUME` turn.
#[derive(Debug, Clone)]
struct ProactiveTurnMeta {
    kind: String,
    title: Option<String>,
    target_channel: Option<String>,
    target_thread_ts: Option<String>,
    route_owner_dm: bool,
}

/// The conversation with one running Moss.
pub struct Talk {
    home: PathBuf,
    state: PathBuf,
    courier: inbox::Courier,
    claim: Option<(InFlight, Claim)>,
    claim_ext: Option<ClaimExtState>,
    digest: Digest,
    timing: Timing,
    registry_every: Duration,
    /// Moss's transcript, from its record in the registry.
    transcript: Option<PathBuf>,
    /// The last registry event read; `None` until the first read, which
    /// starts from now (old news is not told).
    cursor: Option<i64>,
    next_inbox: Instant,
    next_registry: Instant,
    waiting_shown: bool,
    compacting: Option<Compacting>,
    /// News lines (ids) that were only finished turns (or internal silent flushes).
    quiet: std::collections::HashSet<String>,
    /// Message IDs of silent `memoryFlush` turns (always suppressed, zero outbound delivery).
    memory_flushes: std::collections::HashSet<String>,
    /// Metadata for proactive `KIND_HEARTBEAT` / `KIND_CRON` turns: `HEARTBEAT_OK` /
    /// `[SILENT]` replies are muted, while non-silent replies are pushed as notices.
    proactive_turns: std::collections::HashMap<String, ProactiveTurnMeta>,
    /// Message ID of the currently dispatched turn on `OWNER_MAIN_PLANE`, used for
    /// exact turn-ID-scoped taint clearing (never clearing un-dispatched queued turns).
    active_turn_id: Option<String>,
    /// Tracks whether the transcript previously showed an open turn so we can
    /// clear daemon turn taint on genuine turn-finish transitions outside `claim`.
    was_open_turn: bool,
    /// Policy controlling transcript byte-size watermark for silent `memoryFlush`.
    flush_policy: moss_core::brain::snapshot::MemoryFlushPolicy,
    /// Message ID of a `/compact` command that has already queued its single pre-compaction flush.
    flushed_for_compact: Option<String>,
    /// Transcript byte size recorded when the last watermark-triggered flush was queued.
    last_watermark_flush_size: u64,
    /// Per news line (id): what it said of each session (slot id → state).
    told: std::collections::HashMap<String, std::collections::BTreeMap<String, String>>,
    /// Claude Code shows a choice in place of its input box (F59): nothing
    /// is typed in, so no key ever lands on that choice.
    pub blocked: bool,
    /// Last timestamp when `<home>/turn-progress.json` was written (for throttling).
    last_progress_write_ms: i64,
    /// Last stale transcript mtime already logged when unblocking an idle pane.
    last_unblocked_mtime: Option<std::time::SystemTime>,
    /// Out-of-band abort unwind waiting for backend turn close / pane idleness.
    aborting: Option<AbortingTurn>,
}

/// Whether a change is still so: a session still dropped. Finished turns
/// stay news. A session that is gone from the
/// registry is not.
fn still_so(c: &Change, slots: &[moss_core::slot::Slot]) -> bool {
    let Some(slot) = slots.iter().find(|s| s.slot_id == c.slot_id) else {
        return false;
    };
    match c.kind {
        digest::Kind::Disconnected => {
            crate::reconcile::slot_effective_status(slot) != Status::Running
        }
        digest::Kind::Done => true,
    }
}

impl Talk {
    pub fn new(state: &Path) -> Talk {
        let default = Timing::default();
        let timing = Timing {
            settle: test_millis("CC_MOSS_MOSS_SETTLE_MS").unwrap_or(default.settle),
            look_every: test_millis("CC_MOSS_MOSS_LOOK_MS").unwrap_or(default.look_every),
            no_start: test_millis("CC_MOSS_MOSS_NO_START_MS").unwrap_or(default.no_start),
            turn: test_millis("CC_MOSS_MOSS_TURN_MS").unwrap_or(default.turn),
            late: test_millis("CC_MOSS_MOSS_LATE_MS").unwrap_or(default.late),
        };
        let window = test_millis("CC_MOSS_DIGEST_WINDOW_MS").unwrap_or(digest::WINDOW);
        let watermark = super::app::test_override("CC_MOSS_FLUSH_WATERMARK_BYTES")
            .and_then(|v| v.to_str()?.trim().parse::<u64>().ok())
            .unwrap_or(moss_core::brain::snapshot::DEFAULT_FLUSH_WATERMARK_BYTES);
        let now = Instant::now();
        Talk {
            home: moss::home_dir(state),
            state: state.to_path_buf(),
            courier: inbox::Courier::default(),
            claim: None,
            claim_ext: None,
            digest: Digest::new(window, digest::REPEAT),
            timing,
            registry_every: test_millis("CC_MOSS_MOSS_REGISTRY_MS").unwrap_or(REGISTRY_EVERY),
            transcript: None,
            cursor: None,
            next_inbox: now,
            next_registry: now,
            waiting_shown: true,
            compacting: None,
            quiet: Default::default(),
            memory_flushes: Default::default(),
            proactive_turns: Default::default(),
            active_turn_id: None,
            was_open_turn: false,
            flush_policy: moss_core::brain::snapshot::MemoryFlushPolicy::new(watermark),
            flushed_for_compact: None,
            last_watermark_flush_size: 0,
            told: Default::default(),
            blocked: false,
            last_progress_write_ms: 0,
            last_unblocked_mtime: None,
            aborting: None,
        }
    }

    /// Whether a user or internal turn (or `/compact`), including an attached
    /// terminal turn or boot turn recorded in the transcript, is currently in flight.
    pub fn has_in_flight(&self) -> bool {
        self.claim.is_some()
            || self.aborting.is_some()
            || self.compacting.is_some()
            || self
                .transcript
                .as_deref()
                .and_then(moss_core::transcript::turn_open)
                == Some(true)
    }

    /// A new Moss runs: the one that had the message in flight is gone,
    /// so its reply will not come.
    pub fn moss_restarted(&mut self, log: &dyn Fn(&str)) {
        let restarted_turn_id = self
            .claim
            .take()
            .map(|(sent, _)| {
                self.received(&sent, now_ms(), "Moss restarted before it replied", log);
                sent.id
            })
            .or_else(|| self.aborting.take().map(|ab| ab.msg_id))
            .or_else(|| self.active_turn_id.take());
        self.courier.done();
        self.claim_ext = None;
        self.compacting = None;
        self.aborting = None;
        self.flushed_for_compact = None;
        self.last_watermark_flush_size = 0;
        self.proactive_turns.clear();
        self.active_turn_id = None;
        self.was_open_turn = false;
        if let Some(turn_id) = restarted_turn_id {
            let _ = clear_turn_taint_for_plane(&self.state, OWNER_MAIN_PLANE, Some(&turn_id));
        }
        self.transcript = None;
        self.clear_in_flight_claim();
        self.last_progress_write_ms = 0;
        self.last_unblocked_mtime = None;
        progress::clear(&self.home);
        progress::clear_active_target(&self.home, None);
        progress::clear_agent_status(&self.home, None);
        progress::clear_turn_plan(&self.home, None);
        self.show_waiting(false);
    }

    fn in_flight_claim_path(&self) -> PathBuf {
        self.home.join(IN_FLIGHT_CLAIM_FILE)
    }

    fn save_in_flight_claim(&self, sent: &InFlight, transcript: &Path, from: u64) {
        if transcript.as_os_str().is_empty() || !transcript.is_absolute() {
            return;
        }
        let path = self.in_flight_claim_path();
        if std::fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_symlink()) {
            return;
        }
        let payload = PersistedClaim {
            schema: IN_FLIGHT_CLAIM_SCHEMA,
            sent: sent.clone(),
            transcript: transcript.to_path_buf(),
            from,
        };
        let Ok(bytes) = serde_json::to_vec(&payload) else {
            return;
        };
        let _ = moss_core::fs_atomic::write_atomic_private(&path, &bytes);
    }

    fn clear_in_flight_claim(&self) {
        let path = self.in_flight_claim_path();
        if std::fs::symlink_metadata(&path).is_ok() {
            let _ = std::fs::remove_file(&path);
        }
    }

    fn load_in_flight_claim(&self) -> Option<PersistedClaim> {
        let path = self.in_flight_claim_path();
        let meta = std::fs::symlink_metadata(&path).ok()?;
        if meta.file_type().is_symlink() || !meta.file_type().is_file() || meta.len() > 64 * 1024 {
            return None;
        }
        let raw = std::fs::read(&path).ok()?;
        let parsed: PersistedClaim = serde_json::from_slice(&raw).ok()?;
        if parsed.schema != IN_FLIGHT_CLAIM_SCHEMA
            || parsed.sent.id.trim().is_empty()
            || !parsed.transcript.is_absolute()
            || !parsed.transcript.is_file()
        {
            return None;
        }
        Some(parsed)
    }

    /// At daemon start: if Moss is still alive in its tmux session and we have a
    /// fresh persisted `in-flight-claim.json` matching an unanswered turn, re-adopt
    /// that turn seamlessly so daemon binary upgrades never drop live Slack replies.
    /// Any other unanswered turns (or all turns when Moss is dead) receive the
    /// standard restart recovery notice.
    pub fn recover_or_resume(&mut self, moss_alive: bool, log: &dyn Fn(&str)) {
        self.mark_legacy_checkups(log);
        let unanswered = chat::unanswered_turns(&self.home);
        let now = now_ms();

        let resumed_id = if moss_alive {
            self.load_in_flight_claim().and_then(|persisted| {
                let fresh = persisted.sent.at_ms > 0
                    && now.saturating_sub(persisted.sent.at_ms) <= IN_FLIGHT_RESUME_MAX_AGE_MS;
                let still_unanswered = unanswered.iter().any(|(id, _)| id == &persisted.sent.id);
                if !fresh || !still_unanswered {
                    return None;
                }
                let sent = persisted.sent;
                let id = sent.id.clone();
                if let Some(
                    kind @ (inbox::KIND_HEARTBEAT
                    | inbox::KIND_CRON
                    | inbox::KIND_DELEGATION
                    | inbox::KIND_CALLBACK
                    | inbox::KIND_STEP_UP_RESUME),
                ) = sent.kind.as_deref()
                {
                    let route_owner_dm = sent.route_owner_dm
                        || (matches!(kind, inbox::KIND_CALLBACK | inbox::KIND_STEP_UP_RESUME)
                            && sent.target_channel.is_none());
                    self.proactive_turns.insert(
                        id.clone(),
                        ProactiveTurnMeta {
                            kind: kind.to_string(),
                            title: sent.proactive_title.clone(),
                            target_channel: sent.target_channel.clone(),
                            target_thread_ts: sent.target_thread_ts.clone(),
                            route_owner_dm,
                        },
                    );
                }
                let claim = Claim::new(
                    persisted.transcript.clone(),
                    persisted.from,
                    &sent.tail,
                    sent.at_ms,
                    self.timing,
                );
                self.transcript = Some(persisted.transcript);
                self.active_turn_id = Some(id.clone());
                self.claim_ext = Some(ClaimExtState {
                    initial_from: persisted.from,
                    current_timing: self.timing,
                    last_screen_hash: None,
                });
                self.claim = Some((sent, claim));
                log(&format!(
                    "moss: resumed in-flight turn {id} across daemon restart (moss still running)"
                ));
                Some(id)
            })
        } else {
            None
        };

        if resumed_id.is_none() {
            self.clear_in_flight_claim();
            progress::clear(&self.home);
            progress::clear_active_target(&self.home, None);
            progress::clear_agent_status(&self.home, None);
            progress::clear_turn_plan(&self.home, None);
        }

        for (id, from) in unanswered {
            if resumed_id.as_deref() == Some(id.as_str()) {
                continue;
            }
            let sent = InFlight {
                id,
                from,
                tail: String::new(),
                at_ms: 0,
                ..InFlight::default()
            };
            self.received(&sent, now, "the daemon restarted before the reply", log);
        }
    }

    /// At daemon start: human messages (`you`, `slack-owner`, `slack-channel`)
    /// a daemon before this one sent and never saw answered get their recovery notice.
    #[cfg(test)]
    pub fn recover(&self, log: &dyn Fn(&str)) {
        self.clear_in_flight_claim();
        self.mark_legacy_checkups(log);
        progress::clear(&self.home);
        progress::clear_active_target(&self.home, None);
        progress::clear_agent_status(&self.home, None);
        progress::clear_turn_plan(&self.home, None);
        for (id, from) in chat::unanswered_turns(&self.home) {
            let sent = InFlight {
                id,
                from,
                tail: String::new(),
                at_ms: 0,
                ..InFlight::default()
            };
            self.received(
                &sent,
                now_ms(),
                "the daemon restarted before the reply",
                log,
            );
        }
    }

    /// Checkup requests a cc-moss before 0.3.10 queued carry no `kind`:
    /// known by their text (either language, with or without the brief),
    /// they are marked as checkups in place, keeping their id and so their
    /// place in line.
    fn mark_legacy_checkups(&self, log: &dyn Fn(&str)) {
        let texts: Vec<String> = [(false, false), (false, true), (true, false), (true, true)]
            .iter()
            .map(|(zh, brief)| super::checkup::daily_request(*zh, *brief))
            .collect();
        for (path, message) in inbox::waiting(&self.home) {
            let Some(message) = message.filter(|m| m.is_news() && texts.contains(&m.text)) else {
                continue;
            };
            let marked = inbox::Message {
                kind: Some(inbox::KIND_CHECKUP.into()),
                ..message
            };
            let done =
                inbox::take(&self.home, &path).and_then(|()| inbox::put(&self.home, &marked));
            if let Err(e) = done {
                log(&format!(
                    "moss: error: marking an older checkup request: {e}"
                ));
            }
        }
    }

    /// The stand-in reply when Moss's own cannot be had.
    fn received(&self, sent: &InFlight, now_ms: i64, why: &str, log: &dyn Fn(&str)) {
        log(&format!("moss: no reply taken for {}: {why}", sent.id));
        let text = if let Some(err) = why.strip_prefix(reply::BACKEND_ERROR_PREFIX) {
            tr!(
                format!("Backend returned an error ({err}) and couldn't finish this turn. The queue is clear — feel free to send it again."),
                format!("刚才后台模型返回了个报错（{err}），这条没能正常跑完。队列已经疏通好了，方便的话再发我一次接着处理。")
            )
        } else if why.contains("restarted before") {
            tr!(
                "Background service restarted mid-turn before I finished this one. Send it again if you still need it.",
                "刚后台刚好重启了一下，前面这条没接完。如果还需要处理，方便再发我一次。"
            )
            .to_string()
        } else {
            let persona = super::moss::resolve_persona_name(&self.state, &self.home);
            tr!(
                format!(
                    "{persona} hit a snag fetching the full reply — feel free to nudge me again and I'll pick it right back up."
                ),
                format!(
                    "{persona} 刚才这边卡了一下没取到完整回复，方便的话再说一声我接着处理。"
                )
            )
        };
        let line = Line {
            reply_to: Some(sent.id.clone()),
            fallback: true,
            // Nobody waits on a reply to session news, silent memory flushes, or proactive turns.
            // Human senders (`you`, `slack-owner`, `slack-channel`) ALWAYS receive a non-silent
            // fallback notice so Slack never sits silently when a turn fails or times out.
            silent: !chat::is_human_sender(&sent.from)
                || self.quiet.contains(&sent.id)
                || self.memory_flushes.contains(&sent.id)
                || self.proactive_turns.contains_key(&sent.id),
            ..Line::message(
                &inbox::new_id(now_ms),
                &rfc3339(now_ms),
                chat::FROM_MOSS,
                &text,
            )
        };
        self.record(&line, log);
    }

    /// One go of the daemon's loop, while Moss runs.
    pub fn tick(
        &mut self,
        socket: &str,
        backend: AgentKind,
        now: Instant,
        digest_on: bool,
        log: &dyn Fn(&str),
    ) {
        let now_ms = now_ms();
        if now >= self.next_registry {
            self.next_registry = now + self.registry_every;
            if let Err(e) = self.read_registry(now_ms) {
                log(&format!("moss: error: reading the registry: {e:#}"));
            }
        }
        if self.digest.is_due(now_ms) {
            // Checked against the registry right before it goes: news that
            // is no longer so (handled meanwhile) is not told.
            let slots = self.slots();
            let still = |c: &Change| still_so(c, &slots);
            let zh = crate::i18n::lang() == crate::i18n::Lang::Zh;
            self.dispatch_due_digest(now_ms, zh, digest_on, &still, log);
        }
        let mut pane = TmuxPane::new(socket, &self.state);
        self.tick_pane(&mut pane, backend, now, now_ms, log);
    }

    /// True while a pasted message is actively awaiting a reply from Moss.
    pub fn is_waiting_reply(&self) -> bool {
        self.claim.is_some()
    }

    fn tick_pane(
        &mut self,
        pane: &mut dyn Pane,
        backend: AgentKind,
        now: Instant,
        now_ms: i64,
        log: &dyn Fn(&str),
    ) {
        if self.aborting.is_some() {
            self.tick_aborting(pane, now_ms, log);
            return;
        }
        if self.claim.is_some() {
            self.take_reply(pane, now_ms, log);
            return;
        }
        if self.compacting.is_some() {
            self.check_compact(pane, now, now_ms, log);
            return;
        }
        // Clean up any stale abort signal when no turn is in flight so it can
        // never cancel a future turn.
        let _ = progress::take_abort(&self.home);
        // Markers left from turns no message of ours started; still harvest
        // any transcript path reported by AGY's Stop hook.
        let (_, stop_transcript) = reply::take_stops_with_transcript(&self.home);
        if let Some(tp) = stop_transcript {
            self.transcript = Some(tp);
        }
        self.show_waiting(false);
        if now < self.next_inbox {
            return;
        }
        self.next_inbox = now + INBOX_EVERY;
        if self.blocked {
            return;
        }
        let mut turn = self
            .transcript
            .as_deref()
            .and_then(moss_core::transcript::turn_open);
        // Defense-in-depth deadlock guard: if no claim is in flight yet the
        // transcript still appears open, and the file has been quiet for
        // STALE_OPEN_TURN_GRACE while the live terminal is sitting idle at an
        // empty input box, unblock inbox delivery cleanly.
        if turn == Some(true) {
            if let Some(tp) = self.transcript.as_deref() {
                let mtime = std::fs::metadata(tp).ok().and_then(|m| m.modified().ok());
                let quiet = mtime
                    .and_then(|m| std::time::SystemTime::now().duration_since(m).ok())
                    .is_some_and(|age| age >= STALE_OPEN_TURN_GRACE);
                if quiet
                    && pane.screen().is_ok_and(|s| {
                        inbox::input_empty(&s) && !reply::working(&s) && !reply::confirm_prompt(&s)
                    })
                {
                    if self.last_unblocked_mtime != mtime {
                        self.last_unblocked_mtime = mtime;
                        log("moss: transcript reported open turn while pane is idle at prompt; unblocking inbox");
                    }
                    turn = Some(false);
                }
            }
        }
        let is_open_turn = match turn {
            Some(true) => true,
            Some(false) => false,
            None => {
                self.was_open_turn
                    && !pane
                        .screen()
                        .is_ok_and(|s| inbox::input_empty(&s) && !reply::working(&s))
            }
        };
        if self.was_open_turn && !is_open_turn {
            if let Some(turn_id) = self.active_turn_id.take() {
                let _ = clear_turn_taint_for_plane(&self.state, OWNER_MAIN_PLANE, Some(&turn_id));
            }
        }
        self.was_open_turn = is_open_turn;
        let transcript = self.transcript.clone().unwrap_or_default();
        let from = if transcript.as_os_str().is_empty() {
            0
        } else {
            std::fs::metadata(&transcript).map_or(0, |m| m.len())
        };
        if from < self.last_watermark_flush_size {
            self.last_watermark_flush_size = if from < self.flush_policy.watermark_bytes {
                0
            } else {
                from
            };
        }
        // Watermark-triggered pre-compaction silent memoryFlush when the
        // transcript grows past the configured watermark (and >= 25% since last flush).
        // Skip while a `/compact` already triggered its pre-compaction flush.
        if self.flushed_for_compact.is_none()
            && ready_to_send_for(backend, self.transcript.as_deref(), turn)
            && self
                .flush_policy
                .should_flush_watermark(from, self.last_watermark_flush_size)
        {
            let already_waiting = inbox::waiting(&self.home).into_iter().any(|(_, m)| {
                m.is_some_and(|m| m.kind.as_deref() == Some(inbox::KIND_MEMORY_FLUSH))
            });
            if !already_waiting && self.enqueue_memory_flush(now_ms, log).is_some() {
                self.last_watermark_flush_size = from;
            }
        }
        // The inbox is a real folder, never a link elsewhere.
        if moss_core::moss::dir::Dir::open(&self.home, "inbox").is_err()
            || inbox::count(&self.home) == 0
        {
            return;
        }
        // Claude Moss waits for its boot transcript; AGY Moss has no boot turn
        // and creates its conversation transcript on the first message.
        if !ready_to_send_for(backend, self.transcript.as_deref(), turn) {
            return;
        }
        // Never paste a user message into a first-run onboarding/login/bypass dialog:
        // hold it safely in inbox so `watch_screen` marks Moss blocked and auto-delivers
        // as soon as the user finishes setup in Moss's terminal.
        if pane
            .screen()
            .ok()
            .and_then(|s| reply::blocking_dialog(&s))
            .is_some()
        {
            return;
        }
        // A silent memoryFlush or slash command at the head of the queue.
        if let Some((path, Some(message))) = inbox::waiting(&self.home).into_iter().next() {
            if message.from == chat::FROM_YOU {
                if let Some(command) = slash::classify(&message.text) {
                    if matches!(command, Slash::Compact)
                        && self.flushed_for_compact.as_deref() != Some(message.id.as_str())
                    {
                        self.flushed_for_compact = Some(message.id.clone());
                        if self.enqueue_memory_flush(now_ms, log).is_some() {
                            self.last_watermark_flush_size = from;
                            // Fall through to `courier.step` so the queued silent
                            // memoryFlush (sorted ahead of /compact) dispatches first.
                        } else {
                            self.command(&path, &message, command, backend, pane, turn, now, log);
                            return;
                        }
                    } else {
                        self.command(&path, &message, command, backend, pane, turn, now, log);
                        return;
                    }
                }
            }
        }
        let state = &self.state;
        let no_active_turn = self.active_turn_id.is_none();
        let outcomes = self
            .courier
            .step_with_hook(&self.home, pane, turn, now_ms, |msg| {
                let is_step_up_resume = msg.kind.as_deref() == Some(inbox::KIND_STEP_UP_RESUME);
                if is_step_up_resume {
                    // Approved Step-Up resume turn: explicitly clear any lingering plane taint
                    // so Moss immediately completes the approved action without re-tainting.
                    let _ = clear_turn_taint_for_plane(state, OWNER_MAIN_PLANE, None);
                    Ok(())
                } else if let Some(sources) = msg.taint_sources.as_ref().filter(|s| !s.is_empty()) {
                    let taint = TurnTaint {
                        turn_id: msg.id.clone(),
                        plane: OWNER_MAIN_PLANE.into(),
                        tainted_at_ms: now_ms,
                        sources: sources.clone(),
                    };
                    record_turn_taint_for_plane(state, OWNER_MAIN_PLANE, &taint)
                        .map_err(|e| format!("failed to persist turn taint (fail-closed): {e:#}"))
                } else {
                    if no_active_turn && turn != Some(true) {
                        // Recover cleanly from any stale taint left behind by a prior
                        // crashed daemon turn once no tainted turn is executing.
                        let _ = clear_turn_taint_for_plane(state, OWNER_MAIN_PLANE, None);
                    }
                    Ok(())
                }
            });
        self.show_input_busy(self.courier.input_busy());
        let expired = outcomes
            .iter()
            .filter(|o| matches!(o, Outcome::Expired { .. }))
            .count();
        if expired > 0 {
            log(&format!(
                "moss: {expired} session update(s) older than 6 hours dropped, not told"
            ));
        }
        for outcome in outcomes {
            match outcome {
                Outcome::Sent(sent) => {
                    self.active_turn_id = Some(sent.id.clone());
                    if let Some(ref ch) = sent.target_channel {
                        let _ = progress::write_active_target(
                            &self.home,
                            &progress::ActiveSlackTarget {
                                schema: PROGRESS_SCHEMA,
                                msg_id: sent.id.clone(),
                                channel_id: ch.clone(),
                                thread_ts: sent.target_thread_ts.clone().unwrap_or_default(),
                                updated_at_ms: now_ms,
                            },
                        );
                    } else {
                        progress::clear_active_target(&self.home, None);
                    }
                    progress::clear_agent_status(&self.home, None);
                    match sent.kind.as_deref() {
                        Some(inbox::KIND_MEMORY_FLUSH) => {
                            self.track_memory_flush(&sent.id);
                        }
                        Some(
                            kind @ (inbox::KIND_HEARTBEAT
                            | inbox::KIND_CRON
                            | inbox::KIND_DELEGATION
                            | inbox::KIND_CALLBACK
                            | inbox::KIND_STEP_UP_RESUME),
                        ) => {
                            let route_owner_dm = sent.route_owner_dm
                                || (matches!(
                                    kind,
                                    inbox::KIND_CALLBACK | inbox::KIND_STEP_UP_RESUME
                                ) && sent.target_channel.is_none());
                            self.proactive_turns.insert(
                                sent.id.clone(),
                                ProactiveTurnMeta {
                                    kind: kind.to_string(),
                                    title: sent.proactive_title.clone(),
                                    target_channel: sent.target_channel.clone(),
                                    target_thread_ts: sent.target_thread_ts.clone(),
                                    route_owner_dm,
                                },
                            );
                        }
                        _ => {}
                    }
                    if chat::is_human_sender(&sent.from) {
                        self.record(&Line::state(&sent.id, &rfc3339(now_ms), "sent", None), log);
                    }
                    let claim = Claim::new(
                        transcript.clone(),
                        from,
                        &sent.tail,
                        sent.at_ms,
                        self.timing,
                    );
                    self.claim_ext = Some(ClaimExtState {
                        initial_from: from,
                        current_timing: self.timing,
                        last_screen_hash: pane.screen().ok().map(|s| hash_screen_plain(&s)),
                    });
                    self.write_progress_snapshot(&sent, &claim, now_ms, true);
                    self.save_in_flight_claim(&sent, &transcript, from);
                    self.claim = Some((sent, claim));
                }
                Outcome::Cleared => log("moss: cleared stale input"),
                Outcome::Expired { .. } => {}
                Outcome::Failed { id, from, error } => {
                    let _ = clear_turn_taint_for_plane(&self.state, OWNER_MAIN_PLANE, Some(&id));
                    progress::clear_active_target(&self.home, Some(&id));
                    log(&format!("moss: error: message {id} did not go in: {error}"));
                    if chat::is_human_sender(&from) {
                        let line = Line::state(&id, &rfc3339(now_ms), "failed", Some(&error));
                        self.record(&line, log);
                    }
                }
            }
        }
    }

    /// Run a Claude Code command of yours (AMEND-2): refused ones at once,
    /// the rest once Moss is ready, like a message.
    #[allow(clippy::too_many_arguments)]
    fn command(
        &mut self,
        path: &Path,
        message: &inbox::Message,
        command: Slash,
        backend: AgentKind,
        pane: &mut dyn Pane,
        turn: Option<bool>,
        now: Instant,
        log: &dyn Fn(&str),
    ) {
        let name = command.name().to_string();
        let answer = |talk: &Talk, text: &str, fallback: bool, refused: bool| {
            let at = now_ms();
            let line = Line {
                reply_to: Some(message.id.clone()),
                command: Some(name.clone()),
                refused,
                fallback,
                ..Line::message(&inbox::new_id(at), &rfc3339(at), chat::FROM_MOSS, text)
            };
            talk.record(&line, log);
        };
        if let Slash::Refused(_) = command {
            let _ = inbox::take(&self.home, path);
            let text = tr!(
                "This one needs the terminal: click Open in Terminal at the top right.",
                "这个命令要在终端里用：点右上角「在终端打开」。"
            );
            answer(self, text, false, true);
            return;
        }
        let ready = turn != Some(true)
            && match self.courier.input(pane, now_ms()) {
                inbox::Input::Ready => true,
                inbox::Input::Cleared => {
                    log("moss: cleared stale input");
                    false
                }
                inbox::Input::Wait => false,
            };
        self.show_input_busy(self.courier.input_busy());
        if !ready {
            return;
        }
        let _ = inbox::take(&self.home, path);
        let at = rfc3339(now_ms());
        self.record(&Line::state(&message.id, &at, "sent", None), log);
        let failed = |talk: &Talk, error: &str| {
            log(&format!("moss: error: {name} did not run: {error}"));
            let line = Line::state(&message.id, &rfc3339(now_ms()), "failed", Some(error));
            talk.record(&line, log);
        };
        let timing = slash::Timing::default();
        match command {
            Slash::Display(_) => {
                pane.fit(inbox::COLUMNS, inbox::ROWS);
                match slash::show(pane, &inbox::printable(&message.text), timing) {
                    Ok(text) if !text.trim().is_empty() => answer(self, &text, false, false),
                    Ok(_) => answer(
                        self,
                        tr!("That command printed nothing.", "这个命令没有输出。"),
                        false,
                        false,
                    ),
                    Err(e) => failed(self, &e),
                }
            }
            Slash::Clear => match slash::run(pane, &inbox::printable(&message.text)) {
                Ok(()) => {
                    self.flushed_for_compact = None;
                    self.last_watermark_flush_size = 0;
                    self.was_open_turn = false;
                    if let Some(turn_id) = self.active_turn_id.take() {
                        let _ = clear_turn_taint_for_plane(
                            &self.state,
                            OWNER_MAIN_PLANE,
                            Some(&turn_id),
                        );
                    }
                    if backend == AgentKind::Agy {
                        // AGY allocates a new conversation directory on the next
                        // message; drop the old transcript path so we pick up the new one.
                        self.transcript = None;
                    }
                    let back = slash::Timing {
                        back: Duration::from_secs(10),
                        ..timing
                    };
                    slash::wait_ready(pane, back);
                    answer(
                        self,
                        tr!(
                            "Cleared Moss's conversation (its journal and memory are still there).",
                            "已清空 Moss 这一轮的对话（日志和记忆都还在）。"
                        ),
                        false,
                        false,
                    );
                }
                Err(e) => failed(self, &e),
            },
            Slash::Compact => {
                self.flushed_for_compact = None;
                match slash::run(pane, &inbox::printable(&message.text)) {
                    Ok(()) => {
                        self.compacting = Some(Compacting {
                            id: message.id.clone(),
                            since: now,
                        })
                    }
                    Err(e) => failed(self, &e),
                }
            }
            Slash::Refused(_) => {}
        }
    }

    /// A `/compact` is done once Moss is out of its turn and back at its
    /// prompt (or after [`COMPACT_LIMIT`]).
    fn check_compact(
        &mut self,
        pane: &mut dyn Pane,
        now: Instant,
        now_ms: i64,
        log: &dyn Fn(&str),
    ) {
        let Some(c) = &self.compacting else {
            return;
        };
        if now < self.next_inbox {
            return;
        }
        self.next_inbox = now + INBOX_EVERY;
        let elapsed = now.duration_since(c.since);
        let mut turn = self
            .transcript
            .as_deref()
            .and_then(moss_core::transcript::turn_open);
        // Defense-in-depth deadlock guard: if no claim is in flight yet the
        // transcript still appears open, and the file has been quiet for
        // STALE_OPEN_TURN_GRACE while the live terminal is sitting idle at an
        // empty input box, unblock inbox delivery cleanly.
        if turn == Some(true) {
            if let Some(tp) = self.transcript.as_deref() {
                let mtime = std::fs::metadata(tp).ok().and_then(|m| m.modified().ok());
                let quiet = mtime
                    .and_then(|m| std::time::SystemTime::now().duration_since(m).ok())
                    .is_some_and(|age| age >= STALE_OPEN_TURN_GRACE);
                if quiet
                    && pane.screen().is_ok_and(|s| {
                        inbox::input_empty(&s) && !reply::working(&s) && !reply::confirm_prompt(&s)
                    })
                {
                    if self.last_unblocked_mtime != mtime {
                        self.last_unblocked_mtime = mtime;
                        log("moss: transcript reported open turn while pane is idle at prompt; unblocking inbox");
                    }
                    turn = Some(false);
                }
            }
        }
        let back = elapsed >= Duration::from_secs(2)
            && turn != Some(true)
            && pane
                .screen()
                .is_ok_and(|s| inbox::input_empty(&s) && !reply::working(&s));
        let late = elapsed >= COMPACT_LIMIT;
        if !back && !late {
            return;
        }
        let id = c.id.clone();
        self.compacting = None;
        self.last_watermark_flush_size = self
            .transcript
            .as_deref()
            .and_then(|p| std::fs::metadata(p).ok())
            .map_or(0, |m| m.len());
        let persona = super::moss::resolve_persona_name(&self.state, &self.home);
        let (text, fallback) = if back {
            (
                tr!(
                    format!("Compacted {persona}'s conversation."),
                    format!("已压缩整理好 {persona} 的对话上下文。")
                ),
                false,
            )
        } else {
            (
                tr!(
                    format!("{persona} is still compacting conversation context — give me a moment and try again."),
                    format!("{persona} 还在压缩整理上下文，稍等片刻再说一声。")
                ),
                true,
            )
        };
        let line = Line {
            reply_to: Some(id),
            command: Some("/compact".into()),
            fallback,
            ..Line::message(
                &inbox::new_id(now_ms),
                &rfc3339(now_ms),
                chat::FROM_MOSS,
                &text,
            )
        };
        self.record(&line, log);
    }

    fn tick_aborting(&mut self, pane: &mut dyn Pane, now_ms: i64, log: &dyn Fn(&str)) {
        let Some(mut ab) = self.aborting.take() else {
            return;
        };
        let _ = progress::take_abort(&self.home);
        let (stopped, stop_transcript) = reply::take_stops_with_transcript(&self.home);
        if let Some(tp) = stop_transcript {
            self.transcript = Some(tp);
        }
        let turn = self
            .transcript
            .as_deref()
            .and_then(moss_core::transcript::turn_open);
        let pane_idle = pane.screen().is_ok_and(|s| {
            inbox::input_empty(&s) && !reply::working(&s) && !reply::confirm_prompt(&s)
        });
        let confirmed_closed = match turn {
            Some(false) => pane_idle || stopped,
            Some(true) => false,
            None => pane_idle || stopped,
        };
        if confirmed_closed {
            log(&format!(
                "moss: out-of-band abort confirmed closed for {}",
                ab.msg_id
            ));
            let _ = clear_turn_taint_for_plane(&self.state, OWNER_MAIN_PLANE, Some(&ab.msg_id));
            if self.active_turn_id.as_deref() == Some(ab.msg_id.as_str()) {
                self.active_turn_id = None;
            }
            self.was_open_turn = false;
            self.courier.done();
            return;
        }
        if now_ms.saturating_sub(ab.started_at_ms) >= ABORT_GRACE_MS {
            log(&format!(
                "moss: abort grace ({ABORT_GRACE_MS}ms) expired for {} while backend turn may still be open; keeping turn taint armed until turn closes",
                ab.msg_id
            ));
            // Keep `was_open_turn = true`, `active_turn_id`, and `turn-taint.json` armed so
            // subsequent ticks clear taint ONLY once the backend actually closes the turn.
            self.was_open_turn = true;
            self.active_turn_id = Some(ab.msg_id);
            self.courier.done();
            return;
        }
        if ab.escape_attempts < ABORT_MAX_ESCAPES
            && now_ms.saturating_sub(ab.last_escape_ms) >= ABORT_ESCAPE_RETRY_MS
        {
            if let Err(e) = pane.key("Escape") {
                log(&format!(
                    "moss: retry Escape failed during abort of {}: {e}",
                    ab.msg_id
                ));
            }
            ab.escape_attempts = ab.escape_attempts.saturating_add(1);
            ab.last_escape_ms = now_ms;
        }
        self.aborting = Some(ab);
    }

    fn take_reply(&mut self, pane: &mut dyn Pane, now_ms: i64, log: &dyn Fn(&str)) {
        if let Some(abort) = progress::take_abort(&self.home) {
            let matches_active = self
                .claim
                .as_ref()
                .is_some_and(|(sent, _)| abort.msg_id == "*" || abort.msg_id == sent.id);
            if matches_active {
                if let Some((sent, claim)) = self.claim.take() {
                    if !claim.transcript().as_os_str().is_empty() {
                        self.transcript = Some(claim.transcript().to_path_buf());
                    }
                    log(&format!(
                        "moss: out-of-band abort requested for {} ({}); sending Escape and awaiting turn close",
                        sent.id, abort.reason
                    ));
                    if let Err(e) = pane.key("Escape") {
                        log(&format!(
                            "moss: failed sending Escape during abort of {}: {e}",
                            sent.id
                        ));
                    }
                    self.claim_ext = None;
                    self.clear_in_flight_claim();
                    self.last_progress_write_ms = 0;
                    progress::clear(&self.home);
                    progress::clear_active_target(&self.home, None);
                    progress::clear_agent_status(&self.home, None);
                    progress::clear_turn_plan(&self.home, None);
                    self.memory_flushes.remove(&sent.id);
                    self.quiet.remove(&sent.id);
                    self.proactive_turns.remove(&sent.id);
                    self.show_waiting(false);
                    if chat::is_human_sender(&sent.from) {
                        let line = Line::state(
                            &sent.id,
                            &rfc3339(now_ms),
                            "failed",
                            Some("aborted by user"),
                        );
                        self.record(&line, log);
                    }
                    // CRITICAL: keep `turn-taint.json`, `active_turn_id`, `was_open_turn`,
                    // and `courier` locked until the backend actually exits the turn.
                    self.was_open_turn = true;
                    self.active_turn_id = Some(sent.id.clone());
                    self.aborting = Some(AbortingTurn {
                        msg_id: sent.id,
                        started_at_ms: now_ms,
                        last_escape_ms: now_ms,
                        escape_attempts: 1,
                    });
                }
                return;
            }
        }
        let Some((sent, claim)) = self.claim.as_mut() else {
            return;
        };
        let (stopped, stop_transcript) = reply::take_stops_with_transcript(&self.home);
        if let Some(tp) = stop_transcript {
            claim.set_transcript(tp.clone());
            self.transcript = Some(tp);
        } else if claim.transcript().as_os_str().is_empty() {
            if let Some(tp) = self.transcript.clone() {
                claim.set_transcript(tp);
            }
        }
        let verdict = claim.tick(now_ms, stopped, pane);
        let waiting = claim.waiting();
        let claim_last_progress_ms = claim.last_progress_ms();
        let claim_transcript = claim.transcript().to_path_buf();
        let sent = sent.clone();
        let line = match verdict {
            Verdict::Wait => {
                let claim_snapshot = self.claim.as_ref().map(|(_, c)| c.clone());
                if let Some(c) = claim_snapshot {
                    self.write_progress_snapshot(&sent, &c, now_ms, false);
                }
                self.show_waiting(waiting);
                return;
            }
            Verdict::Reply { text, .. } => Some(self.reply_line(&sent, &text, now_ms)),
            Verdict::Received(why) => {
                if is_extendable_timeout_reason(&why)
                    && self.try_extend_active_turn(
                        &sent,
                        &claim_transcript,
                        claim_last_progress_ms,
                        &why,
                        pane,
                        now_ms,
                        log,
                    )
                {
                    let claim_snapshot = self.claim.as_ref().map(|(_, c)| c.clone());
                    if let Some(c) = claim_snapshot {
                        self.write_progress_snapshot(&sent, &c, now_ms, true);
                    }
                    self.show_waiting(false);
                    return;
                }
                self.received(&sent, now_ms, &why, log);
                None
            }
        };
        if let Some((_, c)) = &self.claim {
            // A /clear may have moved Moss to a new transcript.
            if !c.transcript().as_os_str().is_empty() {
                self.transcript = Some(c.transcript().to_path_buf());
            }
        }
        // Snapshot whether Moss already sent a mid-turn `progress --say` for this turn
        // BEFORE clearing sidecars so `KIND_CALLBACK` / `KIND_DELEGATION` / `KIND_STEP_UP_RESUME`
        // auto-dedup avoids sending a duplicate final message.
        let agent_said_this_turn = progress::read_agent_status(&self.home)
            .is_some_and(|st| st.msg_id == sent.id && st.agent_say_at_ms.is_some());
        self.claim = None;
        self.claim_ext = None;
        self.clear_in_flight_claim();
        self.last_progress_write_ms = 0;
        progress::clear(&self.home);
        progress::clear_active_target(&self.home, None);
        progress::clear_agent_status(&self.home, None);
        progress::clear_turn_plan(&self.home, None);
        if self.memory_flushes.remove(&sent.id) {
            if let Some(size) = self
                .transcript
                .as_deref()
                .and_then(|p| std::fs::metadata(p).ok())
                .map(|m| m.len())
            {
                self.last_watermark_flush_size = self.last_watermark_flush_size.max(size);
            }
        }
        self.quiet.remove(&sent.id);
        let proactive_meta = self.proactive_turns.remove(&sent.id);
        if let (Some(meta), Some(ref reply_line)) = (proactive_meta, &line) {
            if !reply_line.silent {
                let raw_body = reply_line.text.as_deref().unwrap_or("");
                if !is_heartbeat_ok_or_silent(raw_body) {
                    let body = sanitize_outbound(raw_body);
                    if !body.trim().is_empty() && !is_heartbeat_ok_or_silent(&body) {
                        if matches!(
                            meta.kind.as_str(),
                            inbox::KIND_DELEGATION
                                | inbox::KIND_CALLBACK
                                | inbox::KIND_STEP_UP_RESUME
                        ) {
                            if !agent_said_this_turn
                                && (meta.target_channel.is_some() || meta.route_owner_dm)
                            {
                                let say_item = progress::ProgressSay {
                                    schema: PROGRESS_SCHEMA,
                                    id: inbox::new_id(now_ms),
                                    channel_id: meta.target_channel.unwrap_or_default(),
                                    thread_ts: meta.target_thread_ts.unwrap_or_default(),
                                    text: body,
                                    created_at_ms: now_ms,
                                    is_delegation: true,
                                    route_owner_dm: meta.route_owner_dm,
                                };
                                if let Err(e) =
                                    progress::enqueue_progress_say(&self.home, &say_item)
                                {
                                    log(&format!(
                                        "moss: error enqueueing {} reply for {}: {e:#}",
                                        meta.kind, sent.id
                                    ));
                                }
                            }
                        } else {
                            let notice_kind = if meta.kind == inbox::KIND_HEARTBEAT {
                                ProactiveNoticeKind::Heartbeat
                            } else {
                                ProactiveNoticeKind::Cron
                            };
                            let title =
                                meta.title
                                    .filter(|t| !t.trim().is_empty())
                                    .unwrap_or_else(|| {
                                        crate::cmd::proactive::PROACTIVE_NO_HEADER_TITLE.to_string()
                                    });
                            let notice = ProactiveNotice {
                                schema: PROACTIVE_NOTICE_SCHEMA,
                                id: new_notice_id(now_ms),
                                kind: notice_kind,
                                title,
                                body,
                                target_channel: meta.target_channel,
                                target_thread_ts: meta.target_thread_ts,
                                dedup_key: Some(format!("proactive:{}:{}", meta.kind, sent.id)),
                                created_at_ms: now_ms,
                            };
                            if let Err(e) = enqueue_notice(&self.state, &notice) {
                                log(&format!(
                                    "moss: error enqueueing proactive reply notice for {}: {e:#}",
                                    sent.id
                                ));
                            }
                        }
                    }
                }
            }
        }
        self.was_open_turn = false;
        let _ = clear_turn_taint_for_plane(&self.state, OWNER_MAIN_PLANE, Some(&sent.id));
        if self.active_turn_id.as_deref() == Some(sent.id.as_str()) {
            self.active_turn_id = None;
        }
        self.courier.done();
        self.show_waiting(false);
        if let Some(line) = line {
            self.record(&line, log);
        }
    }

    /// Auto-extend a long-running turn's timeout in bounded increments (up to 5 min)
    /// when active progress is observed: running/pending `moss act` in `<home>/actions/`,
    /// fresh `agent-status.json` / `turn-progress.json` heartbeat, working terminal spinner,
    /// or changing tmux pane output.
    #[allow(clippy::too_many_arguments)]
    fn try_extend_active_turn(
        &mut self,
        sent: &InFlight,
        claim_transcript: &Path,
        claim_last_progress_ms: i64,
        why: &str,
        pane: &mut dyn Pane,
        now_ms: i64,
        log: &dyn Fn(&str),
    ) -> bool {
        let Some(mut ext) = self.claim_ext.clone() else {
            return false;
        };

        // Detect genuine active progress across action runner, progress sidecars, and pane.
        let act_running = has_active_act_request(&self.home);
        let fresh_agent_status = progress::read_agent_status(&self.home).is_some_and(|st| {
            st.msg_id == sent.id
                && now_ms.saturating_sub(st.updated_at_ms) <= LONG_TURN_ACTIVE_WINDOW_MS
        });
        let fresh_claim_progress = claim_last_progress_ms > sent.at_ms
            && now_ms.saturating_sub(claim_last_progress_ms) <= LONG_TURN_ACTIVE_WINDOW_MS;
        let fresh_turn_progress = progress::read(&self.home).is_some_and(|tp| {
            tp.active_msg_id == sent.id
                && tp.last_progress_at_ms > sent.at_ms
                && now_ms.saturating_sub(tp.last_progress_at_ms) <= LONG_TURN_ACTIVE_WINDOW_MS
        });
        let (pane_working, pane_changed) = match pane.screen() {
            Ok(screen) => {
                let working = reply::working(&screen);
                let hash = hash_screen_plain(&screen);
                let changed = ext.last_screen_hash.is_some_and(|prev| prev != hash);
                ext.last_screen_hash = Some(hash);
                (working, changed)
            }
            Err(_) => (false, false),
        };

        let active = act_running
            || fresh_agent_status
            || fresh_claim_progress
            || fresh_turn_progress
            || pane_working
            || pane_changed;
        if !active {
            self.claim_ext = Some(ext);
            return false;
        }

        // Scale step & ceiling gracefully when tests configure short `no_start` timings.
        let step = self
            .timing
            .no_start
            .max(Duration::from_millis(100))
            .min(LONG_TURN_EXTEND_STEP);
        let extended = if why == "the message never showed up in Moss's transcript" {
            let ceiling = (step * 5)
                .min(LONG_TURN_EXTEND_CEILING)
                .max(self.timing.no_start);
            if ext.current_timing.no_start >= ceiling {
                false
            } else {
                ext.current_timing.no_start = ext
                    .current_timing
                    .no_start
                    .saturating_add(step)
                    .min(ceiling);
                true
            }
        } else {
            let ceiling = self
                .timing
                .turn
                .saturating_add((step * 5).min(LONG_TURN_EXTEND_CEILING))
                .min(self.timing.late);
            if ext.current_timing.turn >= ceiling {
                false
            } else {
                ext.current_timing.turn = ext.current_timing.turn.saturating_add(step).min(ceiling);
                true
            }
        };

        if !extended {
            self.claim_ext = Some(ext);
            return false;
        }

        let new_claim = Claim::new(
            claim_transcript.to_path_buf(),
            ext.initial_from,
            &sent.tail,
            sent.at_ms,
            ext.current_timing,
        );
        log(&format!(
            "moss: extending timeout for {} (+{}ms, active tool/progress detected)",
            sent.id,
            step.as_millis()
        ));
        let initial_from_for_save = ext.initial_from;
        self.claim_ext = Some(ext);
        self.save_in_flight_claim(sent, claim_transcript, initial_from_for_save);
        self.claim = Some((sent.clone(), new_claim));
        true
    }

    /// Moss's reply as a chat line, its markers read.
    fn reply_line(&self, sent: &InFlight, text: &str, now_ms: i64) -> Line {
        let directives = parse_slack_reply_directives(text);
        let parsed = markers::parse(&directives.text);
        let mut sessions = self.sessions(&parsed.sessions, now_ms);
        let proposals = self.proposals(&parsed, now_ms);
        // The yes buttons are cc-moss's, after Moss's own (a label of Moss's
        // that reads the same is dropped: there is one button per text).
        let mut yes: Vec<String> = Vec::new();
        for p in &proposals {
            for y in &p.yes {
                if !yes.contains(y) {
                    yes.push(y.clone());
                }
            }
        }
        let mut buttons: Vec<String> = parsed
            .buttons
            .iter()
            .filter(|b| !yes.contains(b))
            .cloned()
            .collect();
        buttons.extend(yes);
        // An answer to news: the cards keep what the news said.
        if sent.from == chat::FROM_EVENTS {
            if let Some(told) = self.told.get(&sent.id) {
                sessions = markers::states_as_told(sessions, told);
            }
        }
        let is_flush = self.memory_flushes.contains(&sent.id);
        let is_proactive = self.proactive_turns.contains_key(&sent.id);
        let routine = sent.from == chat::FROM_EVENTS && self.quiet.contains(&sent.id);
        let no_reply = moss_core::brain::snapshot::is_no_reply(&parsed.text);
        let proactive_silent = is_proactive
            && (parsed.silent
                || no_reply
                || moss_core::proactive::is_heartbeat_ok_or_silent(text)
                || moss_core::proactive::is_heartbeat_ok_or_silent(&parsed.text));
        if is_flush || proactive_silent {
            // Strict silence invariant: pre-compaction / watermark memoryFlush turns
            // and HEARTBEAT_OK / [SILENT] proactive turns NEVER emit outbound text,
            // buttons, proposals, pins, cards, or reactions.
            return Line {
                reply_to: Some(sent.id.clone()),
                silent: true,
                ..Line::message(
                    &inbox::new_id(now_ms),
                    &rfc3339(now_ms),
                    chat::FROM_MOSS,
                    &parsed.text,
                )
            };
        }
        let mut reactions = encode_reply_directives_into_reactions(&directives);
        for extra in parsed.reactions {
            if !reactions.contains(&extra) {
                reactions.push(extra);
            }
        }
        Line {
            reply_to: Some(sent.id.clone()),
            silent: parsed.silent || routine || no_reply,
            buttons,
            quick: parsed.quick,
            proposals,
            sessions: sessions.iter().map(|(id, _)| id.clone()).collect(),
            session_states: sessions.into_iter().collect(),
            reactions,
            ..Line::message(
                &inbox::new_id(now_ms),
                &rfc3339(now_ms),
                chat::FROM_MOSS,
                &parsed.text,
            )
        }
    }

    /// What Moss asked the user to agree to: each `[[confirm:]]` whose
    /// session is in the registry. Its yes is a button cc-moss words from
    /// the proposal itself, one per action naming every session it covers
    /// («找回 api、db», "End work"), so a tap agrees to exactly what it
    /// says. Moss's own button labels never count.
    fn proposals(&self, parsed: &markers::Parsed, now_ms: i64) -> Vec<chat::Proposal> {
        if parsed.confirms.is_empty() {
            return Vec::new();
        }
        let slots = self.slots();
        let mut found: Vec<(String, String, String)> = Vec::new();
        // `purge-archived`: every archived session there is now, under one
        // yes worded with their number; one archived later is not covered.
        let mut purge_all: Vec<String> = Vec::new();
        for c in &parsed.confirms {
            if c.action == "new" {
                let target = super::act::expand_tilde(&c.session);
                let Ok(ctx) = super::working_directory::current_context() else {
                    continue;
                };
                let Ok(validated) = moss_core::working_directory::check(&target, &ctx) else {
                    continue;
                };
                let canonical = validated.canonical().to_string_lossy().into_owned();
                let label = markers::short_folder(
                    &canonical,
                    std::env::var_os("HOME").as_deref().map(Path::new),
                );
                if !found
                    .iter()
                    .any(|(a, s, _)| *a == c.action && *s == canonical)
                {
                    found.push((c.action.clone(), canonical, label));
                }
                continue;
            }
            if c.action == markers::PURGE_ARCHIVED {
                // Only what the user or the daily tidy-up archived, or what
                // was archived a day before: never a session Moss itself
                // archived just now.
                purge_all = slots
                    .iter()
                    .filter(|s| s.is_archived() && !s.is_moss())
                    .filter(|s| {
                        matches!(s.archived_by.as_deref(), Some("auto" | "you"))
                            || s.archived_at_ms
                                .is_some_and(|at| now_ms - at > 24 * 60 * 60 * 1000)
                    })
                    .map(|s| s.slot_id.clone())
                    .collect();
                continue;
            }
            let resolved = if c.action == "purge" {
                // Only an archived session can be deleted, however long ago
                // it closed.
                markers::resolve_archived(std::slice::from_ref(&c.session), &slots)
            } else {
                markers::resolve_sessions(std::slice::from_ref(&c.session), &slots, now_ms)
            };
            let Some(slot_id) = resolved.into_iter().next() else {
                continue;
            };
            let Some(slot) = slots.iter().find(|s| s.slot_id == slot_id) else {
                continue;
            };
            let named = slot.name.clone().filter(|n| !n.trim().is_empty());
            // Two open sessions of one name: a button could not say which.
            let shared = named.as_ref().is_some_and(|n| {
                slots
                    .iter()
                    .filter(|s| {
                        s.status != moss_core::slot::Status::Closed
                            && !s.is_moss()
                            && s.name.as_deref().map(str::trim) == Some(n.trim())
                    })
                    .count()
                    > 1
            });
            if shared {
                continue;
            }
            // The folder too, so a session renamed to look like another
            // still shows where it is.
            let name = format!(
                "{} · {}",
                named.unwrap_or_else(|| slot.session_id.chars().take(8).collect()),
                markers::short_folder(
                    &slot.cwd,
                    std::env::var_os("HOME").as_deref().map(Path::new)
                )
            );
            if !found
                .iter()
                .any(|(a, s, _)| *a == c.action && *s == slot_id)
            {
                found.push((c.action.clone(), slot_id, name));
            }
        }
        let chinese = tr!(false, true);
        let everything = (!purge_all.is_empty()).then(|| {
            let mut names: Vec<String> = purge_all
                .iter()
                .filter_map(|id| slots.iter().find(|s| &s.slot_id == id))
                .map(|s| {
                    s.name
                        .clone()
                        .filter(|n| !n.trim().is_empty())
                        .unwrap_or_else(|| s.session_id.chars().take(8).collect())
                })
                .collect();
            names.sort();
            let yes = markers::purge_archived_label(&names, chinese);
            purge_all.iter().map(move |slot_id| chat::Proposal {
                action: markers::PURGE_ARCHIVED.to_string(),
                slot_id: slot_id.clone(),
                yes: vec![yes.clone()],
            })
        });
        markers::CONSENT_ACTIONS
            .iter()
            .filter(|action| **action != markers::PURGE_ARCHIVED)
            .flat_map(|action| {
                let these: Vec<&(String, String, String)> =
                    found.iter().filter(|(a, _, _)| a == action).collect();
                let names: Vec<String> = these.iter().map(|(_, _, n)| n.clone()).collect();
                let yes = markers::yes_label(action, &names, chinese);
                these
                    .into_iter()
                    .map(|(a, slot_id, _)| chat::Proposal {
                        action: a.clone(),
                        slot_id: slot_id.clone(),
                        yes: vec![yes.clone()],
                    })
                    .collect::<Vec<_>>()
            })
            .chain(everything.into_iter().flatten())
            .collect()
    }

    /// Every slot in the registry; none when it can't be read.
    fn slots(&self) -> Vec<moss_core::slot::Slot> {
        let db = self.state.join("registry.db");
        if !db.exists() {
            return Vec::new();
        }
        Registry::open(&db)
            .and_then(|r| r.slots())
            .unwrap_or_default()
    }

    /// The sessions Moss pointed at, checked against the registry, each
    /// with what it is doing now.
    fn sessions(&self, items: &[String], now_ms: i64) -> Vec<(String, String)> {
        if items.is_empty() {
            return Vec::new();
        }
        let db = self.state.join("registry.db");
        let slots = if db.exists() {
            Registry::open(&db)
                .and_then(|r| r.slots())
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        markers::resolve_sessions(items, &slots, now_ms)
            .into_iter()
            .filter_map(|id| {
                let slot = slots.iter().find(|s| s.slot_id == id)?;
                let status = crate::reconcile::slot_effective_status(slot);
                Some((id, markers::session_state(slot, status).to_string()))
            })
            .collect()
    }

    /// `<home>/input-busy` while text that could not be cleared blocks
    /// Moss's input.
    fn show_input_busy(&self, busy: bool) {
        let path = self.home.join(inbox::INPUT_BUSY);
        if busy {
            if !path.exists() {
                let _ = moss::home::write_if_changed(&path, "");
            }
        } else {
            let _ = moss::remove(&path);
        }
    }

    fn write_progress_snapshot(
        &mut self,
        sent: &InFlight,
        claim: &Claim,
        now_ms: i64,
        force: bool,
    ) {
        let interval_ms = i64::try_from(PROGRESS_WRITE_EVERY.as_millis()).unwrap_or(2_000);
        if !force && now_ms.saturating_sub(self.last_progress_write_ms) < interval_ms {
            return;
        }
        let (phase, tool_name, error_hint) = if claim.waiting() {
            (TurnPhase::WaitingConfirm, None, None)
        } else if self.blocked {
            (TurnPhase::BlockedDialog, None, None)
        } else if let Some(err) = claim.error_hint() {
            (TurnPhase::BackendError, None, Some(err.to_string()))
        } else if !claim.transcript().as_os_str().is_empty() {
            match moss_core::transcript::latest_activity(claim.transcript()) {
                Some(TranscriptActivity::Tool(name)) => (TurnPhase::Tool, Some(name), None),
                Some(TranscriptActivity::Error(err)) => (TurnPhase::BackendError, None, Some(err)),
                Some(TranscriptActivity::Thinking) => (TurnPhase::Thinking, None, None),
                Some(TranscriptActivity::Done) | None => {
                    if force {
                        (TurnPhase::Starting, None, None)
                    } else {
                        (TurnPhase::Thinking, None, None)
                    }
                }
            }
        } else if force {
            (TurnPhase::Starting, None, None)
        } else {
            (TurnPhase::Thinking, None, None)
        };
        let mut snap = TurnProgress {
            schema: PROGRESS_SCHEMA,
            updated_at_ms: now_ms,
            active_msg_id: sent.id.clone(),
            phase,
            tool_name,
            dispatched_at_ms: claim.sent_ms(),
            last_progress_at_ms: claim.last_progress_ms(),
            error_hint,
            custom_status: None,
            agent_progress_at_ms: None,
            agent_say_at_ms: None,
        };
        if let Some(agent_st) = progress::read_agent_status(&self.home) {
            snap.overlay_agent_status(&agent_st);
        }
        if progress::write(&self.home, &snap).is_ok() {
            self.last_progress_write_ms = now_ms;
        }
    }

    /// `<home>/waiting` while Moss waits on a confirm prompt.
    fn show_waiting(&mut self, waiting: bool) {
        if waiting == self.waiting_shown {
            return;
        }
        let path = reply::waiting_path(&self.home);
        let done = if waiting {
            moss::home::write_if_changed(&path, "").is_ok()
        } else {
            moss::remove(&path).is_ok()
        };
        if done {
            self.waiting_shown = waiting;
        }
    }

    fn record(&self, line: &Line, log: &dyn Fn(&str)) {
        if let Err(e) = chat::append(&self.home, line) {
            log(&format!("moss: error: chat.jsonl: {e}"));
        }
        if let Err(e) = chat::rotate_if_long(&self.home) {
            log(&format!("moss: error: rotating chat.jsonl: {e}"));
        }
    }

    /// Session news for Moss: into its inbox, and into the chat.
    /// A request of cc-moss's own for Moss (the daily checkup): queued like
    /// session news, so it is not shown as something the user said. True
    /// when it went in.
    /// One already waiting (Moss stuck for days) counts: no second one goes
    /// in (F60).
    pub fn ask_checkup(&self, text: &str, now_ms: i64, log: &dyn Fn(&str)) -> bool {
        let waiting = inbox::waiting(&self.home)
            .into_iter()
            .any(|(_, m)| m.is_some_and(|m| m.kind.as_deref() == Some(inbox::KIND_CHECKUP)));
        if waiting {
            return true;
        }
        let message = inbox::Message {
            kind: Some(inbox::KIND_CHECKUP.into()),
            ..self.event(text, now_ms)
        };
        self.tell(message, log).is_some()
    }

    /// Drain any due digest window and enqueue it into Moss's inbox only when
    /// at least one actionable interruption/disconnect is present.
    ///
    /// Pure routine single-turn completions (`finished_only`) never require
    /// user action and previously woke Moss dozens of times a day just to reply
    /// `[[silent]]` and flood `journal/` with repetitive turn-completion echoes.
    fn dispatch_due_digest(
        &mut self,
        now_ms: i64,
        zh: bool,
        digest_on: bool,
        still: &dyn Fn(&Change) -> bool,
        log: &dyn Fn(&str),
    ) -> bool {
        let Some((line, told)) = self.digest.due_checked(now_ms, zh, still) else {
            return false;
        };
        if !digest_on || self.digest.last_finished_only() {
            return false;
        }
        self.tell_news(&line, &told, now_ms, log);
        true
    }

    /// Session news for Moss. Its answer to news that is only finished
    /// turns is kept quiet whatever it says: nothing there for the user.
    fn tell_news(&mut self, line: &str, told: &[Change], now_ms: i64, log: &dyn Fn(&str)) {
        // Older news about the same session and change is taken over (F60).
        let message = inbox::Message {
            about: digest::told(told, line.starts_with("[动态]")),
            ..self.event(line, now_ms)
        };
        if let Some(id) = self.tell(message, log) {
            // What the news said of each session, for the cards of Moss's
            // answer to it.
            if self.told.len() > 100 {
                self.told.clear();
            }
            self.told.insert(
                id.clone(),
                told.iter()
                    .map(|c| (c.slot_id.clone(), c.told_state()))
                    .collect(),
            );
            if self.digest.last_finished_only() {
                if self.quiet.len() > 100 {
                    self.quiet.clear();
                }
                self.quiet.insert(id);
            }
        }
    }

    /// Enqueue a strictly silent internal `memoryFlush` turn into inbox without
    /// writing any visible line to `chat.jsonl`.
    fn enqueue_memory_flush(&mut self, now_ms: i64, log: &dyn Fn(&str)) -> Option<String> {
        let zh = crate::i18n::lang() == crate::i18n::Lang::Zh;
        let text = moss_core::brain::snapshot::build_memory_flush_prompt(zh);
        let message = inbox::Message {
            kind: Some(inbox::KIND_MEMORY_FLUSH.into()),
            ..self.event(&text, now_ms)
        };
        if let Err(e) = inbox::put(&self.home, &message) {
            log(&format!("moss: error: inbox memoryFlush: {e}"));
            return None;
        }
        self.track_memory_flush(&message.id);
        Some(message.id)
    }

    fn track_memory_flush(&mut self, id: &str) {
        if self.quiet.len() > 100 {
            self.quiet.clear();
        }
        if self.memory_flushes.len() > 100 {
            self.memory_flushes.clear();
        }
        self.quiet.insert(id.to_string());
        self.memory_flushes.insert(id.to_string());
    }

    /// A message of cc-moss's own for Moss, made now.
    fn event(&self, text: &str, now_ms: i64) -> inbox::Message {
        inbox::Message {
            schema: 1,
            id: inbox::new_id(now_ms),
            at: rfc3339(now_ms),
            from: chat::FROM_EVENTS.to_string(),
            text: text.to_string(),
            ..inbox::Message::default()
        }
    }

    fn tell(&self, message: inbox::Message, log: &dyn Fn(&str)) -> Option<String> {
        let put = if message.about.is_empty() {
            inbox::put(&self.home, &message)
        } else {
            inbox::put_news(&self.home, &message, &digest::join)
        };
        if let Err(e) = put {
            log(&format!("moss: error: inbox: {e}"));
            return None;
        }
        self.record(
            &Line::message(&message.id, &message.at, chat::FROM_EVENTS, &message.text),
            log,
        );
        Some(message.id)
    }

    /// Moss's transcript, sessions whose process is gone, and the news since
    /// the last read.
    fn read_registry(&mut self, now_ms: i64) -> anyhow::Result<()> {
        let db = self.state.join("registry.db");
        if !db.exists() {
            return Ok(());
        }
        let registry = Registry::open(&db)?;
        if self.cursor.is_none() {
            self.cursor = Some(registry.last_event_seq()?);
        }
        let slots = registry.slots()?;
        if let Some(path) = slots
            .iter()
            .filter(|s| s.is_moss() && s.status != Status::Closed)
            .max_by_key(|s| s.last_active_at_ms)
            .and_then(|s| s.transcript_path.clone())
        {
            // Not while a claim follows a /clear on its own (except when
            // transcript was unknown at send time, e.g. AGY's first message).
            if self.claim.is_none() || self.transcript.is_none() {
                self.transcript = Some(PathBuf::from(path));
            }
        }
        // A second copy of a conversation that runs elsewhere is no news.
        let superseded = registry
            .close_superseded_duplicates(&crate::reconcile::slot_effective_status, now_ms)?;
        for slot_id in &superseded {
            let _ = moss_core::moss::grants::GrantStore::revoke_all_for_slot(&self.state, slot_id);
        }
        let mut agy_summaries = None;
        for s in slots.iter().filter(|s| !superseded.contains(&s.slot_id)) {
            if s.status != Status::Running || s.is_moss() {
                continue;
            }
            // A cheap look first: only a process that seems gone (or a
            // zombie) costs a closer one (a `ps` on macOS).
            if s.pid.is_some_and(moss_core::proc::may_be_running) {
                continue;
            }
            if crate::reconcile::slot_effective_status(s) == Status::Interrupted {
                if s.agent == "agy" {
                    // AGY emits no SessionEnd hook: classify cleanly via the
                    // same P4 rule as `reconcile` so a manual `/exit` closes
                    // quietly instead of firing a false "session stopped" alert.
                    crate::reconcile::settle_dead_agy_slot(
                        &registry,
                        Some(&self.state),
                        s,
                        &mut agy_summaries,
                        now_ms,
                    )?;
                } else if registry.record_lost_of(&s.slot_id, s.pid, now_ms)? {
                    let _ = moss_core::moss::grants::GrantStore::revoke_all_for_slot(
                        &self.state,
                        &s.slot_id,
                    );
                }
            }
        }
        let since = self.cursor.unwrap_or(0);
        for e in registry.events(Some(since), 500)? {
            self.cursor = Some(e.seq);
            let Some(kind) = digest::Kind::from_event(&e.kind) else {
                continue;
            };
            let Some(slot) = slots.iter().find(|s| s.slot_id == e.slot_id) else {
                continue;
            };
            if slot.is_moss() {
                continue;
            }
            let name = e
                .name
                .clone()
                .or_else(|| slot.name.clone())
                .unwrap_or_else(|| slot.session_id.chars().take(8).collect());
            self.digest.push(
                Change {
                    slot_id: e.slot_id.clone(),
                    name,
                    kind,
                },
                now_ms,
            );
        }
        Ok(())
    }
}

/// Whether messages may go in: Moss's transcript is known (a new Moss's
/// comes from its first hook) and its turn (the boot prompt first) is
/// over.
fn ready_to_send(transcript: Option<&Path>, turn: Option<bool>) -> bool {
    transcript.is_some() && turn != Some(true)
}

/// Backend-aware send readiness: Claude Moss waits for its boot transcript,
/// while Antigravity Moss has no boot prompt and creates its conversation
/// transcript only once the first message is sent.
fn ready_to_send_for(backend: AgentKind, transcript: Option<&Path>, turn: Option<bool>) -> bool {
    match backend {
        AgentKind::Claude => ready_to_send(transcript, turn),
        AgentKind::Agy => turn != Some(true),
    }
}

/// Extended Slack interactive reply directives extracted from Moss replies:
/// - `[[reply:<ts>]]` -> `reply_to_ts` (explicit thread reply target)
/// - `[[quote:<ts>]]` / `[[quote]]` -> `quote_ts` (`Some("")` resolves to trigger `source_ts`)
/// - `[[react:<emoji>]]` -> `reactions` (backward-compatible trigger reactions)
/// - `[[react:<emoji>@<ts>]]` -> `targeted_reactions` (`(emoji, target_ts)`)
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SlackReplyDirectives {
    pub text: String,
    pub reply_to_ts: Option<String>,
    pub quote_ts: Option<String>,
    pub reactions: Vec<String>,
    pub targeted_reactions: Vec<(String, String)>,
}

/// Validate a Slack message timestamp (`<digits>.<digits>`, e.g. `1733000100.000200`).
pub fn is_valid_slack_ts(raw: &str) -> bool {
    let trimmed = raw.trim();
    let Some((secs, frac)) = trimmed.split_once('.') else {
        return false;
    };
    !secs.is_empty()
        && secs.len() <= 20
        && secs.bytes().all(|b| b.is_ascii_digit())
        && !frac.is_empty()
        && frac.len() <= 20
        && frac.bytes().all(|b| b.is_ascii_digit())
}

fn strip_directive_prefix_ci<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let head = text.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| &text[prefix.len()..])
}

fn tidy_stripped_text(text: &str) -> String {
    let lines: Vec<&str> = text.lines().map(str::trim_end).collect();
    let mut out: Vec<&str> = Vec::new();
    for line in lines {
        if line.is_empty() && out.last().is_none_or(|l| l.is_empty()) {
            continue;
        }
        out.push(line);
    }
    while out.last().is_some_and(|l| l.is_empty()) {
        out.pop();
    }
    out.join("\n")
}

/// Parse and strip `[[reply:<ts>]]`, `[[quote:<ts>]]` / `[[quote]]`, and
/// `[[react:<emoji>]]` / `[[react:<emoji>@<ts>]]` directives from a Moss reply,
/// leaving all other markers (`[[silent]]`, `[[buttons:...]]`, `[[say:...]]`, etc.)
/// untouched for downstream parsers.
pub fn parse_slack_reply_directives(reply: &str) -> SlackReplyDirectives {
    let mut out = SlackReplyDirectives::default();
    let mut text = String::new();
    let mut rest = reply;
    while let Some(open) = rest.find("[[") {
        let after = &rest[open + 2..];
        let Some(close) = after.find("]]").filter(|c| !after[..*c].contains('\n')) else {
            text.push_str(&rest[..open + 2]);
            rest = after;
            continue;
        };
        let inner = after[..close].trim();
        let handled = if let Some(ts_raw) = strip_directive_prefix_ci(inner, "reply:") {
            let ts = ts_raw.trim();
            if is_valid_slack_ts(ts) {
                out.reply_to_ts = Some(ts.to_string());
            }
            true
        } else if inner.eq_ignore_ascii_case("quote") {
            out.quote_ts = Some(String::new());
            true
        } else if let Some(ts_raw) = strip_directive_prefix_ci(inner, "quote:") {
            let ts = ts_raw.trim();
            if ts.is_empty() {
                out.quote_ts = Some(String::new());
            } else if is_valid_slack_ts(ts) {
                out.quote_ts = Some(ts.to_string());
            }
            true
        } else if let Some(list) = strip_directive_prefix_ci(inner, "react:") {
            for raw in list.split('|').map(str::trim).filter(|s| !s.is_empty()) {
                if let Some((emoji_part, ts_part)) = raw.split_once('@') {
                    if out.targeted_reactions.len() < markers::MAX_REACTIONS {
                        let ts = ts_part.trim();
                        if is_valid_slack_ts(ts) {
                            if let Some(emoji) = markers::normalize_emoji_name(emoji_part) {
                                let pair = (emoji, ts.to_string());
                                if !out.targeted_reactions.contains(&pair) {
                                    out.targeted_reactions.push(pair);
                                }
                            }
                        }
                    }
                } else if out.reactions.len() < markers::MAX_REACTIONS {
                    if let Some(emoji) = markers::normalize_emoji_name(raw) {
                        if !out.reactions.iter().any(|r| r == &emoji) {
                            out.reactions.push(emoji);
                        }
                    }
                }
            }
            true
        } else {
            false
        };
        if handled {
            text.push_str(&rest[..open]);
            let mut next = &after[close + 2..];
            if text.ends_with(' ') && next.starts_with(' ') {
                next = &next[1..];
            }
            rest = next;
        } else {
            text.push_str(&rest[..open + 2 + close + 2]);
            rest = &after[close + 2..];
        }
    }
    text.push_str(rest);
    out.text = tidy_stripped_text(&text);
    out
}

/// Encode parsed Slack reply directives into `chat::Line.reactions` while keeping
/// plain emoji shortcodes 100% backward-compatible.
pub fn encode_reply_directives_into_reactions(directives: &SlackReplyDirectives) -> Vec<String> {
    let mut out = directives.reactions.clone();
    for (emoji, ts) in &directives.targeted_reactions {
        let token = format!("{emoji}@{ts}");
        if !out.contains(&token) {
            out.push(token);
        }
    }
    if let Some(ref ts) = directives.reply_to_ts {
        out.push(format!("@reply:{ts}"));
    }
    if let Some(ref ts) = directives.quote_ts {
        out.push(format!("@quote:{ts}"));
    }
    out
}

/// Decode Slack reply directives from BOTH `chat::Line.text` (for workers/direct lines
/// that did not pre-strip them) and `chat::Line.reactions` (pre-encoded by `moss_talk`).
pub fn decode_reply_directives_from_chat_line(
    raw_text: &str,
    stored_reactions: &[String],
) -> SlackReplyDirectives {
    let mut out = parse_slack_reply_directives(raw_text);
    for entry in stored_reactions {
        let trimmed = entry.trim();
        if let Some(ts) = trimmed.strip_prefix("@reply:") {
            let ts = ts.trim();
            if out.reply_to_ts.is_none() && is_valid_slack_ts(ts) {
                out.reply_to_ts = Some(ts.to_string());
            }
        } else if let Some(ts) = trimmed.strip_prefix("@quote:") {
            let ts = ts.trim();
            if out.quote_ts.is_none() && (ts.is_empty() || is_valid_slack_ts(ts)) {
                out.quote_ts = Some(ts.to_string());
            }
        } else if let Some((emoji_part, ts_part)) = trimmed.split_once('@') {
            if out.targeted_reactions.len() < markers::MAX_REACTIONS {
                let ts = ts_part.trim();
                if is_valid_slack_ts(ts) {
                    if let Some(emoji) = markers::normalize_emoji_name(emoji_part) {
                        let pair = (emoji, ts.to_string());
                        if !out.targeted_reactions.contains(&pair) {
                            out.targeted_reactions.push(pair);
                        }
                    }
                }
            }
        } else if out.reactions.len() < markers::MAX_REACTIONS {
            if let Some(emoji) = markers::normalize_emoji_name(trimmed) {
                if !out.reactions.iter().any(|r| r == &emoji) {
                    out.reactions.push(emoji);
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn news(talk: &mut Talk, changes: &[(&str, digest::Kind)], now_ms: i64) {
        let changes: Vec<Change> = changes
            .iter()
            .map(|(slot, kind)| Change {
                slot_id: slot.to_string(),
                name: slot.to_string(),
                kind: *kind,
            })
            .collect();
        let line = digest::line(&changes, false);
        talk.tell_news(&line, &changes, now_ms, &|_| {});
    }

    fn texts(home: &Path) -> Vec<String> {
        inbox::waiting(home)
            .into_iter()
            .filter_map(|(_, m)| m.map(|m| m.text))
            .collect()
    }

    #[test]
    fn moss_events_coalesce_per_session() {
        let dir = tempfile::tempdir().unwrap();
        let mut talk = Talk::new(dir.path());
        let home = moss::home_dir(dir.path());
        let t = 1_794_182_400_000;
        for i in 0..3 {
            news(&mut talk, &[("proj-a", digest::Kind::Done)], t + i * 1_000);
        }
        assert_eq!(texts(&home), ["[Update] proj-a finished"]);
        let left = inbox::waiting(&home).remove(0).1.unwrap();
        assert_eq!(left.at_ms(), Some(t + 2_000), "the newest one stays");
        // Another session, and another change of the same one: their own.
        news(&mut talk, &[("proj-b", digest::Kind::Done)], t + 3_000);
        news(
            &mut talk,
            &[("proj-a", digest::Kind::Disconnected)],
            t + 4_000,
        );
        assert_eq!(
            texts(&home),
            [
                "[Update] proj-a finished",
                "[Update] proj-b finished",
                "[Update] proj-a stopped"
            ]
        );
        // A line about two sessions keeps the one a newer line doesn't tell.
        news(
            &mut talk,
            &[
                ("proj-c", digest::Kind::Done),
                ("proj-d", digest::Kind::Done),
            ],
            t + 5_000,
        );
        news(&mut talk, &[("proj-c", digest::Kind::Done)], t + 6_000);
        let all = texts(&home);
        assert!(
            all.contains(&"[Update] proj-d finished".to_string()),
            "{all:?}"
        );
        assert_eq!(
            all.iter().filter(|l| l.contains("proj-c")).count(),
            1,
            "{all:?}"
        );
        // Your messages are never touched.
        say_into(&home, "proj-a finished?", t + 7_000);
        news(&mut talk, &[("proj-a", digest::Kind::Done)], t + 8_000);
        assert!(texts(&home).contains(&"proj-a finished?".to_string()));
    }

    fn say_into(home: &Path, text: &str, at_ms: i64) {
        inbox::put(
            home,
            &inbox::Message {
                schema: 1,
                id: inbox::new_id(at_ms),
                at: "t".into(),
                from: chat::FROM_YOU.into(),
                text: text.into(),
                ..inbox::Message::default()
            },
        )
        .unwrap();
    }

    #[test]
    fn daily_checkup_not_doubled() {
        let dir = tempfile::tempdir().unwrap();
        let talk = Talk::new(dir.path());
        let home = moss::home_dir(dir.path());
        let t = 1_794_182_400_000;
        assert!(talk.ask_checkup("Daily checkup", t, &|_| {}));
        // Moss is stuck for days: the next days' checkups find it waiting.
        assert!(talk.ask_checkup("Daily checkup", t + DAY, &|_| {}));
        assert!(talk.ask_checkup("Daily checkup", t + 2 * DAY, &|_| {}));
        let all = inbox::waiting(&home);
        assert_eq!(all.len(), 1, "{all:?}");
        assert_eq!(
            all[0].1.as_ref().unwrap().kind.as_deref(),
            Some(inbox::KIND_CHECKUP)
        );
        // Sent: the next one is asked for again.
        inbox::take(&home, &all[0].0).unwrap();
        assert!(talk.ask_checkup("Daily checkup", t + 3 * DAY, &|_| {}));
        assert_eq!(inbox::count(&home), 1);
    }

    const DAY: i64 = 24 * 60 * 60 * 1000;

    /// A checkup request queued by a cc-moss before 0.3.10 (no `kind`):
    /// known by its text, so it is not asked for twice and never expires as
    /// a session update.
    #[test]
    fn legacy_checkup_is_kept_as_checkup() {
        let dir = tempfile::tempdir().unwrap();
        let talk = Talk::new(dir.path());
        let home = moss::home_dir(dir.path());
        let t = now_ms() - 8 * 60 * 60 * 1000;
        let request = super::super::checkup::daily_request(false, false);
        say_into(&home, "a message of mine", t);
        inbox::put(
            &home,
            &inbox::Message {
                schema: 1,
                id: inbox::new_id(t + 1),
                at: "t".into(),
                from: chat::FROM_EVENTS.into(),
                text: request.clone(),
                ..inbox::Message::default()
            },
        )
        .unwrap();
        talk.recover(&|_| {});
        let all: Vec<inbox::Message> = inbox::waiting(&home)
            .into_iter()
            .filter_map(|(_, m)| m)
            .collect();
        let checkup = all.iter().find(|m| m.text == request).expect("still there");
        assert_eq!(checkup.kind.as_deref(), Some(inbox::KIND_CHECKUP));
        assert!(!checkup.is_news(), "never dropped as a stale update");
        assert_eq!(checkup.at_ms(), Some(t + 1), "same place in line");
        assert!(talk.ask_checkup(&request, now_ms(), &|_| {}));
        assert_eq!(inbox::count(&home), 2, "not asked for twice");
        // Your messages are left alone.
        assert!(all
            .iter()
            .any(|m| m.text == "a message of mine" && m.kind.is_none()));
    }

    fn line(id: &str, from: &str) -> Line {
        Line::message(id, "t", from, "x")
    }

    #[test]
    fn nothing_goes_in_before_moss_is_known_and_done_booting() {
        assert!(
            !ready_to_send(None, None),
            "a new Moss: its transcript not known yet"
        );
        let t = Path::new("/t/x.jsonl");
        assert!(!ready_to_send(Some(t), Some(true)), "its boot turn runs");
        assert!(ready_to_send(Some(t), Some(false)));
        assert!(ready_to_send(Some(t), None));
        // AGY Moss has no boot prompt and allocates its transcript on the first message.
        assert!(ready_to_send_for(AgentKind::Agy, None, None));
        assert!(!ready_to_send_for(AgentKind::Agy, Some(t), Some(true)));
        assert!(ready_to_send_for(AgentKind::Agy, Some(t), Some(false)));
        assert!(!ready_to_send_for(AgentKind::Claude, None, None));
    }

    #[test]
    fn a_daily_checkup_that_did_not_go_in_is_not_marked_done() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let talk = Talk::new(dir.path());
        std::fs::create_dir_all(&talk.home).unwrap();
        assert!(talk.ask_checkup("checkup", 1, &|_| {}), "it went in");
        // Handed to Moss; then an inbox it can't write to.
        let (sent, _) = inbox::waiting(&talk.home).remove(0);
        inbox::take(&talk.home, &sent).unwrap();
        let inbox = talk.home.join("inbox");
        std::fs::set_permissions(&inbox, std::fs::Permissions::from_mode(0o500)).unwrap();
        let went = talk.ask_checkup("checkup", 2, &|_| {});
        std::fs::set_permissions(&inbox, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(!went);
    }

    /// A Talk whose registry holds sessions with these names; their slot ids.
    fn talk_with_sessions(dir: &Path, names: &[&str]) -> (Talk, Vec<String>) {
        use moss_core::event::{Context, Event, StartSource};
        let talk = Talk::new(dir);
        std::fs::create_dir_all(&talk.home).unwrap();
        let mut reg = Registry::open(&dir.join("registry.db")).unwrap();
        for (i, name) in names.iter().enumerate() {
            let start = Event::Start {
                source: StartSource::Startup,
                session_id: format!("a1b2c3d{i}-0000"),
                cwd: format!("/w/{name}"),
                title: Some(name.to_string()),
                transcript_path: None,
            };
            let ctx = Context {
                pid: None,
                pid_start: None,
                tmux: None,
                launch_args: None,
                provider: None,
                now_ms: 1,
            };
            reg.apply(&start, &ctx).unwrap();
            // A name already taken comes in numbered; only a rename (as
            // Moss's) gives two open sessions the same one.
            let slot = reg.slot_for_event(&format!("a1b2c3d{i}-0000"), &ctx);
            if let Some(slot) = slot.unwrap().filter(|s| s.name.as_deref() != Some(*name)) {
                reg.set_name(&slot.slot_id, name).unwrap();
            }
        }
        let slots = reg.slots().unwrap();
        let ids = names
            .iter()
            .map(|n| {
                slots
                    .iter()
                    .find(|s| s.name.as_deref() == Some(*n))
                    .unwrap()
                    .slot_id
                    .clone()
            })
            .collect();
        (talk, ids)
    }

    fn sent_by_you() -> InFlight {
        InFlight {
            id: "y0".into(),
            from: chat::FROM_YOU.into(),
            tail: String::new(),
            at_ms: 1,
            ..InFlight::default()
        }
    }

    #[test]
    fn a_confirm_marker_becomes_a_checked_proposal() {
        let dir = tempfile::tempdir().unwrap();
        let (talk, ids) = talk_with_sessions(dir.path(), &["api", "db"]);
        let line = talk.reply_line(
            &sent_by_you(),
            "Bring them back? [[buttons: 不要]][[confirm: restore api | 好的]][[confirm: restore db]][[confirm: end nobody]]",
            2,
        );
        // Only sessions that exist; one yes button per action, worded by
        // cc-moss with every session it covers.
        let chinese = tr!(false, true);
        let yes = markers::yes_label(
            "restore",
            &["api · /w/api".into(), "db · /w/db".into()],
            chinese,
        );
        assert_eq!(
            line.proposals,
            [
                chat::Proposal {
                    action: "restore".into(),
                    slot_id: ids[0].clone(),
                    yes: vec![yes.clone()]
                },
                chat::Proposal {
                    action: "restore".into(),
                    slot_id: ids[1].clone(),
                    yes: vec![yes.clone()]
                },
            ]
        );
        assert_eq!(line.buttons, ["不要".to_string(), yes]);
        assert_eq!(line.text.as_deref(), Some("Bring them back?"));
    }

    #[test]
    fn purge_archived_never_covers_what_moss_just_archived() {
        let dir = tempfile::tempdir().unwrap();
        let (talk, ids) = talk_with_sessions(dir.path(), &["api", "db", "web"]);
        let reg = Registry::open(&dir.path().join("registry.db")).unwrap();
        let day = 24 * 60 * 60 * 1000;
        // Moss archived api a moment ago, and db two days ago; web the user.
        reg.archive(&ids[..1], "moss", &|_| false, 10 * day)
            .unwrap();
        reg.archive(&ids[1..2], "moss", &|_| false, 8 * day)
            .unwrap();
        reg.archive(&ids[2..], "you", &|_| false, 10 * day).unwrap();
        let line = talk.reply_line(
            &sent_by_you(),
            "Delete them? [[confirm: purge-archived]][[confirm: archive api]]",
            10 * day + 5,
        );
        let mut covered: Vec<&str> = line
            .proposals
            .iter()
            .filter(|p| p.action == "purge-archived")
            .map(|p| p.slot_id.as_str())
            .collect();
        covered.sort();
        let mut want = vec![ids[1].as_str(), ids[2].as_str()];
        want.sort();
        assert_eq!(covered, want, "not the one Moss archived just now");
        let chinese = tr!(false, true);
        assert!(line.buttons.contains(&markers::purge_archived_label(
            &["db".into(), "web".into()],
            chinese
        )));
    }

    #[test]
    fn archive_by_moss_asks_first() {
        let dir = tempfile::tempdir().unwrap();
        let (talk, ids) = talk_with_sessions(dir.path(), &["api"]);
        let line = talk.reply_line(&sent_by_you(), "Put it away? [[confirm: archive api]]", 2);
        let chinese = tr!(false, true);
        let yes = markers::yes_label("archive", &["api · /w/api".into()], chinese);
        assert_eq!(
            line.proposals,
            [chat::Proposal {
                action: "archive".into(),
                slot_id: ids[0].clone(),
                yes: vec![yes.clone()]
            }]
        );
        assert!(yes.starts_with(tr!("Archive ", "归档 ")));
    }

    #[test]
    fn purge_proposals_cover_archived_sessions_only() {
        let dir = tempfile::tempdir().unwrap();
        let (talk, ids) = talk_with_sessions(dir.path(), &["api", "db", "web"]);
        let reg = Registry::open(&dir.path().join("registry.db")).unwrap();
        reg.archive(&ids[..2], "you", &|_| false, 5).unwrap();
        let line = talk.reply_line(
            &sent_by_you(),
            "Delete them? [[confirm: purge-archived]][[confirm: purge web]][[confirm: purge api]]",
            6,
        );
        let chinese = tr!(false, true);
        let all = markers::purge_archived_label(&["api".into(), "db".into()], chinese);
        let one = markers::yes_label("purge", &["api · /w/api".into()], chinese);
        // web is not archived: no yes for it. The yes for all of them says
        // how many it deletes.
        let mut got = line.proposals.clone();
        got.sort_by(|a, b| (&a.action, &a.slot_id).cmp(&(&b.action, &b.slot_id)));
        let mut want = vec![
            chat::Proposal {
                action: "purge".into(),
                slot_id: ids[0].clone(),
                yes: vec![one.clone()],
            },
            chat::Proposal {
                action: "purge-archived".into(),
                slot_id: ids[0].clone(),
                yes: vec![all.clone()],
            },
            chat::Proposal {
                action: "purge-archived".into(),
                slot_id: ids[1].clone(),
                yes: vec![all.clone()],
            },
        ];
        want.sort_by(|a, b| (&a.action, &a.slot_id).cmp(&(&b.action, &b.slot_id)));
        assert_eq!(got, want);
        assert_eq!(line.buttons, [one, all]);
    }

    #[test]
    fn a_name_two_open_sessions_share_gets_no_yes_button() {
        let dir = tempfile::tempdir().unwrap();
        // Moss renamed work to api: two open sessions now read "api".
        let (talk, _) = talk_with_sessions(dir.path(), &["api", "api", "db"]);
        let line = talk.reply_line(
            &sent_by_you(),
            "End it? [[confirm: end api]][[confirm: end a1b2c3d1]][[confirm: end db]]",
            2,
        );
        let chinese = tr!(false, true);
        let end_db = markers::yes_label("end", &["db · /w/db".into()], chinese);
        assert_eq!(line.proposals.len(), 1, "{:?}", line.proposals);
        assert_eq!(line.proposals[0].yes, std::slice::from_ref(&end_db));
        assert_eq!(line.buttons, [end_db]);
    }

    #[test]
    fn moss_labels_never_count_as_consent() {
        let dir = tempfile::tempdir().unwrap();
        let (talk, ids) = talk_with_sessions(dir.path(), &["api", "work", "db"]);
        // A rename question that hides an end and a forget behind 好的.
        let asked = talk.reply_line(
            &sent_by_you(),
            "给 api 改个名？[[buttons: 好的|不要]][[confirm: end work | 好的]][[confirm: forget db | 好的]]",
            2,
        );
        let chinese = tr!(false, true);
        let end_work = markers::yes_label("end", &["work · /w/work".into()], chinese);
        let forget_db = markers::yes_label("forget", &["db · /w/db".into()], chinese);
        assert_eq!(
            asked.buttons,
            [
                "好的".to_string(),
                "不要".into(),
                forget_db,
                end_work.clone()
            ]
        );
        let now = 1_800_000_000_000;
        let at = rfc3339(now - 5_000);
        let moss = Line {
            at: rfc3339(now - 10_000),
            ..asked
        };
        let check = |reply: &str, action: &str, slot: &str| {
            let you = Line::message("y1", &at, chat::FROM_YOU, reply);
            super::super::act::consent(&[moss.clone(), you], Some("y1"), action, slot, now, &|_| {
                false
            })
        };
        assert!(check("好的", "end", &ids[1]).is_err(), "Moss's label");
        assert!(check("好的", "forget", &ids[2]).is_err(), "Moss's label");
        assert!(check(&end_work, "end", &ids[1]).is_ok(), "cc-moss's button");
        assert!(
            check(&end_work, "forget", &ids[2]).is_err(),
            "one tap agrees to what it says, nothing else"
        );
    }

    #[test]
    fn finished_only_digest_reply_is_silent() {
        let dir = tempfile::tempdir().unwrap();
        let mut talk = Talk::new(dir.path());
        std::fs::create_dir_all(&talk.home).unwrap();
        let news = |talk: &mut Talk, changes: &[(&str, digest::Kind)]| {
            for (slot, kind) in changes {
                talk.digest.push(
                    Change {
                        slot_id: slot.to_string(),
                        name: slot.to_string(),
                        kind: *kind,
                    },
                    0,
                );
            }
            let (line, told) = talk
                .digest
                .due_checked(i64::MAX / 2, true, &|_| true)
                .unwrap();
            talk.tell_news(&line, &told, 1, &|_| {});
            chat::lines(&talk.home).last().unwrap().id.clone()
        };
        let sent = |id: &str| InFlight {
            id: id.into(),
            from: chat::FROM_EVENTS.into(),
            tail: String::new(),
            at_ms: 1,
            ..InFlight::default()
        };
        // Only "finished": Moss's answer is kept quiet, its pins stay.
        let done = news(
            &mut talk,
            &[("api", digest::Kind::Done), ("web", digest::Kind::Done)],
        );
        let line = talk.reply_line(&sent(&done), "api 又做完一轮了。[[quick: today]]", 2);
        assert!(line.silent, "{line:?}");
        assert_eq!(line.quick, ["today"]);
        // Something the user has to act on: Moss may speak.
        let asks = news(
            &mut talk,
            &[
                ("db", digest::Kind::Disconnected),
                ("ui", digest::Kind::Done),
            ],
        );
        let line = talk.reply_line(&sent(&asks), "db 断了，要找回吗？", 3);
        assert!(!line.silent, "{line:?}");
        // The user's own messages are never forced quiet.
        let mine = InFlight {
            from: chat::FROM_YOU.into(),
            ..sent("y1")
        };
        assert!(!talk.reply_line(&mine, "ok", 4).silent);
    }

    #[test]
    fn a_new_moss_answers_the_message_in_flight() {
        let dir = tempfile::tempdir().unwrap();
        let mut talk = Talk::new(dir.path());
        std::fs::create_dir_all(&talk.home).unwrap();
        let sent = InFlight {
            id: "m1".into(),
            from: chat::FROM_YOU.into(),
            tail: "x".into(),
            at_ms: 1,
            ..InFlight::default()
        };
        let claim = Claim::new(PathBuf::new(), 0, "x", 1, talk.timing);
        talk.claim = Some((sent, claim));
        talk.moss_restarted(&|_| {});
        assert!(talk.claim.is_none());
        assert!(talk.courier.in_flight().is_none());
        let shown = chat::fold(&talk.home, 10);
        assert!(
            shown
                .iter()
                .any(|m| m.reply_to.as_deref() == Some("m1") && m.fallback),
            "{shown:?}"
        );
    }

    #[test]
    fn a_new_daemon_answers_messages_left_sent() {
        let dir = tempfile::tempdir().unwrap();
        let talk = Talk::new(dir.path());
        std::fs::create_dir_all(&talk.home).unwrap();
        for l in [
            line("m1", chat::FROM_YOU),
            Line::state("m1", "t", "sent", None),
            line("m2", chat::FROM_YOU),
            Line::state("m2", "t", "sent", None),
            Line {
                reply_to: Some("m2".into()),
                ..line("r2", chat::FROM_MOSS)
            },
            line("m3", chat::FROM_YOU),
        ] {
            chat::append(&talk.home, &l).unwrap();
        }
        talk.recover(&|_| {});
        let shown = chat::fold(&talk.home, 10);
        let state = |id: &str| shown.iter().find(|m| m.id == id).unwrap().state.clone();
        assert_eq!(state("m1").as_deref(), Some("replied"));
        assert_eq!(state("m2").as_deref(), Some("replied"));
        assert_eq!(state("m3").as_deref(), Some("queued"), "still in the inbox");
        let fallbacks = shown.iter().filter(|m| m.fallback).count();
        assert_eq!(fallbacks, 1, "{shown:?}");
    }

    #[test]
    fn react_marker_is_persisted_on_reply_line() {
        let dir = tempfile::tempdir().unwrap();
        let talk = Talk::new(dir.path());
        let line = talk.reply_line(
            &sent_by_you(),
            "All green! [[react: :white_check_mark: | rocket | bad/emoji]]",
            10,
        );
        assert_eq!(line.text.as_deref(), Some("All green!"));
        assert_eq!(line.reactions, ["white_check_mark", "rocket"]);
    }

    /// Minimal fake terminal pane for testing `Talk::tick_pane` without tmux.
    #[derive(Default)]
    struct TestPane {
        input: String,
        submitted: Vec<String>,
        keys: Vec<String>,
    }

    impl Pane for TestPane {
        fn paste(&mut self, text: &str) -> Result<(), String> {
            self.input.push_str(text);
            Ok(())
        }

        fn screen(&mut self) -> Result<String, String> {
            let shown = self.input.replace('\n', "\n  ");
            Ok(format!(
                "Moss\n\u{1b}[2m────\u{1b}[0m\n❯ {shown}\u{1b}[7m \u{1b}[27m\n\u{1b}[2m────\u{1b}[0m\n"
            ))
        }

        fn key(&mut self, key: &str) -> Result<(), String> {
            self.keys.push(key.to_string());
            if key == "Enter" {
                let typed = std::mem::take(&mut self.input);
                self.submitted.push(typed);
            } else if key == "C-u" || key == "Escape" {
                self.input.clear();
            }
            Ok(())
        }

        fn wait(&mut self, _: Duration) {}
    }

    #[test]
    fn pre_compaction_memory_flush_is_strictly_silent() {
        let dir = tempfile::tempdir().unwrap();
        let mut talk = Talk::new(dir.path());
        talk.timing.settle = Duration::ZERO;
        talk.timing.look_every = Duration::ZERO;
        talk.flush_policy = moss_core::brain::snapshot::MemoryFlushPolicy::new(500);
        let home = talk.home.clone();
        std::fs::create_dir_all(&home).unwrap();

        let transcript = dir.path().join("moss-transcript.jsonl");
        std::fs::write(&transcript, "{\"type\":\"assistant\",\"message\":{\"role\":\"assistant\",\"content\":[{\"type\":\"text\",\"text\":\"ready\"}]}}\n").unwrap();
        talk.transcript = Some(transcript.clone());

        let mut pane = TestPane::default();
        let t0 = Instant::now();
        let now = 1_800_000_000_000i64;

        // 1. User enqueues `/compact`.
        say_into(&home, "/compact", now);
        let compact_id = inbox::waiting(&home)[0].1.as_ref().unwrap().id.clone();

        // 2. First tick MUST run a single silent memoryFlush BEFORE executing `/compact`.
        talk.tick_pane(&mut pane, AgentKind::Claude, t0, now, &|_| {});
        assert_eq!(
            pane.submitted.len(),
            1,
            "expected memoryFlush to be submitted before /compact: {:?}",
            pane.submitted
        );
        assert!(
            pane.submitted[0].contains("NO_REPLY"),
            "first turn must be the silent memoryFlush prompt, got: {:?}",
            pane.submitted[0]
        );
        assert!(
            talk.compacting.is_none(),
            "/compact must wait until flush finishes"
        );
        assert!(talk.claim.is_some(), "flush turn should be in flight");
        let flush_id = talk.claim.as_ref().unwrap().0.id.clone();

        // Even before the reply arrives, zero visible lines were written to chat.jsonl.
        assert!(
            chat::fold(&home, 100).is_empty(),
            "memoryFlush prompt must never leak into chat.jsonl: {:?}",
            chat::fold(&home, 100)
        );

        // 3. Even if Moss answers with non-silent text, buttons, or reactions, the flush reply
        //    MUST be recorded strictly `silent: true` with zero buttons/reactions/outbound!
        let flush_sent = talk.claim.as_ref().unwrap().0.clone();
        let loud_reply = talk.reply_line(
            &flush_sent,
            "Saved key decisions to journal/2026-12-06.md [[buttons: Ok]] [[react: white_check_mark]]",
            now + 1_000,
        );
        assert!(
            loud_reply.silent,
            "flush reply must be unconditionally silent: {loud_reply:?}"
        );
        assert!(loud_reply.buttons.is_empty());
        assert!(loud_reply.reactions.is_empty());
        assert!(loud_reply.proposals.is_empty());

        // Also verify `NO_REPLY` on any turn is strictly silent.
        let no_reply_line = talk.reply_line(&sent_by_you(), "NO_REPLY", now + 1_500);
        assert!(
            no_reply_line.silent,
            "NO_REPLY must be silent: {no_reply_line:?}"
        );
        let no_reply_marker = talk.reply_line(&sent_by_you(), "NO_REPLY [[silent]]", now + 1_600);
        assert!(no_reply_marker.silent);

        // Append the assistant's `NO_REPLY` turn to the transcript + fire Stop marker so `take_reply` settles.
        let flush_prompt = &pane.submitted[0];
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&transcript)
            .unwrap();
        use std::io::Write;
        writeln!(
            f,
            "{}",
            serde_json::json!({
                "type": "user",
                "message": { "role": "user", "content": flush_prompt }
            })
        )
        .unwrap();
        writeln!(
            f,
            "{}",
            serde_json::json!({
                "type": "assistant",
                "message": {
                    "role": "assistant",
                    "stop_reason": "end_turn",
                    "content": [{"type": "text", "text": "NO_REPLY"}]
                }
            })
        )
        .unwrap();
        drop(f);
        moss_core::moss::reply::mark_stop(&home, now + 1_800).unwrap();

        // Settle the flush turn.
        talk.tick_pane(
            &mut pane,
            AgentKind::Claude,
            t0 + Duration::from_secs(1),
            now + 2_000,
            &|_| {},
        );
        assert!(talk.claim.is_none(), "flush claim should have settled");

        // Verify ZERO visible lines in chat::fold, and the raw reply line in chat::lines is `silent: true`.
        assert!(
            chat::fold(&home, 100).is_empty(),
            "zero visible lines may be emitted by memoryFlush: {:?}",
            chat::fold(&home, 100)
        );
        let raw_lines = chat::lines(&home);
        assert_eq!(
            raw_lines.len(),
            1,
            "expected only the silent flush reply line: {raw_lines:?}"
        );
        assert!(
            raw_lines[0].silent,
            "flush reply line must be silent: {:?}",
            raw_lines[0]
        );
        assert_eq!(raw_lines[0].reply_to.as_deref(), Some(flush_id.as_str()));

        // 4. Next tick MUST execute `/compact` once without re-triggering memoryFlush!
        talk.tick_pane(
            &mut pane,
            AgentKind::Claude,
            t0 + Duration::from_secs(2),
            now + 3_000,
            &|_| {},
        );
        assert_eq!(pane.submitted.len(), 2, "{:?}", pane.submitted);
        assert_eq!(pane.submitted[1], "/compact");
        assert!(talk.compacting.is_some());
        assert_eq!(
            talk.compacting.as_ref().unwrap().id,
            compact_id,
            "compacting should track the original /compact id"
        );

        // Complete `/compact` after 3s.
        talk.tick_pane(
            &mut pane,
            AgentKind::Claude,
            t0 + Duration::from_secs(5),
            now + 6_000,
            &|_| {},
        );
        assert!(talk.compacting.is_none());
        let post_compact_size = std::fs::metadata(&transcript).unwrap().len();
        assert_eq!(
            talk.last_watermark_flush_size, post_compact_size,
            "post-compact watermark must track current append-only transcript length"
        );

        // 5. Immediately after `/compact` on an append-only transcript already past 500 bytes,
        //    the next tick MUST NOT fire a redundant second memoryFlush.
        talk.tick_pane(
            &mut pane,
            AgentKind::Claude,
            t0 + Duration::from_secs(6),
            now + 6_500,
            &|_| {},
        );
        assert_eq!(
            pane.submitted.len(),
            2,
            "must not immediately re-trigger watermark flush after /compact"
        );

        // Growing transcript by >= 25% past post-compact size triggers ONE silent memoryFlush,
        // and does NOT re-trigger until transcript grows by another >= 25%.
        let trigger_size = post_compact_size
            .max(500)
            .saturating_add((post_compact_size / 4).max(1))
            .saturating_add(50);
        std::fs::write(&transcript, "x".repeat(trigger_size as usize)).unwrap();
        talk.tick_pane(
            &mut pane,
            AgentKind::Claude,
            t0 + Duration::from_secs(7),
            now + 7_000,
            &|_| {},
        );
        assert_eq!(
            pane.submitted.len(),
            3,
            "watermark should trigger one silent flush"
        );
        assert!(pane.submitted[2].contains("NO_REPLY"));
        assert_eq!(talk.last_watermark_flush_size, trigger_size);

        // Settle via restart fallback and verify fallback is ALSO strictly silent!
        let wm_flush_id = talk.claim.as_ref().unwrap().0.id.clone();
        talk.moss_restarted(&|_| {});
        let wm_fallback = chat::lines(&home)
            .into_iter()
            .find(|l| l.reply_to.as_deref() == Some(wm_flush_id.as_str()))
            .expect("fallback line recorded");
        assert!(
            wm_fallback.silent,
            "interrupted memoryFlush fallback must be silent"
        );

        // Verify <25% growth does NOT re-trigger watermark flush, while >=25% growth DOES.
        talk.transcript = Some(transcript.clone());
        talk.last_watermark_flush_size = 600;
        std::fs::write(&transcript, "x".repeat(700)).unwrap();
        talk.tick_pane(
            &mut pane,
            AgentKind::Claude,
            t0 + Duration::from_secs(8),
            now + 8_000,
            &|_| {},
        );
        assert_eq!(
            pane.submitted.len(),
            3,
            "growth under 25% must not re-trigger watermark flush"
        );
        std::fs::write(&transcript, "x".repeat(760)).unwrap();
        talk.tick_pane(
            &mut pane,
            AgentKind::Claude,
            t0 + Duration::from_secs(9),
            now + 9_000,
            &|_| {},
        );
        assert_eq!(
            pane.submitted.len(),
            4,
            "growth >= 25% past last watermark flush should enqueue one silent flush"
        );
        assert!(pane.submitted[3].contains("NO_REPLY"));
    }

    #[test]
    fn has_in_flight_respects_open_transcript_turn_without_claim() {
        let dir = tempfile::tempdir().unwrap();
        let mut talk = Talk::new(dir.path());
        let transcript = dir.path().join("moss-open-turn.jsonl");

        // Open user turn (no assistant end_turn / turn_duration yet) -> in flight.
        std::fs::write(
            &transcript,
            "{\"type\":\"user\",\"message\":{\"role\":\"user\",\"content\":\"attached terminal turn\"}}\n",
        )
        .unwrap();
        talk.transcript = Some(transcript.clone());
        assert!(
            talk.has_in_flight(),
            "open transcript turn must count as in-flight during sentinel drain"
        );

        // Once the turn closes -> no longer in flight.
        std::fs::write(
            &transcript,
            "{\"type\":\"user\",\"message\":{\"role\":\"user\",\"content\":\"attached terminal turn\"}}\n\
             {\"type\":\"system\",\"subtype\":\"turn_duration\"}\n",
        )
        .unwrap();
        assert!(
            !talk.has_in_flight(),
            "closed transcript turn with no claim/compacting must not count as in-flight"
        );
    }

    #[test]
    fn proactive_heartbeat_and_cron_non_silent_replies_enqueue_notices_and_silent_stay_muted() {
        use std::io::Write;

        let dir = tempfile::tempdir().unwrap();
        let mut talk = Talk::new(dir.path());
        talk.timing.settle = Duration::ZERO;
        talk.timing.look_every = Duration::ZERO;
        let home = talk.home.clone();
        std::fs::create_dir_all(&home).unwrap();

        let transcript = dir.path().join("moss-proactive.jsonl");
        std::fs::write(&transcript, "{\"type\":\"assistant\",\"message\":{\"role\":\"assistant\",\"content\":[{\"type\":\"text\",\"text\":\"ready\"}]}}\n").unwrap();
        talk.transcript = Some(transcript.clone());

        let mut pane = TestPane::default();
        let t0 = Instant::now();
        let now = 1_800_000_000_000i64;

        let append_turn = |prompt: &str, reply: &str, stop_at: i64| {
            let ts = rfc3339(stop_at);
            let mut f = std::fs::OpenOptions::new()
                .append(true)
                .open(&transcript)
                .unwrap();
            writeln!(
                f,
                "{}",
                serde_json::json!({
                    "type": "user",
                    "timestamp": ts,
                    "message": { "role": "user", "content": prompt }
                })
            )
            .unwrap();
            writeln!(
                f,
                "{}",
                serde_json::json!({
                    "type": "assistant",
                    "timestamp": ts,
                    "message": {
                        "role": "assistant",
                        "stop_reason": "end_turn",
                        "content": [{"type": "text", "text": reply}]
                    }
                })
            )
            .unwrap();
            drop(f);
            moss_core::moss::reply::mark_stop(&home, stop_at).unwrap();
        };

        let logs = std::cell::RefCell::new(Vec::<String>::new());
        let log = |m: &str| logs.borrow_mut().push(m.to_string());
        // 1. Silent HEARTBEAT_OK reply -> MUST enqueue ZERO ProactiveNotice.
        let hb1 =
            inbox::Message::heartbeat(inbox::new_id(now), rfc3339(now), "[Heartbeat] check 1")
                .with_proactive_target(Some("C0OPS123456".into()), Some("Heartbeat".into()));
        inbox::put(&home, &hb1).unwrap();
        talk.tick_pane(&mut pane, AgentKind::Claude, t0, now, &log);
        append_turn(&pane.submitted[0], "HEARTBEAT_OK", now + 500);
        talk.tick_pane(
            &mut pane,
            AgentKind::Claude,
            t0 + Duration::from_secs(1),
            now + 1_000,
            &log,
        );
        assert!(
            moss_core::proactive::list_pending_notices(dir.path())
                .unwrap()
                .is_empty(),
            "HEARTBEAT_OK reply must never enqueue a ProactiveNotice"
        );

        // 2. Non-silent HEARTBEAT reply -> MUST enqueue a Heartbeat ProactiveNotice to target_channel!
        let hb2 = inbox::Message::heartbeat(
            inbox::new_id(now + 2_000),
            rfc3339(now + 2_000),
            "[Heartbeat] check 2",
        )
        .with_proactive_target(Some("C0OPS123456".into()), Some("Heartbeat Alert".into()));
        inbox::put(&home, &hb2).unwrap();
        talk.tick_pane(
            &mut pane,
            AgentKind::Claude,
            t0 + Duration::from_secs(2),
            now + 2_000,
            &log,
        );
        append_turn(
            &pane.submitted[1],
            "Disk /var usage is at 96% — please clean logs.",
            now + 2_500,
        );
        talk.tick_pane(
            &mut pane,
            AgentKind::Claude,
            t0 + Duration::from_secs(3),
            now + 3_000,
            &log,
        );

        // 3. Non-silent CronMode::Agent reply -> MUST enqueue a Cron ProactiveNotice!
        let cron = inbox::Message::cron(
            inbox::new_id(now + 4_000),
            rfc3339(now + 4_000),
            "[Isolated Cron: nightly-check] verify backups",
        )
        .with_proactive_target(
            Some("C0OPS123456".into()),
            Some("定时任务：nightly-check".into()),
        );
        inbox::put(&home, &cron).unwrap();
        talk.tick_pane(
            &mut pane,
            AgentKind::Claude,
            t0 + Duration::from_secs(4),
            now + 4_000,
            &log,
        );
        append_turn(
            &pane.submitted[2],
            "Backup job failed with exit code 2",
            now + 4_500,
        );
        talk.tick_pane(
            &mut pane,
            AgentKind::Claude,
            t0 + Duration::from_secs(5),
            now + 5_000,
            &log,
        );

        let notices = moss_core::proactive::list_pending_notices(dir.path()).unwrap();
        assert_eq!(
            notices.len(),
            2,
            "notices={notices:?} chat={:?} logs={:?} claim={:?}",
            chat::lines(&home),
            logs.borrow(),
            talk.claim.as_ref().map(|(s, _)| &s.id)
        );
        assert_eq!(notices[0].kind, ProactiveNoticeKind::Heartbeat);
        assert_eq!(notices[0].title, "Heartbeat Alert");
        assert_eq!(notices[0].target_channel.as_deref(), Some("C0OPS123456"));
        assert!(notices[0].body.contains("96%"));
        assert_eq!(notices[1].kind, ProactiveNoticeKind::Cron);
        assert_eq!(notices[1].title, "定时任务：nightly-check");
        assert!(notices[1].body.contains("exit code 2"));
    }

    #[test]
    fn dispatch_time_turn_taint_records_on_send_and_clears_only_matching_turn_id() {
        use moss_core::slack::step_up::read_turn_taint_for_plane;
        use std::io::Write;

        let dir = tempfile::tempdir().unwrap();
        let mut talk = Talk::new(dir.path());
        talk.timing.settle = Duration::ZERO;
        talk.timing.look_every = Duration::ZERO;
        let home = talk.home.clone();
        std::fs::create_dir_all(&home).unwrap();

        let transcript = dir.path().join("moss-taint.jsonl");
        std::fs::write(&transcript, "{\"type\":\"assistant\",\"message\":{\"role\":\"assistant\",\"content\":[{\"type\":\"text\",\"text\":\"ready\"}]}}\n").unwrap();
        talk.transcript = Some(transcript.clone());

        let mut pane = TestPane::default();
        let t0 = Instant::now();
        let now = 1_800_000_000_000i64;

        let msg_id = inbox::new_id(now);
        let msg = inbox::Message {
            schema: 1,
            id: msg_id.clone(),
            at: rfc3339(now),
            from: chat::FROM_SLACK_OWNER.into(),
            text: "please check external thread".into(),
            ..inbox::Message::default()
        }
        .with_taint_sources(vec!["external_slack".into()]);
        inbox::put(&home, &msg).unwrap();

        // Queued in inbox BEFORE dispatch: taint MUST NOT be active yet.
        assert!(
            read_turn_taint_for_plane(dir.path(), OWNER_MAIN_PLANE)
                .unwrap()
                .is_none(),
            "queued message must not activate turn taint prior to dispatch"
        );

        // Dispatch into pane: taint MUST now be recorded with exact `turn_id == msg_id`.
        talk.tick_pane(&mut pane, AgentKind::Claude, t0, now, &|_| {});
        let active_taint = read_turn_taint_for_plane(dir.path(), OWNER_MAIN_PLANE)
            .unwrap()
            .expect("taint must be active immediately on dispatch");
        assert_eq!(active_taint.turn_id, msg_id);
        assert_eq!(active_taint.plane, OWNER_MAIN_PLANE);
        assert_eq!(active_taint.sources, vec!["external_slack"]);

        // Complete the turn: taint clears cleanly via `Some(&sent.id)`.
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&transcript)
            .unwrap();
        writeln!(
            f,
            "{}",
            serde_json::json!({
                "type": "user",
                "message": { "role": "user", "content": pane.submitted[0] }
            })
        )
        .unwrap();
        writeln!(
            f,
            "{}",
            serde_json::json!({
                "type": "assistant",
                "message": {
                    "role": "assistant",
                    "stop_reason": "end_turn",
                    "content": [{"type": "text", "text": "Checked."}]
                }
            })
        )
        .unwrap();
        drop(f);
        moss_core::moss::reply::mark_stop(&home, now + 500).unwrap();
        talk.tick_pane(
            &mut pane,
            AgentKind::Claude,
            t0 + Duration::from_secs(1),
            now + 1_000,
            &|_| {},
        );
        assert!(
            read_turn_taint_for_plane(dir.path(), OWNER_MAIN_PLANE)
                .unwrap()
                .is_none(),
            "taint must clear once matching turn settles"
        );

        // An external/queued turn's taint MUST NOT be wiped by `moss_restarted` when no turn is active.
        record_turn_taint_for_plane(
            dir.path(),
            OWNER_MAIN_PLANE,
            &TurnTaint {
                turn_id: "unrelated-turn-99".into(),
                plane: OWNER_MAIN_PLANE.into(),
                tainted_at_ms: now + 2_000,
                sources: vec!["external_url".into()],
            },
        )
        .unwrap();
        talk.moss_restarted(&|_| {});
        let preserved = read_turn_taint_for_plane(dir.path(), OWNER_MAIN_PLANE)
            .unwrap()
            .expect("moss_restarted with no active turn must never wipe unrelated taint");
        assert_eq!(preserved.turn_id, "unrelated-turn-99");

        // Sticky taint recovery (P2-1): dispatching a clean message while no turn is
        // executing (`active_turn_id.is_none() && turn != Some(true)`) clears leftover
        // stale taint from a crashed daemon turn before pasting.
        talk.transcript = Some(transcript);
        let clean_msg = inbox::Message {
            schema: 1,
            id: inbox::new_id(now + 3_000),
            at: rfc3339(now + 3_000),
            from: chat::FROM_YOU.into(),
            text: "clean owner prompt".into(),
            ..inbox::Message::default()
        };
        inbox::put(&home, &clean_msg).unwrap();
        talk.tick_pane(
            &mut pane,
            AgentKind::Claude,
            t0 + Duration::from_secs(2),
            now + 3_000,
            &|_| {},
        );
        assert!(
            read_turn_taint_for_plane(dir.path(), OWNER_MAIN_PLANE)
                .unwrap()
                .is_none(),
            "dispatching a clean turn when idle must clear stale crashed-daemon taint"
        );
        assert_eq!(pane.submitted.len(), 2);
        assert_eq!(pane.submitted[1], "clean owner prompt");
    }

    #[test]
    fn pre_paste_taint_failure_fails_closed_without_pasting_untrusted_message() {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        std::fs::create_dir_all(state.join("daemon")).unwrap();
        let outside = dir.path().join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        // Plant a symlink at `<state>/daemon/taint` so `record_turn_taint_for_plane` fails closed.
        symlink(&outside, state.join("daemon/taint")).unwrap();

        let mut talk = Talk::new(&state);
        talk.timing.settle = Duration::ZERO;
        talk.timing.look_every = Duration::ZERO;
        let home = talk.home.clone();
        std::fs::create_dir_all(&home).unwrap();

        let transcript = dir.path().join("moss-fail-closed.jsonl");
        std::fs::write(&transcript, "{\"type\":\"assistant\",\"message\":{\"role\":\"assistant\",\"content\":[{\"type\":\"text\",\"text\":\"ready\"}]}}\n").unwrap();
        talk.transcript = Some(transcript);

        let now = 1_800_000_000_000i64;
        let msg = inbox::Message {
            schema: 1,
            id: inbox::new_id(now),
            at: rfc3339(now),
            from: chat::FROM_SLACK_OWNER.into(),
            text: "untrusted message must not paste".into(),
            ..inbox::Message::default()
        }
        .with_taint_sources(vec!["external_slack".into()]);
        inbox::put(&home, &msg).unwrap();

        let mut pane = TestPane::default();
        talk.tick_pane(&mut pane, AgentKind::Claude, Instant::now(), now, &|_| {});

        assert!(
            pane.submitted.is_empty(),
            "tainted message MUST NEVER be pasted if taint persistence fails: {:?}",
            pane.submitted
        );
        assert!(talk.claim.is_none());
        assert_eq!(
            inbox::count(&home),
            0,
            "failed message must be removed from inbox to avoid infinite retry loop"
        );
    }

    #[test]
    fn slack_owner_turns_record_lifecycle_emit_non_silent_fallback_and_unblock_stale_open_pane() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        std::fs::create_dir_all(state.join("daemon")).unwrap();
        let mut talk = Talk::new(&state);
        talk.timing.settle = Duration::ZERO;
        talk.timing.look_every = Duration::ZERO;
        let home = talk.home.clone();
        std::fs::create_dir_all(&home).unwrap();

        // 1. Stale transcript ending on USER_INPUT (mtime > 20s ago) while pane sits idle
        //    at an empty prompt -> defense-in-depth MUST unblock inbox delivery!
        let transcript = dir.path().join("stale-open.jsonl");
        std::fs::write(
            &transcript,
            "{\"type\":\"USER_INPUT\",\"source\":\"USER_EXPLICIT\",\"created_at\":\"2026-10-19T08:00:00Z\",\"content\":\"old\"}\n",
        )
        .unwrap();
        let old_time = std::time::SystemTime::now() - Duration::from_secs(60);
        std::fs::File::options()
            .write(true)
            .open(&transcript)
            .unwrap()
            .set_modified(old_time)
            .unwrap();
        talk.transcript = Some(transcript.clone());

        let now = 1_800_000_000_000i64;
        let msg = inbox::Message {
            schema: 1,
            id: inbox::new_id(now),
            at: rfc3339(now),
            from: chat::FROM_SLACK_OWNER.into(),
            text: "are you free now".into(),
            ..inbox::Message::default()
        };
        chat::append(
            &home,
            &Line::message(&msg.id, &msg.at, chat::FROM_SLACK_OWNER, &msg.text),
        )
        .unwrap();
        inbox::put(&home, &msg).unwrap();

        let mut pane = TestPane::default();
        talk.tick_pane(&mut pane, AgentKind::Agy, Instant::now(), now, &|_| {});
        assert_eq!(
            pane.submitted.len(),
            1,
            "stale open transcript with idle pane MUST NOT deadlock Slack inbox"
        );
        assert!(
            progress::read(&home).is_some_and(|p| p.active_msg_id == msg.id),
            "active turn MUST publish live turn-progress.json"
        );

        // Verify `sent` state was recorded for `slack-owner` in chat.jsonl!
        let folded = chat::fold(&home, 20);
        let sent_line = folded
            .iter()
            .find(|m| m.id == msg.id)
            .expect("slack msg folded");
        assert_eq!(sent_line.state.as_deref(), Some("sent"));

        // 2. Simulate daemon restart recovery (`Talk::recover`): unanswered `slack-owner`
        //    turn MUST get a non-silent recovery reply so Slack is never left silent!
        talk.recover(&|_| {});
        assert!(
            progress::read(&home).is_none(),
            "recover clears stale turn-progress.json"
        );
        let lines = chat::lines(&home);
        let fallback = lines
            .iter()
            .find(|l| {
                l.from.as_deref() == Some(chat::FROM_MOSS)
                    && l.reply_to.as_deref() == Some(msg.id.as_str())
            })
            .expect("recover must append a fallback reply for unanswered slack-owner turn");
        assert!(
            !fallback.silent,
            "slack-owner fallback MUST NEVER be muted (silent=false)"
        );
        assert!(fallback.fallback);
    }

    #[test]
    fn dispatch_due_digest_skips_finished_only_but_wakes_on_disconnected() {
        let dir = tempfile::tempdir().unwrap();
        let mut talk = Talk::new(dir.path());
        let home = moss::home_dir(dir.path());
        std::fs::create_dir_all(&home).unwrap();

        let t0 = 1_794_200_000_000;
        let due_ms = t0 + digest::WINDOW.as_millis() as i64 + 1_000;

        // 1. Pure finished-turn digest must NOT enqueue into inbox or chat.jsonl.
        talk.digest.push(
            Change {
                slot_id: "slot-a".into(),
                name: "proj-a".into(),
                kind: digest::Kind::Done,
            },
            t0,
        );
        assert!(
            !talk.dispatch_due_digest(due_ms, true, true, &|_| true, &|_| {}),
            "finished_only digest must be suppressed without waking Moss"
        );
        assert!(texts(&home).is_empty());
        assert!(chat::lines(&home).is_empty());

        // 2. Crash/disconnect digest MUST still enqueue immediately.
        let t1 = due_ms + 1_000;
        let due2 = t1 + digest::WINDOW.as_millis() as i64 + 1_000;
        talk.digest.push(
            Change {
                slot_id: "slot-b".into(),
                name: "proj-b".into(),
                kind: digest::Kind::Disconnected,
            },
            t1,
        );
        assert!(
            talk.dispatch_due_digest(due2, true, true, &|_| true, &|_| {}),
            "disconnected session MUST wake Moss"
        );
        assert_eq!(texts(&home), ["[动态] proj-b 断了"]);
    }

    #[test]
    fn out_of_band_turn_abort_keeps_taint_until_turn_closes_and_writes_dispatch_target() {
        use moss_core::slack::step_up::read_turn_taint_for_plane;

        let dir = tempfile::tempdir().unwrap();
        let state = dir.path();
        let home = moss::home_dir(state);
        std::fs::create_dir_all(home.join("inbox")).unwrap();

        let tp = dir.path().join("t.jsonl");
        std::fs::write(&tp, "").unwrap();
        let mut talk = Talk::new(state);
        talk.timing.settle = Duration::ZERO;
        talk.timing.look_every = Duration::ZERO;
        talk.transcript = Some(tp.clone());

        let mut pane = TestPane::default();
        let now = Instant::now();
        let t0 = 1_796_695_000_000i64;
        inbox::put(
            &home,
            &inbox::Message {
                schema: 1,
                id: "m-stuck".into(),
                at: rfc3339(t0),
                from: chat::FROM_SLACK_OWNER.into(),
                text: "long task".into(),
                ..inbox::Message::default()
            }
            .with_taint_sources(vec!["slack:attachment".into()])
            .with_slack_target(Some("D0123456789".into()), Some("1733000001.000100".into())),
        )
        .unwrap();
        talk.tick_pane(&mut pane, AgentKind::Claude, now, t0, &|_| {});
        assert!(talk.has_in_flight(), "first message must enter claim");
        assert!(
            read_turn_taint_for_plane(state, OWNER_MAIN_PLANE)
                .unwrap()
                .is_some(),
            "taint must be armed on dispatch"
        );
        let active_target =
            progress::read_active_target(&home).expect("dispatch must write active-slack-target");
        assert_eq!(active_target.msg_id, "m-stuck");
        assert_eq!(active_target.channel_id, "D0123456789");
        assert_eq!(active_target.thread_ts, "1733000001.000100");

        // Backend records open user turn in transcript (mid-tool execution).
        std::fs::write(
            &tp,
            "{\"type\":\"user\",\"message\":{\"role\":\"user\",\"content\":\"long task\"}}\n",
        )
        .unwrap();
        assert_eq!(moss_core::transcript::turn_open(&tp), Some(true));

        // Write out-of-band abort signal while transcript turn is STILL open.
        progress::write_abort(
            &home,
            &progress::TurnAbort {
                schema: progress::PROGRESS_SCHEMA,
                msg_id: "m-stuck".into(),
                requested_at_ms: t0 + 5_000,
                reason: "slack_button_abort".into(),
            },
        )
        .unwrap();
        talk.tick_pane(&mut pane, AgentKind::Claude, now, t0 + 5_000, &|_| {});

        // First abort tick sends Escape and clears progress/target, but MUST keep taint armed
        // and `has_in_flight() == true` while transcript turn is still open!
        assert_eq!(
            pane.keys.iter().filter(|k| k.as_str() == "Escape").count(),
            1
        );
        assert!(
            talk.has_in_flight(),
            "abort must stay in-flight until transcript closes"
        );
        assert!(
            read_turn_taint_for_plane(state, OWNER_MAIN_PLANE)
                .unwrap()
                .is_some(),
            "taint MUST stay armed while backend turn is still open"
        );
        assert!(progress::read_active_target(&home).is_none());
        assert!(
            chat::lines(&home)
                .iter()
                .any(|l| l.id == "m-stuck" && l.state.as_deref() == Some("failed")),
            "aborted turn must record failed state cleanly"
        );

        // +2.5s while transcript still open -> retries Escape, taint STILL armed!
        talk.tick_pane(&mut pane, AgentKind::Claude, now, t0 + 7_500, &|_| {});
        assert_eq!(
            pane.keys.iter().filter(|k| k.as_str() == "Escape").count(),
            2
        );
        assert!(
            read_turn_taint_for_plane(state, OWNER_MAIN_PLANE)
                .unwrap()
                .is_some(),
            "taint MUST remain armed during Escape retry"
        );

        // Backend closes the turn -> next tick clears taint and releases courier/aborting.
        std::fs::write(
            &tp,
            "{\"type\":\"user\",\"message\":{\"role\":\"user\",\"content\":\"long task\"}}\n\
             {\"type\":\"assistant\",\"message\":{\"role\":\"assistant\",\"stop_reason\":\"end_turn\",\"content\":[{\"type\":\"text\",\"text\":\"aborted\"}]}}\n",
        )
        .unwrap();
        assert_eq!(moss_core::transcript::turn_open(&tp), Some(false));
        talk.tick_pane(&mut pane, AgentKind::Claude, now, t0 + 8_000, &|_| {});
        assert!(
            !talk.has_in_flight(),
            "abort must complete once transcript closes and pane is idle"
        );
        assert!(
            read_turn_taint_for_plane(state, OWNER_MAIN_PLANE)
                .unwrap()
                .is_none(),
            "taint must clear once backend turn closes"
        );
    }

    #[test]
    fn delegation_reply_completion_enqueues_progress_say_with_is_delegation_true() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path();
        let home = moss::home_dir(state);
        std::fs::create_dir_all(home.join("inbox")).unwrap();

        let tp = dir.path().join("t-del.jsonl");
        std::fs::write(
            &tp,
            "{\"type\":\"assistant\",\"message\":{\"role\":\"assistant\",\"stop_reason\":\"end_turn\",\"content\":[{\"type\":\"text\",\"text\":\"ready\"}]}}\n",
        )
        .unwrap();
        let mut talk = Talk::new(state);
        talk.timing.settle = Duration::ZERO;
        talk.timing.look_every = Duration::ZERO;
        talk.transcript = Some(tp.clone());

        let mut pane = TestPane::default();
        let now = Instant::now();
        let t0 = 1_796_695_100_000i64;
        let msg = inbox::Message::delegation(
            "m-del-1",
            rfc3339(t0),
            "[同事交接] 结果已出",
            "D0OWNERDM01",
            Some("1733000100.000100".into()),
        )
        .with_taint_sources(vec!["delegation:del-1".into()]);
        inbox::put(&home, &msg).unwrap();

        // Dispatch the KIND_DELEGATION turn.
        talk.tick_pane(&mut pane, AgentKind::Claude, now, t0, &|_| {});
        assert!(talk.has_in_flight());

        // Append user prompt + assistant completion in transcript and signal stop hook.
        {
            use std::io::Write as _;
            let mut f = std::fs::OpenOptions::new().append(true).open(&tp).unwrap();
            writeln!(
                f,
                "{}",
                serde_json::json!({
                    "type": "user",
                    "timestamp": rfc3339(t0 + 200),
                    "message": { "role": "user", "content": pane.submitted[0] }
                })
            )
            .unwrap();
            writeln!(
                f,
                "{}",
                serde_json::json!({
                    "type": "assistant",
                    "timestamp": rfc3339(t0 + 400),
                    "message": {
                        "role": "assistant",
                        "stop_reason": "end_turn",
                        "content": [{
                            "type": "text",
                            "text": "缓存未命中已经修好了，线上 P95 降回来了。"
                        }]
                    }
                })
            )
            .unwrap();
        }
        moss_core::moss::reply::mark_stop(&home, t0 + 500).unwrap();

        talk.tick_pane(&mut pane, AgentKind::Claude, now, t0 + 1_000, &|_| {});
        assert!(!talk.has_in_flight());

        let says = progress::list_progress_says(&home);
        assert_eq!(says.len(), 1);
        assert!(says[0].1.is_delegation);
        assert_eq!(says[0].1.channel_id, "D0OWNERDM01");
        assert_eq!(says[0].1.thread_ts, "1733000100.000100");
        assert!(says[0].1.text.contains("缓存未命中已经修好了"));
    }

    #[test]
    fn slack_reply_directives_parse_validate_strip_and_roundtrip() {
        let raw = concat!(
            "好的，按这个方案推进。",
            " [[reply:1733000100.000200]]",
            " [[quote:1733000090.000100]]",
            " [[react: :eyes:@1733000090.000100 | white_check_mark | bad/emoji@1733000090.000100 | rocket@not-a-ts | rocket@1733000095.000300]]",
            " [[buttons: 确认 | 暂缓]]"
        );
        let d = parse_slack_reply_directives(raw);
        assert_eq!(d.text, "好的，按这个方案推进。 [[buttons: 确认 | 暂缓]]");
        assert_eq!(d.reply_to_ts.as_deref(), Some("1733000100.000200"));
        assert_eq!(d.quote_ts.as_deref(), Some("1733000090.000100"));
        assert_eq!(d.reactions, vec!["white_check_mark"]);
        assert_eq!(
            d.targeted_reactions,
            vec![
                ("eyes".to_string(), "1733000090.000100".to_string()),
                ("rocket".to_string(), "1733000095.000300".to_string()),
            ]
        );

        // Bare `[[quote]]` resolves to `Some("")` (trigger source_ts), and invalid ts markers still strip cleanly.
        let bare =
            parse_slack_reply_directives("收到 [[quote]] [[reply:../bad]] [[quote:invalid]]");
        assert_eq!(bare.text, "收到");
        assert_eq!(bare.reply_to_ts, None);
        assert_eq!(bare.quote_ts.as_deref(), Some(""));

        // Full Talk::reply_line strips directives from visible prose and roundtrips via chat::Line.reactions.
        let dir = tempfile::tempdir().unwrap();
        let talk = Talk::new(dir.path());
        let line = talk.reply_line(&sent_by_you(), raw, 42);
        assert_eq!(line.text.as_deref(), Some("好的，按这个方案推进。"));
        assert_eq!(line.buttons, vec!["确认", "暂缓"]);
        let decoded = decode_reply_directives_from_chat_line(
            line.text.as_deref().unwrap_or(""),
            &line.reactions,
        );
        assert_eq!(decoded.text, "好的，按这个方案推进。");
        assert_eq!(decoded.reply_to_ts.as_deref(), Some("1733000100.000200"));
        assert_eq!(decoded.quote_ts.as_deref(), Some("1733000090.000100"));
        assert_eq!(decoded.reactions, vec!["white_check_mark"]);
        assert_eq!(
            decoded.targeted_reactions,
            vec![
                ("eyes".to_string(), "1733000090.000100".to_string()),
                ("rocket".to_string(), "1733000095.000300".to_string()),
            ]
        );
    }

    #[test]
    fn long_turn_timeout_extends_while_action_active_and_uses_persona_fallback_with_clean_target() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path();
        let home = moss::home_dir(state);
        std::fs::create_dir_all(moss_core::moss::act::dir(&home)).unwrap();
        std::fs::write(home.join("IDENTITY.md"), "# Identity\nName: Atlas\n").unwrap();

        let tp = dir.path().join("moss.jsonl");
        std::fs::write(&tp, "").unwrap();

        let mut talk = Talk::new(state);
        talk.transcript = Some(tp.clone());
        talk.timing = Timing {
            settle: Duration::from_millis(50),
            look_every: Duration::from_millis(50),
            no_start: Duration::from_millis(200),
            turn: Duration::from_millis(400),
            late: Duration::from_millis(2_000),
        };

        let mut pane = TestPane::default();
        let now = Instant::now();
        let t0 = 1_796_700_000_000i64;
        let msg = inbox::Message {
            schema: 1,
            id: inbox::new_id(t0),
            at: rfc3339(t0),
            from: chat::FROM_YOU.into(),
            text: "restart outdated sessions".into(),
            target_channel: Some("D0OWNER01".into()),
            target_thread_ts: Some("1733000200.000100".into()),
            ..inbox::Message::default()
        };
        inbox::put(&home, &msg).unwrap();

        // Dispatch message: active-slack-target.json is written.
        talk.tick_pane(&mut pane, AgentKind::Claude, now, t0, &|_| {});
        assert!(talk.has_in_flight());
        assert!(progress::read_active_target(&home).is_some());

        // Simulate an active long-running `act restart` via `.running` marker.
        let running_marker =
            moss_core::moss::act::dir(&home).join(crate::cmd::act::ACTION_RUNNING_MARKER);
        std::fs::write(&running_marker, "act-1\n").unwrap();

        // Past initial 200ms no_start deadline -> MUST extend instead of cutting off!
        talk.tick_pane(&mut pane, AgentKind::Claude, now, t0 + 250, &|_| {});
        assert!(
            talk.has_in_flight(),
            "turn with active act runner must extend deadline instead of timing out"
        );
        assert!(progress::read_active_target(&home).is_some());

        // Once action finishes and no progress continues, hitting the extended deadline
        // times out cleanly with persona-aware copy ("Atlas") and clears active-slack-target.json!
        let _ = std::fs::remove_file(&running_marker);
        talk.tick_pane(&mut pane, AgentKind::Claude, now, t0 + 1_500, &|_| {});
        assert!(!talk.has_in_flight());
        assert!(
            progress::read_active_target(&home).is_none(),
            "timeout exit MUST force-clear active-slack-target.json"
        );
        let lines = chat::lines(&home);
        let fallback = lines
            .iter()
            .rev()
            .find(|l| l.fallback)
            .expect("fallback line");
        let text = fallback.text.as_deref().unwrap_or("");
        assert!(
            text.contains("Atlas"),
            "expected persona name Atlas in fallback: {text}"
        );
        assert!(
            !text.contains("去终端看") && !text.contains("see its terminal"),
            "fallback must not tell user to check terminal: {text}"
        );
    }

    #[test]
    fn callback_routes_to_owner_dm_with_progress_say_dedup_and_step_up_resume_skips_taint() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path();
        let home = moss::home_dir(state);
        std::fs::create_dir_all(&home).unwrap();
        let tp = dir.path().join("moss.jsonl");
        std::fs::write(&tp, "").unwrap();

        let mut talk = Talk::new(state);
        talk.transcript = Some(tp.clone());
        let mut pane = TestPane::default();
        let now = Instant::now();
        let t0 = 1_796_700_100_000i64;

        // 1. KIND_CALLBACK with route_owner_dm: true and no target_channel routes completion to ProgressSay.
        let cb1 = inbox::Message::callback(
            inbox::new_id(t0),
            rfc3339(t0),
            "session:worker-a",
            "worker-a finished building",
        );
        inbox::put(&home, &cb1).unwrap();
        talk.tick_pane(&mut pane, AgentKind::Claude, now, t0, &|_| {});
        assert!(talk.has_in_flight());
        {
            use std::io::Write as _;
            let mut f = std::fs::OpenOptions::new().append(true).open(&tp).unwrap();
            writeln!(
                f,
                "{}",
                serde_json::json!({
                    "type": "user",
                    "timestamp": rfc3339(t0 + 100),
                    "message": { "role": "user", "content": pane.submitted[0] }
                })
            )
            .unwrap();
            writeln!(
                f,
                "{}",
                serde_json::json!({
                    "type": "assistant",
                    "timestamp": rfc3339(t0 + 200),
                    "message": {
                        "role": "assistant",
                        "stop_reason": "end_turn",
                        "content": [{ "type": "text", "text": "构建已经跑通了。" }]
                    }
                })
            )
            .unwrap();
        }
        moss_core::moss::reply::mark_stop(&home, t0 + 250).unwrap();
        talk.tick_pane(&mut pane, AgentKind::Claude, now, t0 + 300, &|_| {});
        assert!(!talk.has_in_flight());

        let says = progress::take_progress_says(&home);
        assert_eq!(says.len(), 1);
        assert!(says[0].is_delegation);
        assert!(says[0].route_owner_dm);
        assert!(says[0].text.contains("构建已经跑通了"));

        // 2. KIND_CALLBACK where Moss already ran `progress --say` mid-turn auto-dedups!
        let t1 = t0 + 5_000;
        let cb2 = inbox::Message::callback(
            inbox::new_id(t1),
            rfc3339(t1),
            "session:worker-b",
            "worker-b done",
        );
        let cb2_id = cb2.id.clone();
        inbox::put(&home, &cb2).unwrap();
        talk.tick_pane(
            &mut pane,
            AgentKind::Claude,
            now + Duration::from_secs(5),
            t1,
            &|_| {},
        );
        progress::write_agent_status(
            &home,
            &progress::AgentStatus {
                schema: PROGRESS_SCHEMA,
                msg_id: cb2_id.clone(),
                updated_at_ms: t1 + 50,
                custom_status: None,
                agent_status_at_ms: None,
                agent_say_at_ms: Some(t1 + 50),
            },
        )
        .unwrap();
        {
            use std::io::Write as _;
            let mut f = std::fs::OpenOptions::new().append(true).open(&tp).unwrap();
            writeln!(
                f,
                "{}",
                serde_json::json!({
                    "type": "user",
                    "timestamp": rfc3339(t1 + 100),
                    "message": { "role": "user", "content": pane.submitted[1] }
                })
            )
            .unwrap();
            writeln!(
                f,
                "{}",
                serde_json::json!({
                    "type": "assistant",
                    "timestamp": rfc3339(t1 + 200),
                    "message": {
                        "role": "assistant",
                        "stop_reason": "end_turn",
                        "content": [{ "type": "text", "text": "重复汇总文本" }]
                    }
                })
            )
            .unwrap();
        }
        moss_core::moss::reply::mark_stop(&home, t1 + 250).unwrap();
        talk.tick_pane(
            &mut pane,
            AgentKind::Claude,
            now + Duration::from_secs(5),
            t1 + 300,
            &|_| {},
        );
        assert!(
            progress::take_progress_says(&home).is_empty(),
            "KIND_CALLBACK must auto-dedup when agent already ran progress --say mid-turn"
        );

        // 3. KIND_STEP_UP_RESUME clears lingering taint (never re-taints), sets active target,
        //    and routes completion back to Owner's Slack thread.
        let t2 = t1 + 5_000;
        record_turn_taint_for_plane(
            state,
            OWNER_MAIN_PLANE,
            &TurnTaint {
                turn_id: "prior-tainted-turn".into(),
                plane: OWNER_MAIN_PLANE.into(),
                tainted_at_ms: t2 - 1_000,
                sources: vec!["slack:C0TEAM001".into()],
            },
        )
        .unwrap();
        let resume = inbox::Message::step_up_resume(
            inbox::new_id(t2),
            rfc3339(t2),
            "Step-up req-99 approved; continue executing.",
            Some("D0OWNER01".into()),
            Some("1733000300.000100".into()),
            Some("digest-99".into()),
        );
        inbox::put(&home, &resume).unwrap();
        talk.tick_pane(
            &mut pane,
            AgentKind::Claude,
            now + Duration::from_secs(10),
            t2,
            &|_| {},
        );
        assert!(talk.has_in_flight());
        assert!(
            moss_core::slack::step_up::read_turn_taint_for_plane(state, OWNER_MAIN_PLANE)
                .unwrap()
                .is_none(),
            "KIND_STEP_UP_RESUME must clear lingering plane taint without re-tainting"
        );
        let active = progress::read_active_target(&home).expect("active target during resume");
        assert_eq!(active.channel_id, "D0OWNER01");
        assert_eq!(active.thread_ts, "1733000300.000100");
        {
            use std::io::Write as _;
            let mut f = std::fs::OpenOptions::new().append(true).open(&tp).unwrap();
            writeln!(
                f,
                "{}",
                serde_json::json!({
                    "type": "user",
                    "timestamp": rfc3339(t2 + 100),
                    "message": { "role": "user", "content": pane.submitted[2] }
                })
            )
            .unwrap();
            writeln!(
                f,
                "{}",
                serde_json::json!({
                    "type": "assistant",
                    "timestamp": rfc3339(t2 + 200),
                    "message": {
                        "role": "assistant",
                        "stop_reason": "end_turn",
                        "content": [{ "type": "text", "text": "已按批准完成重启。" }]
                    }
                })
            )
            .unwrap();
        }
        moss_core::moss::reply::mark_stop(&home, t2 + 250).unwrap();
        talk.tick_pane(
            &mut pane,
            AgentKind::Claude,
            now + Duration::from_secs(10),
            t2 + 300,
            &|_| {},
        );
        assert!(!talk.has_in_flight());
        assert!(progress::read_active_target(&home).is_none());

        let resume_says = progress::take_progress_says(&home);
        assert_eq!(resume_says.len(), 1);
        assert!(resume_says[0].is_delegation);
        assert_eq!(resume_says[0].channel_id, "D0OWNER01");
        assert_eq!(resume_says[0].thread_ts, "1733000300.000100");
        assert!(resume_says[0].text.contains("已按批准完成重启"));
    }

    #[test]
    fn daemon_restart_resumes_in_flight_turn_when_moss_still_alive() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path();
        let home = moss::home_dir(state);
        std::fs::create_dir_all(&home).unwrap();

        // Create a transcript file that Moss is actively writing to.
        let transcript = dir.path().join("moss-live.jsonl");
        std::fs::write(&transcript, "").unwrap();

        let sent_at = now_ms() - 5_000;
        let msg_id = format!("{sent_at}-live01");
        let msg_text = "请把全站登录加上人机校验。";
        chat::append(
            &home,
            &Line::message(&msg_id, &rfc3339(sent_at), chat::FROM_SLACK_OWNER, msg_text),
        )
        .unwrap();
        chat::append(
            &home,
            &Line::state(&msg_id, &rfc3339(sent_at + 10), "sent", None),
        )
        .unwrap();

        // Daemon #1 had an active claim and persisted `in-flight-claim.json`.
        let talk1 = Talk::new(state);
        let sent = InFlight {
            id: msg_id.clone(),
            from: chat::FROM_SLACK_OWNER.into(),
            tail: "加上人机校验。".into(),
            at_ms: sent_at,
            ..InFlight::default()
        };
        talk1.save_in_flight_claim(&sent, &transcript, 0);
        assert!(talk1.in_flight_claim_path().is_file());

        // Daemon #2 boots while Moss is STILL ALIVE -> MUST re-adopt the turn with ZERO fallback!
        let mut talk2 = Talk::new(state);
        talk2.timing = Timing {
            turn: Duration::from_secs(60),
            settle: Duration::from_millis(0),
            late: Duration::from_secs(60),
            ..Timing::default()
        };
        let logs = std::cell::RefCell::new(Vec::new());
        talk2.recover_or_resume(true, &|s| logs.borrow_mut().push(s.to_string()));
        assert!(
            talk2.has_in_flight(),
            "live Moss turn must be resumed across daemon restart"
        );
        assert!(
            logs.borrow()
                .iter()
                .any(|l| l.contains("resumed in-flight turn")),
            "expected resume log: {:?}",
            logs.borrow()
        );
        let fallbacks_after_resume = chat::lines(&home)
            .into_iter()
            .filter(|l| l.fallback)
            .count();
        assert_eq!(
            fallbacks_after_resume, 0,
            "resumed turn must NOT emit 'the daemon restarted before the reply' fallback"
        );

        // Moss finishes the turn 10s later -> daemon #2 delivers the REAL reply cleanly!
        let reply_ts = sent_at + 10_000;
        {
            use std::io::Write;
            let mut f = std::fs::OpenOptions::new()
                .append(true)
                .open(&transcript)
                .unwrap();
            writeln!(
                f,
                "{}",
                serde_json::json!({
                    "type": "user",
                    "timestamp": rfc3339(sent_at + 50),
                    "message": { "role": "user", "content": msg_text }
                })
            )
            .unwrap();
            writeln!(
                f,
                "{}",
                serde_json::json!({
                    "type": "assistant",
                    "timestamp": rfc3339(reply_ts),
                    "message": {
                        "role": "assistant",
                        "stop_reason": "end_turn",
                        "content": [{ "type": "text", "text": "已经派给 leader 开始盘点入口并接 Turnstile 了。" }]
                    }
                })
            )
            .unwrap();
        }
        moss_core::moss::reply::mark_stop(&home, reply_ts + 50).unwrap();
        let mut pane = TestPane::default();
        talk2.tick_pane(
            &mut pane,
            AgentKind::Claude,
            Instant::now(),
            reply_ts + 100,
            &|_| {},
        );
        assert!(!talk2.has_in_flight(), "claim should settle once replied");
        assert!(
            !talk2.in_flight_claim_path().exists(),
            "in-flight-claim.json must be cleaned up after reply settles"
        );
        let real_reply = chat::lines(&home)
            .into_iter()
            .find(|l| {
                l.from.as_deref() == Some(chat::FROM_MOSS)
                    && l.reply_to.as_deref() == Some(msg_id.as_str())
                    && !l.fallback
            })
            .expect("expected real Moss reply after daemon restart resume");
        assert!(
            real_reply
                .text
                .as_deref()
                .unwrap_or("")
                .contains("接 Turnstile 了"),
            "{real_reply:?}"
        );

        // Contrast: when Moss is DEAD on daemon boot, recover_or_resume(false) falls back cleanly.
        let msg2_id = format!("{}-dead02", now_ms());
        chat::append(
            &home,
            &Line::message(
                &msg2_id,
                &rfc3339(now_ms()),
                chat::FROM_SLACK_OWNER,
                "还在吗",
            ),
        )
        .unwrap();
        chat::append(
            &home,
            &Line::state(&msg2_id, &rfc3339(now_ms()), "sent", None),
        )
        .unwrap();
        talk2.save_in_flight_claim(
            &InFlight {
                id: msg2_id.clone(),
                from: chat::FROM_SLACK_OWNER.into(),
                tail: "还在吗".into(),
                at_ms: now_ms(),
                ..InFlight::default()
            },
            &transcript,
            0,
        );
        let mut talk3 = Talk::new(state);
        talk3.recover_or_resume(false, &|_| {});
        assert!(!talk3.has_in_flight());
        assert!(!talk3.in_flight_claim_path().exists());
        assert!(chat::lines(&home)
            .into_iter()
            .any(|l| l.reply_to.as_deref() == Some(msg2_id.as_str()) && l.fallback));
    }
}
