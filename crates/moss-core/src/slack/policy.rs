//! Fail-Closed Slack authorization policy, outbound sanitization, and
//! `(channel_id, ts)` event deduplication.

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use crate::config::{is_valid_slack_channel_id, is_valid_slack_user_id, MossMode, SlackConfig};
use crate::slack::redact_text;

/// Slack conversation kind inferred from `channel_type` or ID prefix.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChannelKind {
    Dm,
    Mpim,
    Channel,
    Group,
    Unknown,
}

impl ChannelKind {
    pub fn from_event(channel_type: Option<&str>, channel_id: &str) -> Self {
        match channel_type {
            Some("im") => ChannelKind::Dm,
            Some("mpim") => ChannelKind::Mpim,
            Some("channel") => ChannelKind::Channel,
            Some("group") => ChannelKind::Group,
            _ => match channel_id.as_bytes().first() {
                Some(b'D') => ChannelKind::Dm,
                Some(b'C') => ChannelKind::Channel,
                Some(b'G') => ChannelKind::Group,
                _ => ChannelKind::Unknown,
            },
        }
    }
}

/// Normalized inbound Slack message / mention event for policy evaluation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InboundMessage {
    pub channel_id: String,
    pub channel_kind: ChannelKind,
    pub user_id: Option<String>,
    pub bot_id: Option<String>,
    pub subtype: Option<String>,
    pub ts: String,
    pub thread_ts: Option<String>,
    pub text: String,
    pub is_ext_shared_channel: bool,
    pub is_app_mention: bool,
}

/// Channel-level RBAC speaker role for Slack group/channel collaboration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChannelSpeakerRole {
    /// Configured Owner present in the channel (full channel authority).
    Owner,
    /// Authorized work collaborator (can collaborate on work matters; strict confidentiality on internals).
    Member,
    /// Read-only participant (can communicate and query bounded non-sensitive work data; cannot collaborate on writes/actions).
    Reviewer,
}

impl ChannelSpeakerRole {
    pub fn as_str(self) -> &'static str {
        match self {
            ChannelSpeakerRole::Owner => "owner",
            ChannelSpeakerRole::Member => "member",
            ChannelSpeakerRole::Reviewer => "reviewer",
        }
    }
}

/// Why an inbound Slack event was denied (Fail-Closed).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DenyReason {
    BotMessage,
    ExternalSharedChannel,
    DisallowedSubtype,
    NoValidOwner,
    InvalidSenderId,
    DmDisabled,
    NonOwnerDmBlocked,
    MentionRequired,
    UserNotAllowed,
    ChannelNotAllowed,
    ChannelOwnerAbsent,
}

/// Result of [`authorize_message`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthDecision {
    Allow { from_owner: bool },
    Deny(DenyReason),
}

impl AuthDecision {
    pub fn is_allowed(self) -> bool {
        matches!(self, AuthDecision::Allow { .. })
    }
}

/// Fail-Closed authorization gate for inbound Slack messages & mentions.
///
/// Delegates to [`authorize_message_in_context`] with `in_active_thread = false`.
pub fn authorize_message(
    cfg: &SlackConfig,
    bot_user_id: &str,
    moss_mode: MossMode,
    msg: &InboundMessage,
) -> AuthDecision {
    authorize_message_in_context(cfg, bot_user_id, moss_mode, msg, false)
}

/// Fail-Closed authorization gate for inbound Slack messages & mentions with
/// active-thread awareness.
///
/// Rules:
/// 1. Drops bot self-messages (`bot_id.is_some()`, `subtype == "bot_message"`,
///    or `user_id == bot_user_id`).
/// 2. Drops Slack Connect externally shared channels (`is_ext_shared_channel`).
/// 3. Drops non-user message subtypes (allows only `None`, `"file_share"`,
///    `"thread_broadcast"`).
/// 4. Denies ALL events if `cfg.owner_user_id` is empty or invalid.
/// 5. Requires sender `user_id` to be a valid Slack User ID (`U...`/`W...`).
/// 6. DM (`im`): requires `cfg.allow_dm == true` AND strictly `user == owner`
///    (non-owner DMs — even for `allowed_user_ids` — are always denied with
///    [`DenyReason::NonOwnerDmBlocked`]).
/// 7. Channel (`channel`/`group`): requires explicit `@Moss` mention (`is_app_mention`),
///    OR (`in_active_thread == true` AND `msg.thread_ts` is non-empty); AND ALWAYS requires
///    `cfg.allowed_channel_ids.contains(channel)` AND (`user == owner` OR
///    `cfg.allowed_user_ids.contains(user)`).
/// 8. Any other channel kind (`mpim`, `unknown`): denied fail-closed.
pub fn authorize_message_in_context(
    cfg: &SlackConfig,
    bot_user_id: &str,
    _moss_mode: MossMode,
    msg: &InboundMessage,
    in_active_thread: bool,
) -> AuthDecision {
    // 1. Drop bot / self messages (prevents echo loops).
    if msg.bot_id.is_some()
        || msg.subtype.as_deref() == Some("bot_message")
        || (!bot_user_id.is_empty() && msg.user_id.as_deref() == Some(bot_user_id))
    {
        return AuthDecision::Deny(DenyReason::BotMessage);
    }

    // 2. Drop external shared Slack Connect channels.
    if msg.is_ext_shared_channel {
        return AuthDecision::Deny(DenyReason::ExternalSharedChannel);
    }

    // 3. Only allow normal user messages, file_share, or thread_broadcast.
    if let Some(sub) = msg.subtype.as_deref() {
        if !matches!(sub, "file_share" | "thread_broadcast") {
            return AuthDecision::Deny(DenyReason::DisallowedSubtype);
        }
    }

    // 4. Owner must be configured and structurally valid (Fail-Closed).
    let Some(owner) = cfg
        .owner_user_id
        .as_deref()
        .map(str::trim)
        .filter(|id| is_valid_slack_user_id(id))
    else {
        return AuthDecision::Deny(DenyReason::NoValidOwner);
    };

    // 5. Sender must have a valid stable Slack User ID.
    let Some(sender) = msg
        .user_id
        .as_deref()
        .map(str::trim)
        .filter(|id| is_valid_slack_user_id(id))
    else {
        return AuthDecision::Deny(DenyReason::InvalidSenderId);
    };

    let from_owner = sender == owner;
    let user_allowed = from_owner || cfg.allowed_user_ids.iter().any(|id| id == sender);

    match msg.channel_kind {
        ChannelKind::Dm => {
            if !cfg.allow_dm {
                return AuthDecision::Deny(DenyReason::DmDisabled);
            }
            if !user_allowed {
                return AuthDecision::Deny(DenyReason::NonOwnerDmBlocked);
            }
            AuthDecision::Allow { from_owner }
        }
        ChannelKind::Channel | ChannelKind::Group => {
            let active_thread_followup = in_active_thread
                && msg
                    .thread_ts
                    .as_deref()
                    .map(str::trim)
                    .is_some_and(|ts| !ts.is_empty());
            if !msg.is_app_mention && !active_thread_followup {
                return AuthDecision::Deny(DenyReason::MentionRequired);
            }
            if !is_valid_slack_channel_id(&msg.channel_id)
                || !cfg.allowed_channel_ids.iter().any(|c| c == &msg.channel_id)
            {
                return AuthDecision::Deny(DenyReason::ChannelNotAllowed);
            }
            if !user_allowed {
                return AuthDecision::Deny(DenyReason::UserNotAllowed);
            }
            AuthDecision::Allow { from_owner }
        }
        ChannelKind::Mpim | ChannelKind::Unknown => {
            AuthDecision::Deny(DenyReason::ChannelNotAllowed)
        }
    }
}

/// Per-channel RBAC authorization for Slack `channel` / `group` messages:
///
/// 1. Same bot/ext-shared/subtype/owner/sender/mention-or-active-thread fail-closed checks.
/// 2. Requires BOTH `bot_is_member == true` AND `owner_in_channel == true` — if Owner is
///    absent from the channel, returns `Err(DenyReason::ChannelOwnerAbsent)` (absolute silence).
/// 3. Resolves speaker into one of 3 roles:
///    - `sender == owner` -> `Ok(ChannelSpeakerRole::Owner)`
///    - `role_members.contains(sender)` -> `Ok(ChannelSpeakerRole::Member)`
///    - `role_reviewers.contains(sender)` -> `Ok(ChannelSpeakerRole::Reviewer)`
///    - anyone else -> `Err(DenyReason::UserNotAllowed)` (absolute silence).
#[allow(clippy::too_many_arguments)]
pub fn authorize_channel_message_with_rbac(
    cfg: &SlackConfig,
    bot_user_id: &str,
    msg: &InboundMessage,
    in_active_thread: bool,
    bot_is_member: bool,
    owner_in_channel: bool,
    role_members: &[String],
    role_reviewers: &[String],
) -> Result<ChannelSpeakerRole, DenyReason> {
    if msg.bot_id.is_some()
        || msg.subtype.as_deref() == Some("bot_message")
        || (!bot_user_id.is_empty() && msg.user_id.as_deref() == Some(bot_user_id))
    {
        return Err(DenyReason::BotMessage);
    }
    if msg.is_ext_shared_channel {
        return Err(DenyReason::ExternalSharedChannel);
    }
    if let Some(sub) = msg.subtype.as_deref() {
        if !matches!(sub, "file_share" | "thread_broadcast") {
            return Err(DenyReason::DisallowedSubtype);
        }
    }
    let Some(owner) = cfg
        .owner_user_id
        .as_deref()
        .map(str::trim)
        .filter(|id| is_valid_slack_user_id(id))
    else {
        return Err(DenyReason::NoValidOwner);
    };
    let Some(sender) = msg
        .user_id
        .as_deref()
        .map(str::trim)
        .filter(|id| is_valid_slack_user_id(id))
    else {
        return Err(DenyReason::InvalidSenderId);
    };
    if !matches!(msg.channel_kind, ChannelKind::Channel | ChannelKind::Group)
        || !is_valid_slack_channel_id(&msg.channel_id)
    {
        return Err(DenyReason::ChannelNotAllowed);
    }
    let active_thread_followup = in_active_thread
        && msg
            .thread_ts
            .as_deref()
            .map(str::trim)
            .is_some_and(|ts| !ts.is_empty());
    if !msg.is_app_mention && !active_thread_followup {
        return Err(DenyReason::MentionRequired);
    }
    if !bot_is_member {
        return Err(DenyReason::ChannelNotAllowed);
    }
    if !owner_in_channel {
        return Err(DenyReason::ChannelOwnerAbsent);
    }
    if sender == owner {
        return Ok(ChannelSpeakerRole::Owner);
    }
    if role_members.iter().any(|u| u == sender) {
        return Ok(ChannelSpeakerRole::Member);
    }
    if role_reviewers.iter().any(|u| u == sender) {
        return Ok(ChannelSpeakerRole::Reviewer);
    }
    Err(DenyReason::UserNotAllowed)
}

/// Independent second gate for remote Host-mode commands:
/// requires `moss_mode == MossMode::Host && cfg.allow_host_commands && valid owner == user_id`.
pub fn can_run_host_command(cfg: &SlackConfig, moss_mode: MossMode, user_id: &str) -> bool {
    if moss_mode != MossMode::Host || !cfg.allow_host_commands {
        return false;
    }
    let Some(owner) = cfg
        .owner_user_id
        .as_deref()
        .map(str::trim)
        .filter(|id| is_valid_slack_user_id(id))
    else {
        return false;
    };
    owner == user_id.trim()
}

/// Only the bound Owner may answer interactive Block Kit asks/permissions.
pub fn authorize_ask_interaction(cfg: &SlackConfig, user_id: &str) -> bool {
    let Some(owner) = cfg
        .owner_user_id
        .as_deref()
        .map(str::trim)
        .filter(|id| is_valid_slack_user_id(id))
    else {
        return false;
    };
    owner == user_id.trim()
}

/// Default TTL for Socket Mode `envelope_id` deduplication (10 minutes).
pub const ENVELOPE_DEDUP_TTL: Duration = Duration::from_secs(600);
/// Default max entries for Socket Mode `envelope_id` deduplication.
pub const ENVELOPE_DEDUP_CAPACITY: usize = 4096;

/// Bounded TTL cache keyed on Socket Mode `envelope_id` that prevents
/// double-executing Slack retries across BOTH `events_api` and `interactive`
/// frames (Block Kit button clicks, approvals, Step-Up confirmations).
#[derive(Debug)]
pub struct EnvelopeDedup {
    capacity: usize,
    ttl: Duration,
    seen: HashMap<String, Instant>,
    order: VecDeque<String>,
}

impl Default for EnvelopeDedup {
    fn default() -> Self {
        Self::new(ENVELOPE_DEDUP_CAPACITY, ENVELOPE_DEDUP_TTL)
    }
}

impl EnvelopeDedup {
    pub fn new(capacity: usize, ttl: Duration) -> Self {
        Self {
            capacity: capacity.max(1),
            ttl,
            seen: HashMap::new(),
            order: VecDeque::new(),
        }
    }

    /// Returns `true` if `envelope_id` has NOT been seen within TTL (and records it).
    /// Returns `false` if it is a duplicate retry. Empty IDs are ignored (`true`).
    pub fn check_and_insert(&mut self, envelope_id: &str, now: Instant) -> bool {
        let id = envelope_id.trim();
        if id.is_empty() {
            return true;
        }
        self.evict_expired(now);
        if let Some(&recorded_at) = self.seen.get(id) {
            if now.saturating_duration_since(recorded_at) < self.ttl {
                return false;
            }
        }
        while self.seen.len() >= self.capacity {
            if let Some(oldest) = self.order.pop_front() {
                self.seen.remove(&oldest);
            } else {
                break;
            }
        }
        let key = id.to_string();
        self.seen.insert(key.clone(), now);
        self.order.push_back(key);
        true
    }

    pub fn len(&self) -> usize {
        self.seen.len()
    }

    pub fn is_empty(&self) -> bool {
        self.seen.is_empty()
    }

    fn evict_expired(&mut self, now: Instant) {
        while let Some(front) = self.order.front() {
            let expired = self
                .seen
                .get(front)
                .is_none_or(|&t| now.saturating_duration_since(t) >= self.ttl);
            if expired {
                if let Some(key) = self.order.pop_front() {
                    self.seen.remove(&key);
                }
            } else {
                break;
            }
        }
    }
}

/// Bounded TTL cache keyed on `(channel_id, ts)` that prevents double-handling
/// when Slack delivers both `app_mention` and `message.channels` for the same post,
/// paired with an independent bounded TTL [`EnvelopeDedup`] cache for Socket Mode
/// `envelope_id` retries on both `events_api` and `interactive` frames.
#[derive(Debug)]
pub struct EventDedup {
    capacity: usize,
    ttl: Duration,
    seen: HashMap<(String, String), Instant>,
    order: VecDeque<(String, String)>,
    envelopes: EnvelopeDedup,
}

impl Default for EventDedup {
    fn default() -> Self {
        Self::new(2000, Duration::from_secs(300))
    }
}

impl EventDedup {
    pub fn new(capacity: usize, ttl: Duration) -> Self {
        Self {
            capacity: capacity.max(1),
            ttl,
            seen: HashMap::new(),
            order: VecDeque::new(),
            envelopes: EnvelopeDedup::default(),
        }
    }

    /// Returns `true` if `envelope_id` has NOT been seen within TTL (and records it).
    /// Returns `false` if this Socket Mode envelope is a duplicate retry.
    pub fn check_and_insert_envelope(&mut self, envelope_id: &str, now: Instant) -> bool {
        self.envelopes.check_and_insert(envelope_id, now)
    }

    /// Returns `true` if `(channel_id, ts)` has NOT been seen within TTL (and records it).
    /// Returns `false` if it is a duplicate.
    pub fn check_and_insert(&mut self, channel_id: &str, ts: &str, now: Instant) -> bool {
        self.evict_expired(now);
        let key = (channel_id.to_string(), ts.to_string());
        if let Some(&recorded_at) = self.seen.get(&key) {
            if now.saturating_duration_since(recorded_at) < self.ttl {
                return false;
            }
        }
        while self.seen.len() >= self.capacity {
            if let Some(oldest) = self.order.pop_front() {
                self.seen.remove(&oldest);
            } else {
                break;
            }
        }
        self.seen.insert(key.clone(), now);
        self.order.push_back(key);
        true
    }

    pub fn len(&self) -> usize {
        self.seen.len()
    }

    pub fn is_empty(&self) -> bool {
        self.seen.is_empty()
    }

    fn evict_expired(&mut self, now: Instant) {
        while let Some(front) = self.order.front() {
            let expired = self
                .seen
                .get(front)
                .is_none_or(|&t| now.saturating_duration_since(t) >= self.ttl);
            if expired {
                if let Some(key) = self.order.pop_front() {
                    self.seen.remove(&key);
                }
            } else {
                break;
            }
        }
    }
}

/// Sanitize outbound Slack text: redact credentials and neutralize broadcast mentions
/// (both bare `<!here>` / `<!channel>` / `<!everyone>` and pipe-labeled `<!here|...>` forms).
pub fn sanitize_outbound(text: &str) -> String {
    let redacted = redact_text(text);
    neutralize_broadcast_mentions(&redacted)
}

fn neutralize_broadcast_mentions(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;

    while let Some(start) = rest.find("<!") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        if let Some(end) = after.find('>') {
            let inner = &after[..end];
            let tag = inner.split_once('|').map_or(inner, |(head, _)| head);
            let replacement = if tag.eq_ignore_ascii_case("here") {
                Some("`@here`")
            } else if tag.eq_ignore_ascii_case("channel") {
                Some("`@channel`")
            } else if tag.eq_ignore_ascii_case("everyone") {
                Some("`@everyone`")
            } else {
                None
            };
            if let Some(rep) = replacement {
                out.push_str(rep);
                rest = &after[end + 1..];
                continue;
            }
        }
        out.push_str("<!");
        rest = after;
    }

    out.push_str(rest);
    out
}

/// Strip leading `<@BOT_ID>` mention prefix from channel text so Moss receives clean prose.
pub fn strip_bot_mention(text: &str, bot_user_id: &str) -> String {
    let tag = format!("<@{bot_user_id}>");
    text.replace(&tag, "").trim().to_string()
}

/// Redact internal host topology leakage before posting outbound text to shared
/// Slack group channels (Plane B confidentiality defense-in-depth):
/// - Local absolute user paths (`/Users/<segment>...`, `/home/<segment>...`) -> `[internal-path]`
/// - 26-char Crockford Base32 ULID slot IDs (`01[0-9A-HJKMNP-TV-Z]{24}`, standalone or prefixed by `slot`) -> `[internal-id]`
/// - Tailscale CGNAT IPs (`100.64.0.0/10`, i.e. `100.64..=127.x.y`) -> `[internal-host]`
pub fn scrub_channel_leakage(text: &str) -> String {
    let step1 = scrub_local_user_paths(text);
    let step2 = scrub_ulid_slot_ids(&step1);
    scrub_tailscale_ips(&step2)
}

fn is_path_boundary_char(c: char) -> bool {
    c.is_whitespace()
        || matches!(
            c,
            '"' | '\''
                | '`'
                | '<'
                | '>'
                | '('
                | ')'
                | '['
                | ']'
                | '{'
                | '}'
                | ','
                | ';'
                | '，'
                | '。'
                | '、'
                | '；'
                | '：'
                | '（'
                | '）'
                | '【'
                | '】'
                | '《'
                | '》'
                | '「'
                | '」'
        )
}

fn scrub_local_user_paths(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        let rest = &input[i..];
        let matched_prefix = if rest.starts_with("/Users/") {
            Some("/Users/".len())
        } else if rest.starts_with("/home/") {
            Some("/home/".len())
        } else {
            None
        };
        if let Some(prefix_len) = matched_prefix {
            let prev_ok = if i == 0 {
                true
            } else {
                input[..i]
                    .chars()
                    .next_back()
                    .is_none_or(|c| !c.is_ascii_alphanumeric() && c != '-' && c != '_')
            };
            let after_prefix = &rest[prefix_len..];
            let has_segment = after_prefix
                .chars()
                .next()
                .is_some_and(|c| !is_path_boundary_char(c) && c != '/');
            if prev_ok && has_segment {
                let mut end = prefix_len;
                for (offset, ch) in after_prefix.char_indices() {
                    if is_path_boundary_char(ch) {
                        break;
                    }
                    end = prefix_len + offset + ch.len_utf8();
                }
                // Trim trailing sentence punctuation (e.g. `.` or `:` at end of a sentence).
                while end > prefix_len {
                    let tail = &rest[..end];
                    if let Some(last) = tail.chars().next_back() {
                        if matches!(last, '.' | ':' | '!' | '?') {
                            end -= last.len_utf8();
                            continue;
                        }
                    }
                    break;
                }
                out.push_str("[internal-path]");
                i += end;
                continue;
            }
        }
        let ch = rest.chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn is_crockford_upper(b: u8) -> bool {
    matches!(
        b,
        b'0'..=b'9' | b'A'..=b'H' | b'J'..=b'K' | b'M'..=b'N' | b'P'..=b'T' | b'V'..=b'Z'
    )
}

fn scrub_ulid_slot_ids(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if i + 26 <= bytes.len() && bytes[i] == b'0' && bytes[i + 1] == b'1' {
            let all_crockford = bytes[i + 2..i + 26].iter().all(|&b| is_crockford_upper(b));
            if all_crockford {
                let left_ok = i == 0
                    || !bytes[i - 1].is_ascii_alphanumeric()
                    || (i >= 4 && input[i - 4..i].eq_ignore_ascii_case("slot"));
                let right_ok = i + 26 == bytes.len() || !bytes[i + 26].is_ascii_alphanumeric();
                if left_ok && right_ok {
                    out.push_str("[internal-id]");
                    i += 26;
                    continue;
                }
            }
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn parse_tailscale_ip_at(bytes: &[u8], start: usize) -> Option<usize> {
    if !bytes[start..].starts_with(b"100.") {
        return None;
    }
    if start > 0 && (bytes[start - 1].is_ascii_digit() || bytes[start - 1] == b'.') {
        return None;
    }
    let mut pos = start + 4;
    let mut octets = [0u16; 3];
    for (idx, slot) in octets.iter_mut().enumerate() {
        let mut digits = 0usize;
        let mut val = 0u16;
        while pos < bytes.len() && bytes[pos].is_ascii_digit() && digits < 3 {
            val = val * 10 + u16::from(bytes[pos] - b'0');
            pos += 1;
            digits += 1;
        }
        if digits == 0 || val > 255 {
            return None;
        }
        // Reject extra digits in an octet (e.g. `100.64.1.2345`).
        if pos < bytes.len() && bytes[pos].is_ascii_digit() {
            return None;
        }
        *slot = val;
        if idx < 2 {
            if pos >= bytes.len() || bytes[pos] != b'.' {
                return None;
            }
            pos += 1;
        }
    }
    // Tailscale CGNAT range: 100.64.0.0/10 -> second octet in 64..=127.
    if !(64..=127).contains(&octets[0]) {
        return None;
    }
    if pos < bytes.len()
        && (bytes[pos].is_ascii_digit()
            || (bytes[pos] == b'.' && pos + 1 < bytes.len() && bytes[pos + 1].is_ascii_digit()))
    {
        return None;
    }
    Some(pos - start)
}

fn scrub_tailscale_ips(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'1' {
            if let Some(len) = parse_tailscale_ip_at(bytes, i) {
                out.push_str("[internal-host]");
                i += len;
                continue;
            }
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dm_msg(user: &str) -> InboundMessage {
        InboundMessage {
            channel_id: "D0123456789".into(),
            channel_kind: ChannelKind::Dm,
            user_id: Some(user.into()),
            bot_id: None,
            subtype: None,
            ts: "1700000000.000100".into(),
            thread_ts: None,
            text: "hello moss".into(),
            is_ext_shared_channel: false,
            is_app_mention: false,
        }
    }

    fn chan_msg(channel: &str, user: &str) -> InboundMessage {
        InboundMessage {
            channel_id: channel.into(),
            channel_kind: ChannelKind::Channel,
            user_id: Some(user.into()),
            bot_id: None,
            subtype: None,
            ts: "1700000000.000200".into(),
            thread_ts: None,
            text: "<@U0BOT12345> status".into(),
            is_ext_shared_channel: false,
            is_app_mention: true,
        }
    }

    #[test]
    fn slack_policy_is_fail_closed_and_deduplicates_events() {
        let bot_id = "U0BOT12345";
        let owner = "U0123456789";
        let peer = "U0999999999";
        let stranger = "U0888888888";

        // 1. Empty owner_user_id fails closed for everything.
        let empty_cfg = SlackConfig::default();
        assert_eq!(
            authorize_message(&empty_cfg, bot_id, MossMode::Steward, &dm_msg(owner)),
            AuthDecision::Deny(DenyReason::NoValidOwner)
        );
        assert!(!authorize_ask_interaction(&empty_cfg, owner));
        assert!(!can_run_host_command(&empty_cfg, MossMode::Host, owner));

        // 2. Valid owner configured, default allow_dm = true.
        let mut cfg = SlackConfig {
            enabled: true,
            owner_user_id: Some(owner.into()),
            allow_dm: true,
            allowed_user_ids: vec![peer.into()],
            allowed_channel_ids: vec!["C0123456789".into()],
            allow_host_commands: false,
            ..SlackConfig::default()
        };

        // Bot self-messages are always dropped.
        let mut bot_msg = dm_msg(bot_id);
        assert_eq!(
            authorize_message(&cfg, bot_id, MossMode::Steward, &bot_msg),
            AuthDecision::Deny(DenyReason::BotMessage)
        );
        bot_msg.user_id = Some(owner.into());
        bot_msg.bot_id = Some("B012345678".into());
        assert_eq!(
            authorize_message(&cfg, bot_id, MossMode::Steward, &bot_msg),
            AuthDecision::Deny(DenyReason::BotMessage)
        );
        bot_msg.bot_id = None;
        bot_msg.subtype = Some("bot_message".into());
        assert_eq!(
            authorize_message(&cfg, bot_id, MossMode::Steward, &bot_msg),
            AuthDecision::Deny(DenyReason::BotMessage)
        );

        // External shared channels are dropped.
        let mut ext = chan_msg("C0123456789", owner);
        ext.is_ext_shared_channel = true;
        assert_eq!(
            authorize_message(&cfg, bot_id, MossMode::Steward, &ext),
            AuthDecision::Deny(DenyReason::ExternalSharedChannel)
        );

        // DM policy ("允许私信的成员"): Owner is always allowed (`from_owner: true`),
        // explicitly allowlisted DM members are allowed (`from_owner: false`, routed to Plane B),
        // and non-allowlisted strangers are denied with `NonOwnerDmBlocked`.
        assert_eq!(
            authorize_message(&cfg, bot_id, MossMode::Steward, &dm_msg(owner)),
            AuthDecision::Allow { from_owner: true }
        );
        assert_eq!(
            authorize_message(&cfg, bot_id, MossMode::Steward, &dm_msg(peer)),
            AuthDecision::Allow { from_owner: false }
        );
        assert_eq!(
            authorize_message(&cfg, bot_id, MossMode::Steward, &dm_msg(stranger)),
            AuthDecision::Deny(DenyReason::NonOwnerDmBlocked)
        );
        // When `allowed_user_ids` is empty, ONLY Owner may DM.
        let mut owner_only_dm_cfg = cfg.clone();
        owner_only_dm_cfg.allowed_user_ids.clear();
        assert_eq!(
            authorize_message(&owner_only_dm_cfg, bot_id, MossMode::Steward, &dm_msg(peer)),
            AuthDecision::Deny(DenyReason::NonOwnerDmBlocked)
        );

        // Disabling allow_dm blocks even Owner DM.
        cfg.allow_dm = false;
        assert_eq!(
            authorize_message(&cfg, bot_id, MossMode::Steward, &dm_msg(owner)),
            AuthDecision::Deny(DenyReason::DmDisabled)
        );
        cfg.allow_dm = true;

        // Channel requires explicit @Moss mention AND channel allowlist AND user allowlist.
        let mut unmentioned = chan_msg("C0123456789", owner);
        unmentioned.is_app_mention = false;
        assert_eq!(
            authorize_message(&cfg, bot_id, MossMode::Steward, &unmentioned),
            AuthDecision::Deny(DenyReason::MentionRequired)
        );
        let mut unmentioned_group = unmentioned.clone();
        unmentioned_group.channel_id = "G0123456789".into();
        unmentioned_group.channel_kind = ChannelKind::Group;
        assert_eq!(
            authorize_message(&cfg, bot_id, MossMode::Steward, &unmentioned_group),
            AuthDecision::Deny(DenyReason::MentionRequired)
        );
        assert_eq!(
            authorize_message(
                &cfg,
                bot_id,
                MossMode::Steward,
                &chan_msg("C0123456789", owner)
            ),
            AuthDecision::Allow { from_owner: true }
        );
        assert_eq!(
            authorize_message(
                &cfg,
                bot_id,
                MossMode::Steward,
                &chan_msg("C0999999999", owner)
            ),
            AuthDecision::Deny(DenyReason::ChannelNotAllowed)
        );
        assert_eq!(
            authorize_message(
                &cfg,
                bot_id,
                MossMode::Steward,
                &chan_msg("C0123456789", stranger)
            ),
            AuthDecision::Deny(DenyReason::UserNotAllowed)
        );

        // Host commands require Host mode + allow_host_commands + Owner.
        assert!(!can_run_host_command(&cfg, MossMode::Host, owner));
        cfg.allow_host_commands = true;
        assert!(can_run_host_command(&cfg, MossMode::Host, owner));
        assert!(!can_run_host_command(&cfg, MossMode::Steward, owner));
        assert!(!can_run_host_command(&cfg, MossMode::Host, peer));
        assert!(!can_run_host_command(&cfg, MossMode::Host, stranger));

        // Interactive ask authorization: strictly Owner only.
        assert!(authorize_ask_interaction(&cfg, owner));
        assert!(!authorize_ask_interaction(&cfg, peer));
        assert!(!authorize_ask_interaction(&cfg, stranger));

        // EventDedup: deduplicates (channel, ts), respects TTL and capacity.
        let mut dedup = EventDedup::new(2, Duration::from_secs(60));
        let t0 = Instant::now();
        assert!(dedup.check_and_insert("C0123456789", "1700000000.0001", t0));
        assert!(!dedup.check_and_insert("C0123456789", "1700000000.0001", t0));
        assert!(dedup.check_and_insert("C0123456789", "1700000000.0002", t0));
        // Capacity 2: inserting 3rd evicts oldest.
        assert!(dedup.check_and_insert("C0123456789", "1700000000.0003", t0));
        assert_eq!(dedup.len(), 2);
        assert!(dedup.check_and_insert("C0123456789", "1700000000.0001", t0));
        // After TTL expires, same key is accepted again.
        let t1 = t0 + Duration::from_secs(61);
        assert!(dedup.check_and_insert("C0123456789", "1700000000.0001", t1));
    }

    #[test]
    fn outbound_sanitizer_redacts_secrets_and_neutralizes_broadcasts() {
        let out = sanitize_outbound(concat!(
            "<!here> token xox",
            "b-1234567890-abcdef123456 <!channel>"
        ));
        assert!(!out.contains("xoxb-"), "{out}");
        assert!(!out.contains("<!here>"), "{out}");
        assert!(!out.contains("<!channel>"), "{out}");
        assert!(out.contains("[REDACTED]"), "{out}");

        // Pipe-labeled broadcast mentions must also be neutralized, while unrelated special
        // tags (`<!date^...>`, `<!subteam^...>`) stay intact.
        let piped = sanitize_outbound(
            "Ping <!here|here> and <!channel|channel> and <!everyone|everyone> and <!HERE|@here> on <!date^1700000000^{date}|2023-11-14>",
        );
        assert!(!piped.contains("<!here"), "{piped}");
        assert!(!piped.contains("<!channel"), "{piped}");
        assert!(!piped.contains("<!everyone"), "{piped}");
        assert!(!piped.contains("<!HERE"), "{piped}");
        assert!(piped.contains("`@here`"), "{piped}");
        assert!(piped.contains("`@channel`"), "{piped}");
        assert!(piped.contains("`@everyone`"), "{piped}");
        assert!(
            piped.contains("<!date^1700000000^{date}|2023-11-14>"),
            "non-broadcast Slack tags must remain intact: {piped}"
        );
    }

    #[test]
    fn active_thread_allows_followup_without_mention_while_staying_fail_closed() {
        let bot_id = "U0BOT12345";
        let owner = "U0123456789";
        let peer = "U0222222222";
        let stranger = "U0888888888";

        let cfg = SlackConfig {
            enabled: true,
            owner_user_id: Some(owner.into()),
            allow_dm: true,
            allowed_user_ids: vec![peer.into()],
            allowed_channel_ids: vec!["C0123456789".into(), "G0123456789".into()],
            ..SlackConfig::default()
        };

        let mut followup = chan_msg("C0123456789", peer);
        followup.is_app_mention = false;
        followup.thread_ts = Some("1700000000.000100".into());
        followup.text = "follow up question".into();

        // Inactive thread still requires @mention.
        assert_eq!(
            authorize_message_in_context(&cfg, bot_id, MossMode::Steward, &followup, false),
            AuthDecision::Deny(DenyReason::MentionRequired)
        );
        // Active thread allows non-mention follow-up in whitelisted channel for allowed user / Owner.
        assert_eq!(
            authorize_message_in_context(&cfg, bot_id, MossMode::Steward, &followup, true),
            AuthDecision::Allow { from_owner: false }
        );
        let mut owner_group = followup.clone();
        owner_group.channel_id = "G0123456789".into();
        owner_group.channel_kind = ChannelKind::Group;
        owner_group.user_id = Some(owner.into());
        assert_eq!(
            authorize_message_in_context(&cfg, bot_id, MossMode::Steward, &owner_group, true),
            AuthDecision::Allow { from_owner: true }
        );

        // Top-level message (thread_ts == None) MUST still require @mention even if flag is true.
        let mut top_level = followup.clone();
        top_level.thread_ts = None;
        assert_eq!(
            authorize_message_in_context(&cfg, bot_id, MossMode::Steward, &top_level, true),
            AuthDecision::Deny(DenyReason::MentionRequired)
        );

        // Unknown channel stays Fail-Closed.
        let mut unknown_ch = followup.clone();
        unknown_ch.channel_id = "C0999999999".into();
        assert_eq!(
            authorize_message_in_context(&cfg, bot_id, MossMode::Steward, &unknown_ch, true),
            AuthDecision::Deny(DenyReason::ChannelNotAllowed)
        );

        // Stranger stays Fail-Closed.
        let mut stranger_msg = followup.clone();
        stranger_msg.user_id = Some(stranger.into());
        assert_eq!(
            authorize_message_in_context(&cfg, bot_id, MossMode::Steward, &stranger_msg, true),
            AuthDecision::Deny(DenyReason::UserNotAllowed)
        );

        // Bot message stays Fail-Closed.
        let mut bot_msg = followup.clone();
        bot_msg.bot_id = Some("B012345678".into());
        assert_eq!(
            authorize_message_in_context(&cfg, bot_id, MossMode::Steward, &bot_msg, true),
            AuthDecision::Deny(DenyReason::BotMessage)
        );

        // External shared channel stays Fail-Closed.
        let mut ext_msg = followup.clone();
        ext_msg.is_ext_shared_channel = true;
        assert_eq!(
            authorize_message_in_context(&cfg, bot_id, MossMode::Steward, &ext_msg, true),
            AuthDecision::Deny(DenyReason::ExternalSharedChannel)
        );

        // MPIM stays Fail-Closed.
        let mut mpim_msg = followup;
        mpim_msg.channel_kind = ChannelKind::Mpim;
        assert_eq!(
            authorize_message_in_context(&cfg, bot_id, MossMode::Steward, &mpim_msg, true),
            AuthDecision::Deny(DenyReason::ChannelNotAllowed)
        );
    }

    #[test]
    fn scrub_channel_leakage_redacts_paths_ulids_and_tailscale_ips() {
        let sample = "Checked /Users/alice/work/cc-moss/src/main.rs and /home/bob/.config/app. \
                      Slot 01JTEST1234567890ABCDEFGHJ (slot01JTEST1234567890ABCDEFGHK) on 100.64.12.34 and 100.127.0.9.";
        let scrubbed = scrub_channel_leakage(sample);
        assert!(!scrubbed.contains("/Users/alice"), "{scrubbed}");
        assert!(!scrubbed.contains("/home/bob"), "{scrubbed}");
        assert!(
            !scrubbed.contains("01JTEST1234567890ABCDEFGHJ"),
            "{scrubbed}"
        );
        assert!(
            !scrubbed.contains("01JTEST1234567890ABCDEFGHK"),
            "{scrubbed}"
        );
        assert!(!scrubbed.contains("100.64.12.34"), "{scrubbed}");
        assert!(!scrubbed.contains("100.127.0.9"), "{scrubbed}");
        assert!(scrubbed.contains("[internal-path]"), "{scrubbed}");
        assert!(scrubbed.contains("[internal-id]"), "{scrubbed}");
        assert!(scrubbed.contains("[internal-host]"), "{scrubbed}");

        // Non-internal URLs, non-CGNAT IPs, and normal prose remain intact.
        let benign = "Docs at https://example.com/home/guide, public 100.63.1.1 and 100.128.0.1, ver 1.100.64.1.2.";
        assert_eq!(scrub_channel_leakage(benign), benign);
    }

    #[test]
    fn channel_rbac_requires_bot_and_owner_and_enforces_three_roles_silently() {
        let bot_id = "U0BOT12345";
        let owner = "U0123456789";
        let member = "U0222222222";
        let reviewer = "U0333333333";
        let stranger = "U0888888888";

        let cfg = SlackConfig {
            enabled: true,
            owner_user_id: Some(owner.into()),
            allow_dm: true,
            ..SlackConfig::default()
        };
        let role_members = vec![member.to_string()];
        let role_reviewers = vec![reviewer.to_string()];

        // 1. Bot not in channel -> ChannelNotAllowed (absolute silence).
        assert_eq!(
            authorize_channel_message_with_rbac(
                &cfg,
                bot_id,
                &chan_msg("C0123456789", owner),
                false,
                false,
                true,
                &role_members,
                &role_reviewers,
            ),
            Err(DenyReason::ChannelNotAllowed)
        );

        // 2. Owner absent from channel -> ChannelOwnerAbsent (absolute silence even for assigned member).
        assert_eq!(
            authorize_channel_message_with_rbac(
                &cfg,
                bot_id,
                &chan_msg("C0123456789", member),
                false,
                true,
                false,
                &role_members,
                &role_reviewers,
            ),
            Err(DenyReason::ChannelOwnerAbsent)
        );

        // 3. Both bot and Owner present -> 3 roles resolved accurately.
        assert_eq!(
            authorize_channel_message_with_rbac(
                &cfg,
                bot_id,
                &chan_msg("C0123456789", owner),
                false,
                true,
                true,
                &role_members,
                &role_reviewers,
            ),
            Ok(ChannelSpeakerRole::Owner)
        );
        assert_eq!(
            authorize_channel_message_with_rbac(
                &cfg,
                bot_id,
                &chan_msg("C0123456789", member),
                false,
                true,
                true,
                &role_members,
                &role_reviewers,
            ),
            Ok(ChannelSpeakerRole::Member)
        );
        assert_eq!(
            authorize_channel_message_with_rbac(
                &cfg,
                bot_id,
                &chan_msg("C0123456789", reviewer),
                false,
                true,
                true,
                &role_members,
                &role_reviewers,
            ),
            Ok(ChannelSpeakerRole::Reviewer)
        );

        // 4. Unassigned user -> UserNotAllowed (absolute silence).
        assert_eq!(
            authorize_channel_message_with_rbac(
                &cfg,
                bot_id,
                &chan_msg("C0123456789", stranger),
                false,
                true,
                true,
                &role_members,
                &role_reviewers,
            ),
            Err(DenyReason::UserNotAllowed)
        );
    }

    #[test]
    fn envelope_dedup_enforces_ttl_and_capacity_bounds() {
        let t0 = Instant::now();
        let mut dedup = EnvelopeDedup::new(2, Duration::from_secs(300));
        assert!(dedup.is_empty());

        // First delivery allowed; immediate retry dropped.
        assert!(dedup.check_and_insert("env-1", t0));
        assert!(!dedup.check_and_insert("env-1", t0 + Duration::from_secs(5)));
        assert_eq!(dedup.len(), 1);

        // Second & third unique IDs evict oldest when exceeding capacity 2.
        assert!(dedup.check_and_insert("env-2", t0 + Duration::from_secs(10)));
        assert!(dedup.check_and_insert("env-3", t0 + Duration::from_secs(20)));
        assert_eq!(dedup.len(), 2);
        // env-1 was evicted by capacity cap; env-2 & env-3 still deduplicated.
        assert!(!dedup.check_and_insert("env-2", t0 + Duration::from_secs(30)));
        assert!(!dedup.check_and_insert("env-3", t0 + Duration::from_secs(30)));

        // After TTL expires, env-3 is accepted again.
        assert!(dedup.check_and_insert("env-3", t0 + Duration::from_secs(350)));
    }
}
