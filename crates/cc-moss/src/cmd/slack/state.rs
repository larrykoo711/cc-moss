#[allow(unused_imports)]
use super::*;

/// Bounded FIFO dedup set of proactive notice IDs already delivered or dropped.
#[derive(Debug, Default)]
pub(super) struct AckedNoticeCache {
    pub(super) set: HashSet<String>,
    pub(super) order: VecDeque<String>,
}

impl AckedNoticeCache {
    pub(super) fn contains(&self, id: &str) -> bool {
        self.set.contains(id)
    }

    pub(super) fn insert(&mut self, id: String) {
        if self.set.contains(&id) {
            return;
        }
        while self.set.len() >= MAX_ACKED_PROACTIVE_NOTICES {
            if let Some(oldest) = self.order.pop_front() {
                self.set.remove(&oldest);
            } else {
                break;
            }
        }
        self.set.insert(id.clone());
        self.order.push_back(id);
    }
}

/// Exponential retry backoff (`1s -> 2s -> 4s -> ... -> 60s`) for periodic Slack sync
/// and outbox loops, prioritizing Slack's explicit `Retry-After` on HTTP 429.
#[derive(Debug, Default)]
pub(super) struct RetryBackoff {
    pub(super) next_retry_at: Option<Instant>,
    pub(super) consecutive_failures: u32,
}

impl RetryBackoff {
    pub(super) fn is_due(&self, now: Instant) -> bool {
        self.next_retry_at.is_none_or(|until| now >= until)
    }

    pub(super) fn reset(&mut self) {
        self.next_retry_at = None;
        self.consecutive_failures = 0;
    }

    pub(super) fn record_failure(
        &mut self,
        now: Instant,
        retry_after_secs: Option<u64>,
    ) -> Duration {
        self.consecutive_failures = self.consecutive_failures.saturating_add(1);
        let delay = match retry_after_secs {
            Some(secs) => outbox_retry_delay(secs),
            None => {
                let shift = self.consecutive_failures.saturating_sub(1).min(6);
                let exp_secs = (1u64 << shift).min(60);
                outbox_retry_delay(exp_secs)
            }
        };
        self.next_retry_at = Some(now + delay);
        delay
    }
}

/// Partial step-1 completion state for 2-step outbox deliveries (`CanvasOrMd` and
/// `HtmlWithPreview`), preserved across HTTP 429 retries so step 1 is never duplicated.
#[derive(Debug, Default, Clone)]
pub(super) struct OutboxPartialProgress {
    pub(super) created_canvas: Option<CanvasCreateResponse>,
    pub(super) uploaded_preview_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum NonOwnerDmAction {
    /// Post one polite deflection reply to sender, notify Owner DM, and audit `slack.non_owner_dm_deflected`.
    /// When `shield_activated` is true (2nd deflection in 24h), also activate 24h silent shield.
    Deflect {
        shield_activated: bool,
        notify_shield: bool,
    },
    /// Bombing circuit breaker activated 24h silent shield: drop DM silently (zero reply to sender),
    /// audit `slack.non_owner_dm_shielded`, and optionally notify Owner DM once per 24h.
    ShieldTriggered { notify_owner: bool },
    /// Suppressed silently (30m cooldown or active 24h shield): zero reply, zero Owner alert.
    SilentDrop,
}

#[derive(Debug, Default)]
pub(super) struct SenderDmHistory {
    pub(super) attempts_10m: VecDeque<Instant>,
    pub(super) deflections_24h: VecDeque<Instant>,
    pub(super) shield_until: Option<Instant>,
    pub(super) last_shield_alert: Option<Instant>,
}

/// Anti-bombing / anti-loop guard for non-owner Slack DMs.
///
/// - Normal polite deflection cooldown: at most 1 reply per 30m per `(sender_id, channel_id)`.
/// - Bombing circuit breaker: `>= 3` attempts within 10m OR `>= 2` polite deflections within 24h
///   activates a 24h silent shield for `sender_id` (zero further replies, at most 1 Owner alert/24h).
#[derive(Debug, Default)]
pub(super) struct NonOwnerDmGuard {
    pub(super) senders: HashMap<String, SenderDmHistory>,
    pub(super) last_deflected_pair: HashMap<(String, String), Instant>,
}

impl NonOwnerDmGuard {
    pub(super) fn evaluate(
        &mut self,
        sender_id: &str,
        channel_id: &str,
        now: Instant,
    ) -> NonOwnerDmAction {
        if !self.senders.contains_key(sender_id) && self.senders.len() >= NON_OWNER_DM_MAX_TRACKED {
            if let Some(evict) = self.senders.keys().next().cloned() {
                self.senders.remove(&evict);
            }
        }
        let history = self.senders.entry(sender_id.to_string()).or_default();

        if history.shield_until.is_some_and(|until| now < until) {
            return NonOwnerDmAction::SilentDrop;
        }
        if history.shield_until.is_some_and(|until| now >= until) {
            history.shield_until = None;
        }

        while history
            .attempts_10m
            .front()
            .is_some_and(|&t| now.saturating_duration_since(t) >= NON_OWNER_DM_BOMB_WINDOW)
        {
            history.attempts_10m.pop_front();
        }
        while history
            .deflections_24h
            .front()
            .is_some_and(|&t| now.saturating_duration_since(t) >= NON_OWNER_DM_DAILY_WINDOW)
        {
            history.deflections_24h.pop_front();
        }
        history.attempts_10m.push_back(now);

        if history.attempts_10m.len() >= NON_OWNER_DM_BOMB_THRESHOLD
            || history.deflections_24h.len() >= NON_OWNER_DM_DAILY_DEFLECTION_THRESHOLD
        {
            history.shield_until = Some(now + NON_OWNER_DM_SHIELD_DURATION);
            let notify_owner = history
                .last_shield_alert
                .is_none_or(|t| now.saturating_duration_since(t) >= NON_OWNER_DM_SHIELD_DURATION);
            if notify_owner {
                history.last_shield_alert = Some(now);
            }
            return NonOwnerDmAction::ShieldTriggered { notify_owner };
        }

        let pair_key = (sender_id.to_string(), channel_id.to_string());
        if self
            .last_deflected_pair
            .get(&pair_key)
            .is_some_and(|&t| now.saturating_duration_since(t) < NON_OWNER_DM_COOLDOWN)
        {
            return NonOwnerDmAction::SilentDrop;
        }
        if !self.last_deflected_pair.contains_key(&pair_key)
            && self.last_deflected_pair.len() >= NON_OWNER_DM_MAX_TRACKED
        {
            if let Some(evict) = self.last_deflected_pair.keys().next().cloned() {
                self.last_deflected_pair.remove(&evict);
            }
        }
        self.last_deflected_pair.insert(pair_key, now);
        history.deflections_24h.push_back(now);

        let shield_activated =
            history.deflections_24h.len() >= NON_OWNER_DM_DAILY_DEFLECTION_THRESHOLD;
        let mut notify_shield = false;
        if shield_activated {
            history.shield_until = Some(now + NON_OWNER_DM_SHIELD_DURATION);
            notify_shield = history
                .last_shield_alert
                .is_none_or(|t| now.saturating_duration_since(t) >= NON_OWNER_DM_SHIELD_DURATION);
            if notify_shield {
                history.last_shield_alert = Some(now);
            }
        }

        NonOwnerDmAction::Deflect {
            shield_activated,
            notify_shield,
        }
    }
}

pub(super) fn ensure_outbox_progress_slot<'a>(
    outbox_progress: &'a mut HashMap<String, OutboxPartialProgress>,
    item_id: &str,
) -> &'a mut OutboxPartialProgress {
    if !outbox_progress.contains_key(item_id)
        && outbox_progress.len() >= MAX_OUTBOX_PARTIAL_PROGRESS
    {
        if let Some(evict) = outbox_progress.keys().next().cloned() {
            outbox_progress.remove(&evict);
        }
    }
    outbox_progress.entry(item_id.to_string()).or_default()
}

/// How long Slack waits for the waiting hook to close an Ask after writing `.answer.json`
/// before reporting that the session is no longer waiting (matches `cmd/ask.rs` `CONFIRM`).
pub(super) const ASK_CONFIRM_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Clone)]
pub(super) struct PendingAskConfirm {
    pub(super) summary: String,
    pub(super) intended_status: ResolvedStatus,
    /// Optional thread reply target for `!approve` / `!deny` text commands:
    /// `(channel, thread_ts, allow)`.
    pub(super) reply_target: Option<(String, Option<String>, bool)>,
    pub(super) deadline: Instant,
}

#[derive(Clone)]
pub(super) struct PushedAsk {
    pub(super) channel: String,
    pub(super) ts: String,
    pub(super) thread_ts: Option<String>,
    pub(super) header: String,
    pub(super) pending_confirm: Option<PendingAskConfirm>,
    pub(super) pushed_at_ms: i64,
}

#[derive(Debug, Default, Clone)]
pub(super) struct ProgressSayRetry {
    pub(super) attempts: u8,
    pub(super) sent_chunks: usize,
}

pub(super) struct PushedSkillCard {
    pub(super) channel: String,
    pub(super) ts: String,
    pub(super) thread_ts: Option<String>,
    pub(super) skill_name: String,
    pub(super) pushed_at_ms: i64,
}

pub(super) struct PushedCard {
    pub(super) channel: String,
    pub(super) ts: String,
    pub(super) thread_ts: Option<String>,
    pub(super) pushed_at_ms: i64,
}

pub(super) type PushedEvolveCard = PushedCard;
pub(super) type PushedCronCard = PushedCard;

pub(super) struct PendingReply {
    pub(super) worker_home: PathBuf,
    pub(super) chat_key: ChatKey,
    pub(super) origin: TurnOrigin,
    pub(super) channel: String,
    pub(super) thread_ts: String,
    pub(super) top_level_dm: bool,
    pub(super) source_ts: Option<String>,
    pub(super) eyes_attached: bool,
    pub(super) status_active: bool,
    pub(super) queued_at: Instant,
    pub(super) queued_at_ms: i64,
    pub(super) sla: SlaTracker,
}

pub(super) fn persist_pending_replies(state: &Path, pending: &HashMap<String, PendingReply>) {
    let items: Vec<PersistedPendingReply> = pending
        .iter()
        .map(|(msg_id, p)| PersistedPendingReply {
            msg_id: msg_id.clone(),
            worker_home: p.worker_home.clone(),
            chat_key: p.chat_key.to_string(),
            origin: response_sla::origin_to_str(p.origin).to_string(),
            channel: p.channel.clone(),
            thread_ts: p.thread_ts.clone(),
            top_level_dm: p.top_level_dm,
            source_ts: p.source_ts.clone(),
            eyes_attached: p.eyes_attached,
            status_active: p.status_active,
            queued_at_ms: p.queued_at_ms,
            sla: p.sla.clone(),
        })
        .collect();
    let _ = response_sla::save_pending(state, &items);
}

pub(super) fn restore_pending_replies(
    state: &Path,
    pending: &mut HashMap<String, PendingReply>,
) -> usize {
    let loaded = response_sla::load_pending(state);
    let now_epoch = now_ms();
    let now_inst = Instant::now();
    let mut restored = 0usize;
    for item in loaded {
        if pending.contains_key(&item.msg_id) {
            continue;
        }
        let Ok(chat_key) = ChatKey::parse(&item.chat_key) else {
            continue;
        };
        let age_ms = u64::try_from(now_epoch.saturating_sub(item.queued_at_ms).max(0)).unwrap_or(0);
        let queued_at = now_inst
            .checked_sub(Duration::from_millis(age_ms))
            .unwrap_or(now_inst);
        pending.insert(
            item.msg_id,
            PendingReply {
                worker_home: item.worker_home,
                chat_key,
                origin: response_sla::origin_from_str(&item.origin),
                channel: item.channel,
                thread_ts: item.thread_ts,
                top_level_dm: item.top_level_dm,
                source_ts: item.source_ts,
                eyes_attached: item.eyes_attached,
                status_active: item.status_active,
                queued_at,
                queued_at_ms: item.queued_at_ms,
                sla: item.sla,
            },
        );
        restored += 1;
    }
    restored
}

pub(super) struct BufferedInbound {
    pub(super) inbound: InboundMessage,
    pub(super) from_owner: bool,
    pub(super) speaker_role: Option<policy::ChannelSpeakerRole>,
    pub(super) reply_thread: String,
    pub(super) is_first_thread_entry: bool,
    pub(super) is_top_level_channel_mention: bool,
    pub(super) cached_speaker: Option<CachedUser>,
}

pub(super) struct BurstIndicator {
    pub(super) source_ts: String,
    pub(super) eyes_attached: bool,
    pub(super) status_active: bool,
}

/// Maximum window after stopping a Slack turn during which editing that stopped
/// message re-triggers Moss with the updated prompt (3 minutes).
pub(super) const STOPPED_EDIT_TTL: Duration = Duration::from_secs(180);

/// Maximum number of most-recent stopped messages remembered for edit-to-rerun.
/// Any stopped message evicted beyond the 5 most recent is ignored even within 3m.
pub(super) const STOPPED_EDIT_CAPACITY: usize = 5;

#[derive(Debug, Clone)]
pub(super) struct StoppedMessageEntry {
    pub(super) channel_id: String,
    pub(super) message_ts: String,
    pub(super) user_id: Option<String>,
    pub(super) stopped_at: Instant,
}

#[derive(Debug, Default)]
pub(super) struct StoppedMessageTracker {
    pub(super) entries: VecDeque<StoppedMessageEntry>,
}

impl StoppedMessageTracker {
    pub(super) fn prune_expired(&mut self, now: Instant) {
        while let Some(front) = self.entries.front() {
            if now.saturating_duration_since(front.stopped_at) > STOPPED_EDIT_TTL {
                self.entries.pop_front();
            } else {
                break;
            }
        }
    }

    pub(super) fn record(
        &mut self,
        channel_id: &str,
        message_ts: &str,
        user_id: Option<&str>,
        now: Instant,
    ) {
        let ch = channel_id.trim();
        let ts = message_ts.trim();
        if ch.is_empty() || ts.is_empty() {
            return;
        }
        self.prune_expired(now);
        self.entries
            .retain(|e| !(e.channel_id == ch && e.message_ts == ts));
        self.entries.push_back(StoppedMessageEntry {
            channel_id: ch.to_string(),
            message_ts: ts.to_string(),
            user_id: user_id
                .map(str::trim)
                .filter(|u| !u.is_empty())
                .map(str::to_string),
            stopped_at: now,
        });
        while self.entries.len() > STOPPED_EDIT_CAPACITY {
            self.entries.pop_front();
        }
    }

    /// Consumes and returns `true` iff `(channel_id, message_ts)` is among the
    /// 5 most recent stopped messages within `STOPPED_EDIT_TTL` (3m) and the editor
    /// matches the original sender (when recorded). Single-use consume guarantees
    /// a post-reply typo fix can never accidentally re-trigger a completed turn.
    pub(super) fn take_if_eligible(
        &mut self,
        channel_id: &str,
        message_ts: &str,
        editor_uid: &str,
        now: Instant,
    ) -> bool {
        self.prune_expired(now);
        let pos = self.entries.iter().position(|e| {
            e.channel_id == channel_id
                && e.message_ts == message_ts
                && e.user_id.as_deref().is_none_or(|u| u == editor_uid)
        });
        if let Some(idx) = pos {
            self.entries.remove(idx);
            true
        } else {
            false
        }
    }
}

pub(super) struct BurstState {
    pub(super) window: Duration,
    pub(super) buffer: BurstBuffer<BufferedInbound>,
    pub(super) indicators: HashMap<BurstKey, BurstIndicator>,
    pub(super) files: HashMap<BurstKey, Vec<InboundSlackFile>>,
    pub(super) stopped_edits: StoppedMessageTracker,
}

impl BurstState {
    pub(super) fn from_env() -> Self {
        Self::with_window(effective_burst_window())
    }

    pub(super) fn with_window(window: Duration) -> Self {
        Self {
            window,
            buffer: BurstBuffer::with_limits(window, burst::BURST_MAX_WAIT, burst::BURST_MAX_ITEMS),
            indicators: HashMap::new(),
            files: HashMap::new(),
            stopped_edits: StoppedMessageTracker::default(),
        }
    }

    #[cfg(test)]
    pub(super) fn immediate() -> Self {
        Self::with_window(Duration::ZERO)
    }
}

/// Snapshot recorded when the bridge enters `fatal_auth_paused` so a fresh
/// `slack connect` (changed Keychain tokens or refreshed `slack-status.json`)
/// resumes the bridge automatically without restarting the daemon.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct FatalAuthPause {
    pub(super) token_fp: Option<u64>,
    pub(super) status_mtime: Option<SystemTime>,
}

pub(super) fn token_fingerprint(tokens: &SlackTokens) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    tokens.bot_token.hash(&mut hasher);
    0u8.hash(&mut hasher);
    tokens.app_token.hash(&mut hasher);
    hasher.finish()
}

pub(super) fn status_mtime(state: &Path) -> Option<SystemTime> {
    std::fs::metadata(slack::status_path(state))
        .ok()
        .and_then(|m| m.modified().ok())
}

impl FatalAuthPause {
    pub(super) fn capture(state: &Path, tokens: Option<&SlackTokens>) -> Self {
        Self {
            token_fp: tokens.map(token_fingerprint),
            status_mtime: status_mtime(state),
        }
    }

    pub(super) fn should_resume(&self, state: &Path, store: &dyn SecretStore) -> bool {
        let cur_mtime = status_mtime(state);
        if cur_mtime.is_some() && cur_mtime != self.status_mtime {
            return true;
        }
        let cur_fp = keychain::load_tokens(store)
            .ok()
            .map(|t| token_fingerprint(&t));
        cur_fp.is_some() && cur_fp != self.token_fp
    }
}

pub(super) struct BridgeStatusDropGuard<'a> {
    pub(super) state: &'a Path,
}

impl Drop for BridgeStatusDropGuard<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            update_bridge_error(self.state, "slack bridge worker panicked");
        } else if slack::read_status(self.state).is_some_and(|s| s.connected) {
            update_bridge_disconnected(self.state, None);
        }
    }
}

/// Immutable per-connection environment passed across Slack bridge handlers.
pub(super) struct BridgeEnv<'a> {
    pub(super) state: &'a Path,
    pub(super) paths: &'a Paths,
    pub(super) api: &'a dyn SlackApi,
    pub(super) bot_token: &'a str,
    pub(super) cfg: &'a Config,
    pub(super) bot_user_id: &'a str,
    pub(super) team_id: &'a str,
}

/// Mutable runtime state owned by `run_bridge` across reconnects and idle ticks.
pub(super) struct BridgeState {
    pub(super) dedup: EventDedup,
    pub(super) active_threads: ActiveThreadTracker,
    pub(super) context_cache: WorkspaceContextCache,
    pub(super) last_moss_epoch: Option<String>,
    pub(super) last_worker_epochs: HashMap<String, i64>,
    pub(super) burst_state: BurstState,
    pub(super) pushed_asks: HashMap<String, PushedAsk>,
    pub(super) pushed_skills: HashMap<String, PushedSkillCard>,
    pub(super) pushed_evolves: HashMap<String, PushedEvolveCard>,
    pub(super) pushed_crons: HashMap<String, PushedCronCard>,
    pub(super) pending_replies: HashMap<String, PendingReply>,
    pub(super) latest_dm_inbound_ts: HashMap<String, String>,
    pub(super) owner_dm_cache: Option<(String, String)>,
    pub(super) non_owner_dm_guard: NonOwnerDmGuard,
    pub(super) progress_say_retries: HashMap<String, ProgressSayRetry>,
    pub(super) outbox_backoff: RetryBackoff,
    pub(super) asks_backoff: RetryBackoff,
    pub(super) skills_backoff: RetryBackoff,
    pub(super) evolve_backoff: RetryBackoff,
    pub(super) cron_backoff: RetryBackoff,
    pub(super) outbox_progress: HashMap<String, OutboxPartialProgress>,
    pub(super) fatal_auth_pause: Option<FatalAuthPause>,
    pub(super) last_flushed_sentinel_id: Option<String>,
    pub(super) proactive_backoff_until: Option<Instant>,
    pub(super) acked_proactive_notices: AckedNoticeCache,
    pub(super) last_step_up_prune: Option<Instant>,
}

impl BridgeState {
    pub(super) fn new(state: &Path, paths: &Paths) -> Self {
        let mut context_cache = WorkspaceContextCache::new();
        let last_moss_epoch = current_moss_epoch(state);
        let last_worker_epochs = current_worker_epochs(state);
        if let Some(ref epoch) = last_moss_epoch {
            let restored_threads = context::load_backfilled_threads(state, epoch);
            if !restored_threads.is_empty() {
                context_cache.restore_backfilled_threads(restored_threads);
            }
        }
        let mut pending_replies: HashMap<String, PendingReply> = HashMap::new();
        let restored_pending = restore_pending_replies(state, &mut pending_replies);
        if restored_pending > 0 {
            log_daemon(
                paths,
                &format!("restored {restored_pending} in-flight Slack turn(s) across restart"),
            );
        }
        Self {
            dedup: EventDedup::default(),
            active_threads: ActiveThreadTracker::default(),
            context_cache,
            last_moss_epoch,
            last_worker_epochs,
            burst_state: BurstState::from_env(),
            pushed_asks: HashMap::new(),
            pushed_skills: HashMap::new(),
            pushed_evolves: HashMap::new(),
            pushed_crons: HashMap::new(),
            pending_replies,
            latest_dm_inbound_ts: HashMap::new(),
            owner_dm_cache: None,
            non_owner_dm_guard: NonOwnerDmGuard::default(),
            progress_say_retries: HashMap::new(),
            outbox_backoff: RetryBackoff::default(),
            asks_backoff: RetryBackoff::default(),
            skills_backoff: RetryBackoff::default(),
            evolve_backoff: RetryBackoff::default(),
            cron_backoff: RetryBackoff::default(),
            outbox_progress: HashMap::new(),
            fatal_auth_pause: None,
            last_flushed_sentinel_id: None,
            proactive_backoff_until: None,
            acked_proactive_notices: AckedNoticeCache::default(),
            last_step_up_prune: None,
        }
    }
}
