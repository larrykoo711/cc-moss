//! Dual-plane Slack routing primitives:
//! - Canonical `ChatKey` (`slack:<team>:<channel>[:<thread_ts>]`) addressing with strict validation.
//! - Physical plane classification (`OwnerMain` vs `ChannelWorker`).
//! - `TurnOrigin` (`User` vs `Internal`) outbound mute gate (`[[say:<chatKey>]]`).
//! - Per-session FIFO `LaneScheduler` with 15-second bounded Owner foreground preemption.
//! - Bounded TTL `ActiveThreadTracker` for thread follow-ups without re-`@mention`.
//! - `ThreadCommand` (`!stop`, `!approve [ask_id]`, `!deny [ask_id]`) parser.

use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::str::FromStr;
use std::time::{Duration, Instant};

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};

use crate::slack::policy::ChannelKind;

/// Session lane key for the Owner's main brain (`<state>/moss/`).
pub const OWNER_MAIN_LANE: &str = "owner-main";

/// Maximum duration an `Internal` turn in `owner-main` may be preempted by
/// foreground `User` turns before anti-starvation guarantees its dispatch.
pub const PREEMPT_BOUND: Duration = Duration::from_secs(15);

/// Default capacity of [`ActiveThreadTracker`].
pub const ACTIVE_THREAD_CAPACITY: usize = 1024;

/// Default TTL of [`ActiveThreadTracker`] (24 hours).
pub const ACTIVE_THREAD_TTL: Duration = Duration::from_secs(24 * 60 * 60);

const MAX_TOKEN_LEN: usize = 32;

fn reject_unsafe_chars(kind: &str, raw: &str) -> Result<()> {
    if raw.is_empty() {
        bail!("invalid {kind}: empty");
    }
    if raw.len() > MAX_TOKEN_LEN {
        bail!("invalid {kind}: exceeds {MAX_TOKEN_LEN} characters");
    }
    if raw.contains("..")
        || raw.contains('/')
        || raw.contains('\\')
        || raw.contains(':')
        || raw.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        bail!("invalid {kind} `{raw}`: contains forbidden characters");
    }
    Ok(())
}

/// Validate a Slack workspace / team ID (`T...` or `E...`, 8..=32 ASCII alphanumeric chars).
pub fn validate_team_id(raw: &str) -> Result<()> {
    reject_unsafe_chars("team_id", raw)?;
    let bytes = raw.as_bytes();
    if bytes.len() < 8
        || !matches!(bytes[0], b'T' | b'E')
        || !bytes[1..].iter().all(u8::is_ascii_alphanumeric)
    {
        bail!("invalid team_id `{raw}`: expected T.../E... with >= 8 alphanumeric chars");
    }
    Ok(())
}

/// Validate a Slack channel / DM / group ID (`C`, `G`, or `D` prefix + alphanumeric, >= 9 chars).
pub fn validate_channel_id(raw: &str) -> Result<()> {
    reject_unsafe_chars("channel_id", raw)?;
    let bytes = raw.as_bytes();
    if bytes.len() < 9
        || !matches!(bytes[0], b'C' | b'G' | b'D')
        || !bytes[1..].iter().all(u8::is_ascii_alphanumeric)
    {
        bail!("invalid channel_id `{raw}`: expected C/G/D prefix + alphanumeric (>= 9 chars)");
    }
    Ok(())
}

/// Validate a Slack message / thread timestamp (e.g. `1700000000.000100`).
pub fn validate_thread_ts(raw: &str) -> Result<()> {
    reject_unsafe_chars("thread_ts", raw)?;
    if raw.starts_with('.') || raw.ends_with('.') {
        bail!("invalid thread_ts `{raw}`: leading or trailing dot");
    }
    let mut dot_count = 0usize;
    for b in raw.bytes() {
        if b == b'.' {
            dot_count += 1;
            if dot_count > 1 {
                bail!("invalid thread_ts `{raw}`: multiple dots");
            }
        } else if !b.is_ascii_digit() {
            bail!("invalid thread_ts `{raw}`: expected digits with optional dot");
        }
    }
    Ok(())
}

/// Canonical Slack conversation address: `slack:<team>:<channel>[:<thread_ts>]`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ChatKey {
    pub team_id: String,
    pub channel_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_ts: Option<String>,
}

impl ChatKey {
    /// Construct a validated [`ChatKey`].
    pub fn new(
        team_id: impl Into<String>,
        channel_id: impl Into<String>,
        thread_ts: Option<String>,
    ) -> Result<Self> {
        let team_id = team_id.into();
        let channel_id = channel_id.into();
        validate_team_id(&team_id)?;
        validate_channel_id(&channel_id)?;
        if let Some(ref ts) = thread_ts {
            validate_thread_ts(ts)?;
        }
        Ok(Self {
            team_id,
            channel_id,
            thread_ts,
        })
    }

    /// Parse canonical `slack:<team>:<channel>` or `slack:<team>:<channel>:<thread_ts>`.
    pub fn parse(raw: &str) -> Result<Self> {
        if raw.is_empty() || raw.chars().any(|c| c.is_whitespace() || c.is_control()) {
            bail!("invalid ChatKey `{raw}`: empty or contains whitespace/control characters");
        }
        let parts: Vec<&str> = raw.split(':').collect();
        match parts.as_slice() {
            ["slack", team, channel] => Self::new(*team, *channel, None),
            ["slack", team, channel, ts] => Self::new(*team, *channel, Some((*ts).to_string())),
            _ => bail!("invalid ChatKey `{raw}`: expected `slack:<team>:<channel>[:<thread_ts>]`"),
        }
    }

    /// Return the channel-level address without `thread_ts`.
    pub fn without_thread(&self) -> Self {
        Self {
            team_id: self.team_id.clone(),
            channel_id: self.channel_id.clone(),
            thread_ts: None,
        }
    }
}

impl fmt::Display for ChatKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.thread_ts {
            Some(ts) => write!(f, "slack:{}:{}:{}", self.team_id, self.channel_id, ts),
            None => write!(f, "slack:{}:{}", self.team_id, self.channel_id),
        }
    }
}

impl FromStr for ChatKey {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> Result<Self> {
        Self::parse(s)
    }
}

/// Physical execution plane for a Slack turn.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ExecutionPlane {
    /// Plane A: `<state>/moss/` — strictly Owner DM (and local desktop panel).
    OwnerMain,
    /// Plane B: `<state>/moss/workers/<channel_id>/` — isolated worker home.
    ChannelWorker { channel_id: String },
}

impl ExecutionPlane {
    /// Per-session lane key for [`LaneScheduler`].
    pub fn session_key(&self) -> String {
        match self {
            ExecutionPlane::OwnerMain => OWNER_MAIN_LANE.to_string(),
            ExecutionPlane::ChannelWorker { channel_id } => format!("channel:{channel_id}"),
        }
    }

    pub fn is_owner_main(&self) -> bool {
        matches!(self, ExecutionPlane::OwnerMain)
    }
}

/// Classify an authorized Slack message into Plane A (`OwnerMain`) or Plane B (`ChannelWorker`).
///
/// Fail-Closed isolation rule: ONLY `ChannelKind::Dm && from_owner` enters `OwnerMain`.
/// All public channels, private groups, and non-owner DMs route to isolated `ChannelWorker` homes.
pub fn classify_plane(
    channel_kind: ChannelKind,
    from_owner: bool,
    channel_id: &str,
) -> ExecutionPlane {
    if channel_kind == ChannelKind::Dm && from_owner {
        ExecutionPlane::OwnerMain
    } else {
        ExecutionPlane::ChannelWorker {
            channel_id: channel_id.to_string(),
        }
    }
}

/// Whether a turn was initiated directly by a Slack/desktop user or by an internal
/// background trigger (heartbeat, cron, digest, checkup).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TurnOrigin {
    User,
    Internal,
}

/// Decision produced by [`evaluate_outbound_gate`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OutboundVerdict {
    Deliver {
        target: Option<ChatKey>,
        text: String,
    },
    Muted,
}

const SAY_PREFIX: &str = "[[say:";

/// Outbound delivery gate preventing background/internal monologues from leaking to Slack.
///
/// - `TurnOrigin::User`: delivers trimmed non-empty replies directly to the originating thread.
/// - `TurnOrigin::Internal`: muted by default; ONLY delivers when the reply starts with a single
///   `[[say:<chatKey>]] <body...>` prefix whose parsed `<chatKey>` is explicitly present in
///   `allowed_targets` (stripping the `[[say:...]]` prefix from the delivered text). Plain text,
///   empty bodies, malformed keys, unwhitelisted targets, or multiple `[[say:` markers are Muted.
pub fn evaluate_outbound_gate(
    origin: TurnOrigin,
    raw_reply: &str,
    allowed_targets: &[ChatKey],
) -> OutboundVerdict {
    let trimmed = raw_reply.trim();
    if trimmed.is_empty() {
        return OutboundVerdict::Muted;
    }

    match origin {
        TurnOrigin::User => OutboundVerdict::Deliver {
            target: None,
            text: trimmed.to_string(),
        },
        TurnOrigin::Internal => {
            let Some(after_prefix) = trimmed.strip_prefix(SAY_PREFIX) else {
                return OutboundVerdict::Muted;
            };
            let Some((raw_key, after_marker)) = after_prefix.split_once("]]") else {
                return OutboundVerdict::Muted;
            };
            // Reject multiple `[[say:` directives to prevent multi-target injection.
            if after_marker.contains(SAY_PREFIX) {
                return OutboundVerdict::Muted;
            }
            let Ok(target_key) = ChatKey::parse(raw_key) else {
                return OutboundVerdict::Muted;
            };
            if !allowed_targets.contains(&target_key) {
                return OutboundVerdict::Muted;
            }
            let body = after_marker.trim();
            if body.is_empty() {
                return OutboundVerdict::Muted;
            }
            OutboundVerdict::Deliver {
                target: Some(target_key),
                text: body.to_string(),
            }
        }
    }
}

/// One queued or in-flight turn tracked by [`LaneScheduler`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaneTurn<T> {
    pub id: String,
    pub origin: TurnOrigin,
    pub enqueued_at: Instant,
    pub payload: T,
}

#[derive(Debug)]
struct Lane<T> {
    in_flight: Option<LaneTurn<T>>,
    queue: VecDeque<LaneTurn<T>>,
}

impl<T> Default for Lane<T> {
    fn default() -> Self {
        Self {
            in_flight: None,
            queue: VecDeque::new(),
        }
    }
}

/// Per-`session_key` serial FIFO scheduler with bounded Owner foreground preemption.
///
/// Guarantees:
/// - At most 1 in-flight turn per `session_key` (`"owner-main"` or `"channel:<cid>"`).
/// - Independent lanes run concurrently across different `session_key`s.
/// - In `"owner-main"`, a queued `TurnOrigin::User` turn may jump ahead of queued
///   `TurnOrigin::Internal` turns ONLY while the oldest queued `Internal` turn has waited
///   strictly less than `preempt_bound` (default [`PREEMPT_BOUND`] = 15s). Once an `Internal`
///   turn has waited `>= preempt_bound`, anti-starvation dispatches it next without preemption.
#[derive(Debug)]
pub struct LaneScheduler<T> {
    lanes: HashMap<String, Lane<T>>,
    preempt_bound: Duration,
}

impl<T> Default for LaneScheduler<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> LaneScheduler<T> {
    pub fn new() -> Self {
        Self::with_preempt_bound(PREEMPT_BOUND)
    }

    pub fn with_preempt_bound(preempt_bound: Duration) -> Self {
        Self {
            lanes: HashMap::new(),
            preempt_bound,
        }
    }

    /// Append a turn to the FIFO queue for `session_key`.
    pub fn enqueue(
        &mut self,
        session_key: &str,
        id: impl Into<String>,
        origin: TurnOrigin,
        payload: T,
        now: Instant,
    ) {
        let lane = self.lanes.entry(session_key.to_string()).or_default();
        lane.queue.push_back(LaneTurn {
            id: id.into(),
            origin,
            enqueued_at: now,
            payload,
        });
    }

    /// Dispatch the next eligible turn for `session_key` if no turn is currently in-flight.
    pub fn try_start_next(&mut self, session_key: &str, now: Instant) -> Option<&LaneTurn<T>> {
        let lane = self.lanes.get_mut(session_key)?;
        if lane.in_flight.is_some() {
            return None;
        }
        let front = lane.queue.front()?;
        let next = if session_key == OWNER_MAIN_LANE
            && front.origin == TurnOrigin::Internal
            && now.saturating_duration_since(front.enqueued_at) < self.preempt_bound
        {
            if let Some(user_idx) = lane.queue.iter().position(|t| t.origin == TurnOrigin::User) {
                lane.queue.remove(user_idx)?
            } else {
                lane.queue.pop_front()?
            }
        } else {
            lane.queue.pop_front()?
        };
        lane.in_flight = Some(next);
        lane.in_flight.as_ref()
    }

    /// Mark the in-flight turn with `id` complete, freeing the lane for the next queued turn.
    pub fn complete(&mut self, session_key: &str, id: &str) -> Option<LaneTurn<T>> {
        let lane = self.lanes.get_mut(session_key)?;
        if lane.in_flight.as_ref().is_some_and(|t| t.id == id) {
            lane.in_flight.take()
        } else {
            None
        }
    }

    /// Complete whatever turn is currently in-flight on `session_key`.
    pub fn complete_current(&mut self, session_key: &str) -> Option<LaneTurn<T>> {
        self.lanes.get_mut(session_key)?.in_flight.take()
    }

    /// Inspect the currently in-flight turn for `session_key`.
    pub fn in_flight(&self, session_key: &str) -> Option<&LaneTurn<T>> {
        self.lanes.get(session_key)?.in_flight.as_ref()
    }

    /// Number of turns waiting in `session_key`'s queue (excluding any in-flight turn).
    pub fn queued_len(&self, session_key: &str) -> usize {
        self.lanes.get(session_key).map_or(0, |l| l.queue.len())
    }

    /// Cancel queued turns in `session_key` matching `predicate`. Returns count removed.
    pub fn cancel_queued<F>(&mut self, session_key: &str, mut predicate: F) -> usize
    where
        F: FnMut(&LaneTurn<T>) -> bool,
    {
        let Some(lane) = self.lanes.get_mut(session_key) else {
            return 0;
        };
        let before = lane.queue.len();
        lane.queue.retain(|t| !predicate(t));
        before - lane.queue.len()
    }
}

/// Bounded TTL cache recording `(channel_id, root_ts)` threads where Moss has participated,
/// allowing authorized follow-up replies in the same thread without re-`@mention`.
#[derive(Debug)]
pub struct ActiveThreadTracker {
    capacity: usize,
    ttl: Duration,
    entries: HashMap<(String, String), Instant>,
    order: VecDeque<(String, String)>,
}

impl Default for ActiveThreadTracker {
    fn default() -> Self {
        Self::new(ACTIVE_THREAD_CAPACITY, ACTIVE_THREAD_TTL)
    }
}

impl ActiveThreadTracker {
    pub fn new(capacity: usize, ttl: Duration) -> Self {
        Self {
            capacity: capacity.max(1),
            ttl,
            entries: HashMap::new(),
            order: VecDeque::new(),
        }
    }

    /// Mark `(channel_id, root_ts)` active (or refresh its TTL) at `now`.
    pub fn mark_active(&mut self, channel_id: &str, root_ts: &str, now: Instant) {
        self.evict_expired(now);
        let key = (channel_id.to_string(), root_ts.to_string());
        if self.entries.contains_key(&key) {
            self.order.retain(|k| k != &key);
            self.entries.insert(key.clone(), now);
            self.order.push_back(key);
            return;
        }
        while self.entries.len() >= self.capacity {
            if let Some(oldest) = self.order.pop_front() {
                self.entries.remove(&oldest);
            } else {
                break;
            }
        }
        self.entries.insert(key.clone(), now);
        self.order.push_back(key);
    }

    /// Return `true` if `(channel_id, root_ts)` is active and has not expired at `now`.
    pub fn is_active(&mut self, channel_id: &str, root_ts: &str, now: Instant) -> bool {
        self.evict_expired(now);
        let key = (channel_id.to_string(), root_ts.to_string());
        self.entries
            .get(&key)
            .is_some_and(|&recorded| now.saturating_duration_since(recorded) < self.ttl)
    }

    /// Explicitly deactivate `(channel_id, root_ts)` (used by `!stop`).
    /// Returns `true` if the thread was active before removal.
    pub fn deactivate(&mut self, channel_id: &str, root_ts: &str) -> bool {
        let key = (channel_id.to_string(), root_ts.to_string());
        let existed = self.entries.remove(&key).is_some();
        if existed {
            self.order.retain(|k| k != &key);
        }
        existed
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn evict_expired(&mut self, now: Instant) {
        while let Some(front) = self.order.front() {
            let expired = self
                .entries
                .get(front)
                .is_none_or(|&t| now.saturating_duration_since(t) >= self.ttl);
            if expired {
                if let Some(key) = self.order.pop_front() {
                    self.entries.remove(&key);
                }
            } else {
                break;
            }
        }
    }
}

/// Thread control commands parsed from cleaned inbound Slack text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ThreadCommand {
    /// `!stop`: deactivate active thread tracking and cancel pending replies for that thread.
    Stop,
    /// `!approve [ask_id]`: Owner-only approval fallback for open permission requests.
    Approve { ask_id: Option<String> },
    /// `!deny [ask_id]`: Owner-only denial fallback for open permission requests.
    Deny { ask_id: Option<String> },
}

impl ThreadCommand {
    /// Parse a leading `!stop`, `!approve [ask_id]`, or `!deny [ask_id]` command
    /// (case-insensitive command token, trimmed).
    pub fn parse(text: &str) -> Option<Self> {
        let trimmed = text.trim();
        if !trimmed.starts_with('!') {
            return None;
        }
        let mut parts = trimmed.split_whitespace();
        let cmd = parts.next()?.to_ascii_lowercase();
        match cmd.as_str() {
            "!stop" => {
                if parts.next().is_none() {
                    Some(ThreadCommand::Stop)
                } else {
                    None
                }
            }
            "!approve" => {
                let ask_id = parts.next().map(str::to_string);
                if parts.next().is_none() {
                    Some(ThreadCommand::Approve { ask_id })
                } else {
                    None
                }
            }
            "!deny" => {
                let ask_id = parts.next().map(str::to_string);
                if parts.next().is_none() {
                    Some(ThreadCommand::Deny { ask_id })
                } else {
                    None
                }
            }
            _ => None,
        }
    }
}

/// `%`-prefixed Moss command parsed from cleaned inbound Slack text.
///
/// Supports both ASCII `%` and full-width Chinese `％` (U+FF05) at the start of the
/// message so it never collides with Slack's native `/`, `#`, `@`, `:`, or `>` triggers
/// and never falsely triggers on mid-sentence percentages like `50%`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PercentCommand {
    /// `%help` / `%h` / `%?`: show command quick-reference card.
    Help,
    /// `%status` / `%s` / `%ls`: live `moss-kube` + session snapshot (Daemon fast-path).
    Status,
    /// `%stop` / `%abort` / `%cancel`: abort active turn immediately (Daemon fast-path).
    Stop,
    /// `%todos` / `%t`: list active Kanban todos (Daemon fast-path).
    Todos,
    /// `%web` / `%console`: show local Web Console status & access hint (Daemon fast-path).
    Web,
    /// `%todo <request>` / `%task <request>`: hand task orchestration to `moss-kube`.
    Todo(String),
    /// `%brief` / `%daily`: ask `moss-kube` for an on-demand cross-session briefing.
    Brief,
    /// `%check <target>` / `%inspect <target>`: ask `moss-kube` to check a session/topic.
    Check(String),
    /// `%learn <preference/rule>` / `%mem <preference/rule>`: teach `moss-kube` a durable rule.
    Learn(String),
    /// `%new <dir> [task]` / `%spawn <dir> [task]`: ask `moss-kube` to launch a team session.
    New(String),
    /// `%skills-upgrade [skill|repo]` / `%skill-upgrade [skill|repo]`: ask `moss-kube` to
    /// inspect updatable/drifted skills, security-audit diffs, and safely upgrade them.
    SkillsUpgrade(String),
    /// `%runtime-upgrade [claude|agy|all]` / `%upgrade-runtime [target]`: ask `moss-kube`
    /// to check runtime versions, verify codesign, upgrade safely, and recycle idle sessions.
    RuntimeUpgrade(String),
}

impl PercentCommand {
    /// Parse a leading `%<verb> [args]` (or full-width `％<verb> [args]`) command.
    pub fn parse(text: &str) -> Option<Self> {
        let trimmed = text.trim();
        let after_prefix = trimmed
            .strip_prefix('%')
            .or_else(|| trimmed.strip_prefix('％'))?;
        let after_prefix = after_prefix.trim_start();
        if after_prefix.is_empty() {
            return None;
        }
        // Split first token (whitespace-delimited) from the remainder preserving inner whitespace.
        let (raw_cmd, raw_rest) = match after_prefix.find(char::is_whitespace) {
            Some(idx) => (&after_prefix[..idx], after_prefix[idx..].trim()),
            None => (after_prefix, ""),
        };
        let cmd = raw_cmd.to_ascii_lowercase();
        match cmd.as_str() {
            "help" | "h" | "?" | "？" if raw_rest.is_empty() => Some(PercentCommand::Help),
            "status" | "s" | "ls" if raw_rest.is_empty() => Some(PercentCommand::Status),
            "stop" | "abort" | "cancel" if raw_rest.is_empty() => Some(PercentCommand::Stop),
            "todos" | "t" if raw_rest.is_empty() => Some(PercentCommand::Todos),
            "web" | "console" if raw_rest.is_empty() => Some(PercentCommand::Web),
            "brief" | "daily" if raw_rest.is_empty() => Some(PercentCommand::Brief),
            "todo" | "task" => Some(PercentCommand::Todo(raw_rest.to_string())),
            "check" | "inspect" => Some(PercentCommand::Check(raw_rest.to_string())),
            "learn" | "mem" => Some(PercentCommand::Learn(raw_rest.to_string())),
            "new" | "spawn" => Some(PercentCommand::New(raw_rest.to_string())),
            "skills-upgrade" | "skill-upgrade" | "upgrade-skills" => {
                Some(PercentCommand::SkillsUpgrade(raw_rest.to_string()))
            }
            "runtime-upgrade" | "upgrade-runtime" => {
                Some(PercentCommand::RuntimeUpgrade(raw_rest.to_string()))
            }
            _ => None,
        }
    }

    /// True for commands restricted strictly to the verified Owner (`from_owner == true`).
    pub fn is_owner_only(&self) -> bool {
        !matches!(self, PercentCommand::Help)
    }

    /// True for commands served directly by the Rust daemon in <200ms (zero LLM tokens).
    pub fn is_fast_path(&self) -> bool {
        matches!(
            self,
            PercentCommand::Help
                | PercentCommand::Status
                | PercentCommand::Stop
                | PercentCommand::Todos
                | PercentCommand::Web
        )
    }

    /// True when the command's output contains private device/session/workspace details
    /// that must be redirected to Owner DM when invoked by Owner inside a group channel.
    pub fn has_sensitive_output(&self) -> bool {
        matches!(
            self,
            PercentCommand::Status
                | PercentCommand::Todos
                | PercentCommand::Web
                | PercentCommand::Brief
                | PercentCommand::Check(_)
                | PercentCommand::SkillsUpgrade(_)
                | PercentCommand::RuntimeUpgrade(_)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chat_key_roundtrip_and_canonical_format() {
        let chan = ChatKey::parse("slack:T0123456789:C0123456789").unwrap();
        assert_eq!(chan.team_id, "T0123456789");
        assert_eq!(chan.channel_id, "C0123456789");
        assert_eq!(chan.thread_ts, None);
        assert_eq!(chan.to_string(), "slack:T0123456789:C0123456789");

        let thread = ChatKey::parse("slack:T0123456789:G0123456789:1733000000.000100").unwrap();
        assert_eq!(thread.team_id, "T0123456789");
        assert_eq!(thread.channel_id, "G0123456789");
        assert_eq!(thread.thread_ts.as_deref(), Some("1733000000.000100"));
        assert_eq!(
            thread.to_string(),
            "slack:T0123456789:G0123456789:1733000000.000100"
        );
        assert_eq!(
            thread.without_thread().to_string(),
            "slack:T0123456789:G0123456789"
        );

        let dm: ChatKey = "slack:E0123456789:D0123456789".parse().unwrap();
        assert_eq!(dm.channel_id, "D0123456789");
    }

    #[test]
    fn chat_key_rejects_malformed_and_traversal_ids() {
        for bad in [
            "",
            "slack:",
            "slack:T0123456789",
            "slack:T0123456789:C0123456789:1733000000.000100:extra",
            "discord:T0123456789:C0123456789",
            "slack:T0123456789:C0123456",            // < 9 chars
            "slack:T0123456789:U0123456789",         // wrong prefix (User ID, not C/G/D)
            "slack:T0123456789:../etc/passwd",       // path traversal
            "slack:T0123456789:C01234/5678",         // slash
            "slack:T0123456789:C01234\\5678",        // backslash
            "slack:T0123456789:C01234..567",         // double dot
            "slack:T0123456789:C0123456789 ",        // trailing space
            " slack:T0123456789:C0123456789",        // leading space
            "slack:T0123456789:C0123456789\n",       // control char
            "slack:T0123456789:C0123456789:../evil", // bad thread_ts
            "slack:T0123456789:C0123456789:1700..01",
            "slack:T0123456789:C0123456789:",
            "slack:X0123456789:C0123456789", // bad team prefix
        ] {
            assert!(
                ChatKey::parse(bad).is_err(),
                "ChatKey::parse must reject `{bad}`"
            );
        }
    }

    #[test]
    fn classify_plane_routes_only_owner_dm_to_owner_main() {
        assert_eq!(
            classify_plane(ChannelKind::Dm, true, "D0123456789"),
            ExecutionPlane::OwnerMain
        );
        assert_eq!(
            classify_plane(ChannelKind::Dm, true, "D0123456789").session_key(),
            "owner-main"
        );

        // Non-owner DM MUST route to an isolated worker, never OwnerMain.
        assert_eq!(
            classify_plane(ChannelKind::Dm, false, "D0222222222"),
            ExecutionPlane::ChannelWorker {
                channel_id: "D0222222222".into(),
            }
        );

        // Channels & groups ALWAYS route to ChannelWorker, even when the Owner posts there.
        for (kind, from_owner, cid) in [
            (ChannelKind::Channel, true, "C0123456789"),
            (ChannelKind::Channel, false, "C0123456789"),
            (ChannelKind::Group, true, "G0123456789"),
            (ChannelKind::Group, false, "G0123456789"),
        ] {
            let plane = classify_plane(kind, from_owner, cid);
            assert_eq!(
                plane,
                ExecutionPlane::ChannelWorker {
                    channel_id: cid.into(),
                }
            );
            assert_eq!(plane.session_key(), format!("channel:{cid}"));
        }
    }

    #[test]
    fn internal_turn_without_say_marker_is_muted() {
        let allowed = vec![ChatKey::parse("slack:T0123456789:D0123456789").unwrap()];
        assert_eq!(
            evaluate_outbound_gate(
                TurnOrigin::Internal,
                "Checked all 3 sessions; nothing urgent to report.",
                &allowed
            ),
            OutboundVerdict::Muted
        );
        // Leading internal monologue before [[say:...]] is also muted so reasoning cannot leak.
        assert_eq!(
            evaluate_outbound_gate(
                TurnOrigin::Internal,
                "Internal thought\n[[say:slack:T0123456789:D0123456789]] Hello",
                &allowed
            ),
            OutboundVerdict::Muted
        );
        // User turns deliver plain text normally (unless empty).
        assert_eq!(
            evaluate_outbound_gate(TurnOrigin::User, "  All good!  ", &allowed),
            OutboundVerdict::Deliver {
                target: None,
                text: "All good!".into(),
            }
        );
        assert_eq!(
            evaluate_outbound_gate(TurnOrigin::User, "   \n  ", &allowed),
            OutboundVerdict::Muted
        );
    }

    #[test]
    fn internal_turn_with_whitelisted_say_marker_delivers_stripped_body() {
        let target = ChatKey::parse("slack:T0123456789:C0123456789:1733000000.000100").unwrap();
        let allowed = vec![target.clone()];
        let reply =
            "[[say:slack:T0123456789:C0123456789:1733000000.000100]] Deployment finished cleanly.";
        assert_eq!(
            evaluate_outbound_gate(TurnOrigin::Internal, reply, &allowed),
            OutboundVerdict::Deliver {
                target: Some(target),
                text: "Deployment finished cleanly.".into(),
            }
        );
    }

    #[test]
    fn internal_turn_rejects_unwhitelisted_malformed_and_multiple_say_markers() {
        let allowed = vec![ChatKey::parse("slack:T0123456789:C0123456789").unwrap()];

        // Target not in whitelist -> Muted.
        assert_eq!(
            evaluate_outbound_gate(
                TurnOrigin::Internal,
                "[[say:slack:T0123456789:C0999999999]] Secret leak",
                &allowed
            ),
            OutboundVerdict::Muted
        );

        // Malformed ChatKey -> Muted.
        assert_eq!(
            evaluate_outbound_gate(
                TurnOrigin::Internal,
                "[[say:slack:T0123456789:../escape]] Bad target",
                &allowed
            ),
            OutboundVerdict::Muted
        );

        // Empty body after marker -> Muted.
        assert_eq!(
            evaluate_outbound_gate(
                TurnOrigin::Internal,
                "[[say:slack:T0123456789:C0123456789]]   ",
                &allowed
            ),
            OutboundVerdict::Muted
        );

        // Multiple [[say:...]] markers -> Muted.
        assert_eq!(
            evaluate_outbound_gate(
                TurnOrigin::Internal,
                "[[say:slack:T0123456789:C0123456789]] first [[say:slack:T0123456789:C0123456789]] second",
                &allowed
            ),
            OutboundVerdict::Muted
        );
    }

    #[test]
    fn lane_scheduler_enforces_per_session_fifo_and_max_one_in_flight() {
        let t0 = Instant::now();
        let mut sched: LaneScheduler<&str> = LaneScheduler::new();

        sched.enqueue("channel:C0123456789", "m1", TurnOrigin::User, "first", t0);
        sched.enqueue(
            "channel:C0123456789",
            "m2",
            TurnOrigin::User,
            "second",
            t0 + Duration::from_secs(1),
        );
        sched.enqueue(OWNER_MAIN_LANE, "o1", TurnOrigin::User, "owner-turn", t0);

        // Channel lane starts m1; second start on same lane returns None while m1 is in-flight.
        let first = sched.try_start_next("channel:C0123456789", t0).unwrap();
        assert_eq!(first.id, "m1");
        assert!(sched.try_start_next("channel:C0123456789", t0).is_none());

        // Independent owner-main lane CAN run concurrently!
        let owner = sched.try_start_next(OWNER_MAIN_LANE, t0).unwrap();
        assert_eq!(owner.id, "o1");

        // Completing m1 unlocks m2 in strict FIFO order.
        let done = sched.complete("channel:C0123456789", "m1").unwrap();
        assert_eq!(done.payload, "first");
        let second = sched
            .try_start_next("channel:C0123456789", t0 + Duration::from_secs(2))
            .unwrap();
        assert_eq!(second.id, "m2");
        assert_eq!(sched.queued_len("channel:C0123456789"), 0);
    }

    #[test]
    fn lane_scheduler_bounds_foreground_preemption_at_15s() {
        let t0 = Instant::now();
        let mut sched: LaneScheduler<&str> = LaneScheduler::new();

        // Owner turn U0 currently in-flight.
        sched.enqueue(OWNER_MAIN_LANE, "u0", TurnOrigin::User, "active", t0);
        assert_eq!(sched.try_start_next(OWNER_MAIN_LANE, t0).unwrap().id, "u0");

        // At t=1s an Internal turn arrives; at t=2s foreground User U1 arrives.
        sched.enqueue(
            OWNER_MAIN_LANE,
            "i1",
            TurnOrigin::Internal,
            "heartbeat",
            t0 + Duration::from_secs(1),
        );
        sched.enqueue(
            OWNER_MAIN_LANE,
            "u1",
            TurnOrigin::User,
            "owner-q1",
            t0 + Duration::from_secs(2),
        );

        // U0 completes at t=5s -> I1 has waited 4s (< 15s) -> U1 preempts I1!
        sched.complete(OWNER_MAIN_LANE, "u0");
        let picked = sched
            .try_start_next(OWNER_MAIN_LANE, t0 + Duration::from_secs(5))
            .unwrap();
        assert_eq!(
            picked.id, "u1",
            "User turn should preempt Internal waited < 15s"
        );

        // Another User turn U2 arrives at t=10s; U1 completes at t=15s (I1 waited 14s < 15s) -> U2 still preempts.
        sched.enqueue(
            OWNER_MAIN_LANE,
            "u2",
            TurnOrigin::User,
            "owner-q2",
            t0 + Duration::from_secs(10),
        );
        sched.complete(OWNER_MAIN_LANE, "u1");
        let picked2 = sched
            .try_start_next(OWNER_MAIN_LANE, t0 + Duration::from_secs(15))
            .unwrap();
        assert_eq!(
            picked2.id, "u2",
            "User turn should still preempt at 14s (< 15s)"
        );

        // User turn U3 arrives at t=15s; U2 completes at t=16s -> I1 has waited 15s (>= 15s)!
        // Anti-starvation MUST dispatch I1 next instead of letting U3 starve it forever.
        sched.enqueue(
            OWNER_MAIN_LANE,
            "u3",
            TurnOrigin::User,
            "owner-q3",
            t0 + Duration::from_secs(15),
        );
        sched.complete(OWNER_MAIN_LANE, "u2");
        let picked3 = sched
            .try_start_next(OWNER_MAIN_LANE, t0 + Duration::from_secs(16))
            .unwrap();
        assert_eq!(
            picked3.id, "i1",
            "Internal turn waited >= 15s MUST NOT be preempted again"
        );

        // After I1 finishes, U3 runs next.
        sched.complete(OWNER_MAIN_LANE, "i1");
        let picked4 = sched
            .try_start_next(OWNER_MAIN_LANE, t0 + Duration::from_secs(17))
            .unwrap();
        assert_eq!(picked4.id, "u3");
    }

    #[test]
    fn active_thread_tracker_enforces_ttl_capacity_and_deactivate() {
        let t0 = Instant::now();
        let mut tracker = ActiveThreadTracker::new(2, Duration::from_secs(60));

        tracker.mark_active("C0123456789", "1733000000.000100", t0);
        assert!(tracker.is_active("C0123456789", "1733000000.000100", t0));
        assert!(!tracker.is_active("C0123456789", "1733000000.000200", t0));

        // Capacity eviction (cap 2).
        tracker.mark_active(
            "C0123456789",
            "1733000000.000200",
            t0 + Duration::from_secs(1),
        );
        tracker.mark_active(
            "C0123456789",
            "1733000000.000300",
            t0 + Duration::from_secs(2),
        );
        assert_eq!(tracker.len(), 2);
        assert!(!tracker.is_active(
            "C0123456789",
            "1733000000.000100",
            t0 + Duration::from_secs(2)
        ));
        assert!(tracker.is_active(
            "C0123456789",
            "1733000000.000300",
            t0 + Duration::from_secs(2)
        ));

        // Deactivate removes immediately.
        assert!(tracker.deactivate("C0123456789", "1733000000.000200"));
        assert!(!tracker.is_active(
            "C0123456789",
            "1733000000.000200",
            t0 + Duration::from_secs(3)
        ));

        // TTL expiry.
        assert!(!tracker.is_active(
            "C0123456789",
            "1733000000.000300",
            t0 + Duration::from_secs(62)
        ));
        assert!(tracker.is_empty());
    }

    #[test]
    fn thread_command_parses_stop_approve_and_deny() {
        assert_eq!(ThreadCommand::parse("!stop"), Some(ThreadCommand::Stop));
        assert_eq!(ThreadCommand::parse("  !STOP  "), Some(ThreadCommand::Stop));
        assert_eq!(ThreadCommand::parse("!stop now"), None);

        assert_eq!(
            ThreadCommand::parse("!approve"),
            Some(ThreadCommand::Approve { ask_id: None })
        );
        assert_eq!(
            ThreadCommand::parse("  !APPROVE ask123  "),
            Some(ThreadCommand::Approve {
                ask_id: Some("ask123".into()),
            })
        );
        assert_eq!(
            ThreadCommand::parse("!deny"),
            Some(ThreadCommand::Deny { ask_id: None })
        );
        assert_eq!(
            ThreadCommand::parse("!Deny ask999"),
            Some(ThreadCommand::Deny {
                ask_id: Some("ask999".into()),
            })
        );
        assert_eq!(ThreadCommand::parse("approve ask123"), None);
        assert_eq!(ThreadCommand::parse("!unknown"), None);
        assert_eq!(ThreadCommand::parse("!approve a b"), None);
    }

    #[test]
    fn percent_command_parses_ascii_and_fullwidth_and_enforces_boundaries() {
        assert_eq!(PercentCommand::parse("%help"), Some(PercentCommand::Help));
        assert_eq!(PercentCommand::parse("％Help"), Some(PercentCommand::Help));
        assert_eq!(PercentCommand::parse("％？"), Some(PercentCommand::Help));
        assert_eq!(
            PercentCommand::parse("%status"),
            Some(PercentCommand::Status)
        );
        assert_eq!(PercentCommand::parse("%s"), Some(PercentCommand::Status));
        assert_eq!(PercentCommand::parse("%stop"), Some(PercentCommand::Stop));
        assert_eq!(PercentCommand::parse("%todos"), Some(PercentCommand::Todos));
        assert_eq!(PercentCommand::parse("%web"), Some(PercentCommand::Web));
        assert_eq!(PercentCommand::parse("%brief"), Some(PercentCommand::Brief));
        assert_eq!(
            PercentCommand::parse("%todo 补齐网关单测"),
            Some(PercentCommand::Todo("补齐网关单测".into()))
        );
        assert_eq!(
            PercentCommand::parse("％learn 回复一律结论先行"),
            Some(PercentCommand::Learn("回复一律结论先行".into()))
        );
        assert_eq!(
            PercentCommand::parse("%skills-upgrade"),
            Some(PercentCommand::SkillsUpgrade(String::new()))
        );
        assert_eq!(
            PercentCommand::parse("％skills-upgrade archify"),
            Some(PercentCommand::SkillsUpgrade("archify".into()))
        );
        assert_eq!(
            PercentCommand::parse("%skill-upgrade cloudflare"),
            Some(PercentCommand::SkillsUpgrade("cloudflare".into()))
        );
        assert!(PercentCommand::SkillsUpgrade(String::new()).is_owner_only());
        assert!(!PercentCommand::SkillsUpgrade(String::new()).is_fast_path());
        assert!(PercentCommand::SkillsUpgrade(String::new()).has_sensitive_output());
        assert_eq!(
            PercentCommand::parse("%runtime-upgrade"),
            Some(PercentCommand::RuntimeUpgrade(String::new()))
        );
        assert_eq!(
            PercentCommand::parse("％runtime-upgrade agy"),
            Some(PercentCommand::RuntimeUpgrade("agy".into()))
        );
        assert!(PercentCommand::RuntimeUpgrade(String::new()).is_owner_only());
        assert!(!PercentCommand::RuntimeUpgrade(String::new()).is_fast_path());
        assert!(PercentCommand::RuntimeUpgrade(String::new()).has_sensitive_output());
        assert_eq!(
            PercentCommand::parse("%check api-gateway"),
            Some(PercentCommand::Check("api-gateway".into()))
        );
        assert_eq!(
            PercentCommand::parse("%new ~/work/app fix retry"),
            Some(PercentCommand::New("~/work/app fix retry".into()))
        );

        // Mid-sentence percentages and bare prefix must never trigger.
        assert_eq!(PercentCommand::parse("完成了 50%"), None);
        assert_eq!(PercentCommand::parse("%"), None);
        assert_eq!(PercentCommand::parse("%unknown"), None);
        assert_eq!(PercentCommand::parse("%status extra"), None);

        // Policy flags
        assert!(!PercentCommand::Help.is_owner_only());
        assert!(PercentCommand::Status.is_owner_only());
        assert!(PercentCommand::Status.is_fast_path());
        assert!(PercentCommand::Status.has_sensitive_output());
        assert!(PercentCommand::Todo("x".into()).is_owner_only());
        assert!(!PercentCommand::Todo("x".into()).is_fast_path());
        assert!(!PercentCommand::Todo("x".into()).has_sensitive_output());
        assert!(PercentCommand::Learn("x".into()).is_owner_only());
        assert!(!PercentCommand::Learn("x".into()).has_sensitive_output());
        assert!(PercentCommand::Brief.has_sensitive_output());
    }
}
