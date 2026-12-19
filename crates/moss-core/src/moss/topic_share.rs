//! `moss::topic_share`: Deterministic cross-Topic proactive value-sharing guardrails,
//! active joined-Topic discovery, and atomic per-channel cooldown persistence.
//!
//! Enforces 3 hard guardrails before any proactive share may enter a Slack Topic channel:
//! 1. **Strict Channel Isolation & Content Validation**: `channel_id` must be a valid
//!    `C`/`G` Slack channel present in `active_joined_topics` (never `D...` Owner DM,
//!    never unjoined/archived); `message` must be non-empty, <= 360 chars, free of
//!    broadcast mentions (`<!channel>`, `<!here>`, `<!everyone>`, `<!subteam...>`),
//!    free of internal leaks or private-notes markers, and free of robotic bullet lists.
//! 2. **24h Per-Channel Cooldown + Target Colleague Work-Hours Timezone Gate**: enforces
//!    a 24-hour per-channel cooldown persisted atomically (`O_NOFOLLOW`, `0o600`) at
//!    `<state>/daemon/topic-proactive-cooldown.json`, and rejects when any mentioned
//!    colleague's local hour falls outside `[9, 21)` (09:00–20:59) or when host quiet
//!    hours are active and no colleague timezone offset is known.
//! 3. **Precision `@mention` Enforcement**: filters `mention_uids` strictly to verified
//!    Slack UIDs (`U`/`W` prefix, len >= 9, ASCII alphanumeric) present in `topic.members`,
//!    deduplicates, caps to at most 2 mentions, rejects hallucinated inline `<@UID>` tags,
//!    and formats missing `<@UID>` prefixes cleanly without duplication.

use std::collections::{HashMap, HashSet};
use std::fs::OpenOptions;
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::brain::channels::get_channel_meta;
use crate::brain::contacts::{infer_tz_offset_secs, list_contacts, ContactCard};
use crate::brain::CallerScope;
use crate::daemon::Paths as DaemonPaths;
use crate::fs_atomic::write_atomic_private;
use crate::moss;
use crate::moss::dream::{contains_internal_leak, sanitize_dream_snippet};
use crate::slack;

/// Per-channel cooldown between proactive value-sharing posts (24 hours).
pub const TOPIC_PROACTIVE_COOLDOWN_MS: i64 = 24 * 60 * 60 * 1000;

/// Maximum Unicode character length allowed for a proactive Topic share message body.
pub const TOPIC_SHARE_MAX_CHARS: usize = 360;

/// Maximum number of verified colleagues mentioned in a single proactive Topic share.
pub const TOPIC_SHARE_MAX_MENTIONS: usize = 2;

/// Inclusive daytime work-hours start (09:00 local).
pub const WORK_HOURS_START: u8 = 9;

/// Exclusive daytime work-hours end (21:00 local -> allows 09:00..=20:59).
pub const WORK_HOURS_END: u8 = 21;

/// Filename under `<state>/daemon/` persisting per-channel proactive share timestamps.
pub const TOPIC_COOLDOWN_FILE: &str = "topic-proactive-cooldown.json";

/// Maximum file size read from `topic-proactive-cooldown.json` (256 KiB).
const MAX_COOLDOWN_FILE_BYTES: u64 = 256 * 1024;

/// Maximum active topics included in a Dream evidence bundle.
const MAX_ACTIVE_TOPICS: usize = 12;

/// Maximum members attached per active topic in a Dream evidence bundle.
const MAX_MEMBERS_PER_TOPIC: usize = 16;

/// Private/internal markers forbidden in outbound Topic shares in addition to
/// [`contains_internal_leak`].
const EXTRA_TOPIC_LEAK_MARKERS: &[&str] = &[
    "private notes",
    "private_notes",
    "owner-private",
    "owner_private",
    "memory.md",
    "dream-notes.md",
    "heartbeat.md",
    "contacts/",
];

/// Verified colleague entry inside an active joined Topic channel.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DreamTopicMember {
    pub uid: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tz_offset_secs: Option<i32>,
}

/// Active joined Slack Topic channel metadata provided to Dream & autonomous maintenance.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DreamTopicContext {
    pub channel_id: String,
    pub channel_name: String,
    #[serde(default)]
    pub topic_purpose: String,
    #[serde(default)]
    pub members: Vec<DreamTopicMember>,
}

/// Proposed proactive value-sharing post targeting a single Topic channel.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DreamTopicShare {
    pub channel_id: String,
    #[serde(default)]
    pub mention_uids: Vec<String>,
    pub message: String,
}

/// Clock & quiet-hours context for evaluating [`evaluate_topic_share`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TopicShareGateContext {
    pub now_ms: i64,
    pub fallback_local_hour: u8,
    pub host_quiet_hours_active: bool,
}

/// Deterministic decision produced by [`evaluate_topic_share`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TopicShareDecision {
    Allow {
        channel_id: String,
        verified_mentions: Vec<String>,
        formatted_message: String,
    },
    Reject {
        reason: String,
    },
}

/// Persisted per-channel cooldown map (`channel_id -> last_shared_at_ms`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TopicProactiveCooldownData {
    pub last_shared_at_ms: HashMap<String, i64>,
}

/// Atomic (`O_NOFOLLOW`, `0o600`) store for `<state>/daemon/topic-proactive-cooldown.json`.
pub struct TopicProactiveCooldownStore {
    path: PathBuf,
}

impl TopicProactiveCooldownStore {
    pub fn new(state_dir: &Path) -> Self {
        Self {
            path: DaemonPaths::new(state_dir).dir.join(TOPIC_COOLDOWN_FILE),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Read persisted cooldown state safely (`O_NOFOLLOW`, refusing symlinks).
    pub fn load(&self) -> TopicProactiveCooldownData {
        let Ok(meta) = std::fs::symlink_metadata(&self.path) else {
            return TopicProactiveCooldownData::default();
        };
        if meta.file_type().is_symlink() || !meta.file_type().is_file() {
            return TopicProactiveCooldownData::default();
        }
        let Ok(file) = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(&self.path)
        else {
            return TopicProactiveCooldownData::default();
        };
        let mut buf = Vec::new();
        if file
            .take(MAX_COOLDOWN_FILE_BYTES)
            .read_to_end(&mut buf)
            .is_err()
        {
            return TopicProactiveCooldownData::default();
        }
        serde_json::from_slice(&buf).unwrap_or_default()
    }

    /// Persist cooldown state atomically with `O_NOFOLLOW`, `0o600`, `fsync`, and rename.
    pub fn save(&self, data: &TopicProactiveCooldownData) -> Result<()> {
        let mut bytes = serde_json::to_vec_pretty(data)?;
        bytes.push(b'\n');
        write_atomic_private(&self.path, &bytes)
            .with_context(|| format!("failed to write {}", self.path.display()))
    }

    /// Record a delivered proactive share timestamp for `channel_id` atomically.
    pub fn record_shared(&self, channel_id: &str, now_ms: i64) -> Result<()> {
        let mut data = self.load();
        data.last_shared_at_ms
            .insert(channel_id.to_string(), now_ms);
        self.save(&data)
    }
}

/// Returns `true` when `raw` is a valid Slack Topic channel ID (`C...` or `G...`,
/// length 9..=24, ASCII alphanumeric). Strictly rejects `D...` direct messages.
pub fn is_valid_topic_channel_id(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    bytes.len() >= 9
        && bytes.len() <= 24
        && matches!(bytes[0], b'C' | b'G')
        && bytes[1..].iter().all(u8::is_ascii_alphanumeric)
}

/// Returns `true` when `raw` is a valid Slack user ID (`U...` or `W...`,
/// length 9..=24, ASCII alphanumeric).
pub fn is_valid_slack_uid(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    bytes.len() >= 9
        && bytes.len() <= 24
        && matches!(bytes[0], b'U' | b'W')
        && bytes[1..].iter().all(u8::is_ascii_alphanumeric)
}

/// Compute local hour (`0..=23`) at `now_ms` for a UTC offset in seconds.
pub fn local_hour_for_offset(now_ms: i64, tz_offset_secs: i32) -> u8 {
    let local_secs = now_ms
        .div_euclid(1_000)
        .saturating_add(i64::from(tz_offset_secs));
    let secs_in_day = local_secs.rem_euclid(86_400);
    (secs_in_day / 3_600) as u8
}

fn contains_broadcast_mention(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("<!channel")
        || lower.contains("<!here")
        || lower.contains("<!everyone")
        || lower.contains("<!subteam")
}

fn contains_topic_leak(text: &str) -> bool {
    if contains_internal_leak(text) {
        return true;
    }
    let lower = text.to_ascii_lowercase();
    EXTRA_TOPIC_LEAK_MARKERS
        .iter()
        .any(|marker| lower.contains(marker))
}

fn is_bullet_or_numbered_line(trimmed: &str) -> bool {
    if trimmed.starts_with("- ")
        || trimmed.starts_with("* ")
        || trimmed.starts_with("• ")
        || trimmed.starts_with("· ")
    {
        return true;
    }
    let digit_len = trimmed.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digit_len > 0 && digit_len <= 2 {
        let rest = &trimmed[digit_len..];
        if (rest.starts_with('.') && !rest[1..].starts_with(|c: char| c.is_ascii_digit()))
            || rest.starts_with('、')
            || rest.starts_with(')')
        {
            return true;
        }
    }
    false
}

/// Extract all inline `<@UID>` (or `<@UID|label>`) user IDs appearing inside `text`.
fn extract_inline_mention_uids(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(pos) = rest.find("<@") {
        let after = &rest[pos + 2..];
        let Some(end) = after.find('>') else {
            break;
        };
        let inside = &after[..end];
        let uid = inside.split('|').next().unwrap_or("").trim();
        if !uid.is_empty() {
            out.push(uid.to_string());
        }
        rest = &after[end + 1..];
    }
    out
}

fn message_contains_uid_tag(message: &str, uid: &str) -> bool {
    message.contains(&format!("<@{uid}>")) || message.contains(&format!("<@{uid}|"))
}

/// Evaluate a proposed [`DreamTopicShare`] against all 3 deterministic hard guardrails.
pub fn evaluate_topic_share(
    share: &DreamTopicShare,
    active_joined_topics: &[DreamTopicContext],
    cooldown: &TopicProactiveCooldownData,
    gate: TopicShareGateContext,
) -> TopicShareDecision {
    // Guardrail 1a: Strict channel isolation (valid C/G ID in active_joined_topics; never D...)
    let channel_id = share.channel_id.trim();
    if !is_valid_topic_channel_id(channel_id) {
        return TopicShareDecision::Reject {
            reason: format!("invalid_or_dm_channel:{channel_id}"),
        };
    }
    let Some(topic) = active_joined_topics
        .iter()
        .find(|t| t.channel_id == channel_id)
    else {
        return TopicShareDecision::Reject {
            reason: format!("channel_not_joined:{channel_id}"),
        };
    };

    // Guardrail 1b: Strict content validation (non-empty, <= 360 chars, no broadcast,
    // no internal/private leaks, no robotic bullet lists)
    let normalized = share.message.replace("\r\n", "\n").replace('\r', "\n");
    let cleaned = normalized.trim();
    if cleaned.is_empty() {
        return TopicShareDecision::Reject {
            reason: "empty_message".into(),
        };
    }
    if cleaned.chars().count() > TOPIC_SHARE_MAX_CHARS {
        return TopicShareDecision::Reject {
            reason: "message_too_long".into(),
        };
    }
    if contains_broadcast_mention(cleaned) {
        return TopicShareDecision::Reject {
            reason: "broadcast_mention_forbidden".into(),
        };
    }
    if contains_topic_leak(cleaned) {
        return TopicShareDecision::Reject {
            reason: "internal_or_private_leak".into(),
        };
    }
    if cleaned
        .lines()
        .any(|line| is_bullet_or_numbered_line(line.trim_start()))
    {
        return TopicShareDecision::Reject {
            reason: "robotic_bullet_list_forbidden".into(),
        };
    }

    // Guardrail 2a: 24h per-channel cooldown
    if let Some(&prev_ms) = cooldown.last_shared_at_ms.get(channel_id) {
        if prev_ms > 0 && gate.now_ms.saturating_sub(prev_ms) < TOPIC_PROACTIVE_COOLDOWN_MS {
            return TopicShareDecision::Reject {
                reason: "channel_cooldown_active".into(),
            };
        }
    }

    // Guardrail 3: Precision @mention enforcement (verified topic.members only, dedup, cap <= 2)
    let member_by_uid: HashMap<&str, &DreamTopicMember> = topic
        .members
        .iter()
        .filter(|m| is_valid_slack_uid(m.uid.trim()))
        .map(|m| (m.uid.trim(), m))
        .collect();

    // Reject any inline `<@UID>` in `message` that points to a non-member / hallucinated UID
    // or embeds more than 2 distinct mentions directly inside the text.
    let mut inline_verified: Vec<String> = Vec::new();
    for raw_inline in extract_inline_mention_uids(cleaned) {
        if !is_valid_slack_uid(&raw_inline) || !member_by_uid.contains_key(raw_inline.as_str()) {
            return TopicShareDecision::Reject {
                reason: format!("unverified_inline_mention:{raw_inline}"),
            };
        }
        if !inline_verified.iter().any(|u| u == &raw_inline) {
            inline_verified.push(raw_inline);
        }
    }
    if inline_verified.len() > TOPIC_SHARE_MAX_MENTIONS {
        return TopicShareDecision::Reject {
            reason: "too_many_inline_mentions".into(),
        };
    }

    // Filter `share.mention_uids` strictly against `topic.members`, preserving inline mentions
    // first so we never exceed 2 total verified mentions in the rendered message.
    let mut verified_mentions: Vec<String> = inline_verified;
    for raw_uid in &share.mention_uids {
        if verified_mentions.len() >= TOPIC_SHARE_MAX_MENTIONS {
            break;
        }
        let uid = raw_uid.trim();
        if !is_valid_slack_uid(uid) || !member_by_uid.contains_key(uid) {
            continue;
        }
        if !verified_mentions.iter().any(|existing| existing == uid) {
            verified_mentions.push(uid.to_string());
        }
    }

    // Guardrail 2b: Target colleague work-hours timezone gate [9, 21)
    if !verified_mentions.is_empty() {
        let mut any_known_offset = false;
        for uid in &verified_mentions {
            let member = member_by_uid[uid.as_str()];
            let local_hour = match member.tz_offset_secs {
                Some(offset) => {
                    any_known_offset = true;
                    local_hour_for_offset(gate.now_ms, offset)
                }
                None => gate.fallback_local_hour,
            };
            if !(WORK_HOURS_START..WORK_HOURS_END).contains(&local_hour) {
                return TopicShareDecision::Reject {
                    reason: format!("colleague_outside_work_hours:{uid}:hour_{local_hour}"),
                };
            }
        }
        if !any_known_offset && gate.host_quiet_hours_active {
            return TopicShareDecision::Reject {
                reason: "host_quiet_hours_active".into(),
            };
        }
    } else {
        if gate.host_quiet_hours_active {
            return TopicShareDecision::Reject {
                reason: "host_quiet_hours_active".into(),
            };
        }
        if !(WORK_HOURS_START..WORK_HOURS_END).contains(&gate.fallback_local_hour) {
            return TopicShareDecision::Reject {
                reason: format!("host_outside_work_hours:hour_{}", gate.fallback_local_hour),
            };
        }
    }

    // Format final message: prepend any missing verified `<@UID>` tags naturally without duplication.
    let missing_tags: Vec<String> = verified_mentions
        .iter()
        .filter(|uid| !message_contains_uid_tag(cleaned, uid))
        .map(|uid| format!("<@{uid}>"))
        .collect();

    let formatted_message = if missing_tags.is_empty() {
        cleaned.to_string()
    } else {
        format!("{} {cleaned}", missing_tags.join(" "))
    };

    if formatted_message.chars().count() > TOPIC_SHARE_MAX_CHARS {
        return TopicShareDecision::Reject {
            reason: "formatted_message_too_long".into(),
        };
    }

    TopicShareDecision::Allow {
        channel_id: channel_id.to_string(),
        verified_mentions,
        formatted_message,
    }
}

fn contact_display_name(card: &ContactCard) -> String {
    if let Some(ref name) = card.display_name {
        let trimmed = name.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    if let Some(ref uname) = card.username {
        let trimmed = uname.trim();
        if !trimmed.is_empty() {
            return format!("@{trimmed}");
        }
    }
    card.user_id.clone()
}

/// Discover active joined Slack Topic channels (`C...` / `G...`, `is_member == Some(true)`,
/// never `D...` Owner DM) from `<state>/moss/channels/*.md` enriched with contact profiles
/// from `<state>/moss/contacts/*.md` (`name`, `role`, `tz_offset_secs`).
pub fn collect_active_topics(state_dir: &Path) -> Vec<DreamTopicContext> {
    let moss_home = moss::home_dir(state_dir);
    let channels_dir = moss_home.join("channels");
    let Ok(dir_meta) = std::fs::symlink_metadata(&channels_dir) else {
        return Vec::new();
    };
    if dir_meta.file_type().is_symlink() || !dir_meta.file_type().is_dir() {
        return Vec::new();
    }
    let Ok(rd) = std::fs::read_dir(&channels_dir) else {
        return Vec::new();
    };

    let contacts = list_contacts(&moss_home, &CallerScope::OwnerPrivate).unwrap_or_default();
    let contact_by_uid: HashMap<String, ContactCard> = contacts
        .into_iter()
        .map(|c| (c.user_id.clone(), c))
        .collect();
    let bot_uid = slack::read_status(state_dir).and_then(|s| s.bot_user_id);

    let mut topics = Vec::new();
    for entry in rd.flatten() {
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() || !meta.file_type().is_file() {
            continue;
        }
        let fname = entry.file_name().to_string_lossy().into_owned();
        if !fname.ends_with(".md") || fname.starts_with('.') {
            continue;
        }
        let cid = fname.trim_end_matches(".md");
        if !is_valid_topic_channel_id(cid) {
            continue;
        }
        let Ok(Some(ch)) = get_channel_meta(&moss_home, cid, &CallerScope::OwnerPrivate) else {
            continue;
        };
        if ch.is_member != Some(true) {
            continue;
        }

        let mut parts: Vec<String> = Vec::new();
        if let Some(ref t) = ch.topic {
            let clean = sanitize_dream_snippet(t, 90);
            if !clean.is_empty() && !contains_topic_leak(&clean) {
                parts.push(clean);
            }
        }
        if let Some(ref p) = ch.purpose {
            let clean = sanitize_dream_snippet(p, 90);
            if !clean.is_empty() && !contains_topic_leak(&clean) && !parts.contains(&clean) {
                parts.push(clean);
            }
        }
        let topic_purpose = sanitize_dream_snippet(&parts.join(" · "), 160);

        let mut seen_uids: HashSet<String> = HashSet::new();
        let mut members: Vec<DreamTopicMember> = Vec::new();
        for uid in ch
            .member_ids
            .iter()
            .chain(ch.role_members.iter())
            .chain(ch.role_reviewers.iter())
        {
            let trimmed = uid.trim();
            if !is_valid_slack_uid(trimmed) {
                continue;
            }
            if bot_uid.as_deref() == Some(trimmed) {
                continue;
            }
            if !seen_uids.insert(trimmed.to_string()) {
                continue;
            }
            let card = contact_by_uid.get(trimmed);
            let name = card
                .map(contact_display_name)
                .unwrap_or_else(|| trimmed.to_string());
            let role = card
                .and_then(|c| c.role.clone())
                .filter(|r| !r.trim().is_empty())
                .or_else(|| {
                    if ch.role_members.iter().any(|u| u == trimmed) {
                        Some("member".to_string())
                    } else if ch.role_reviewers.iter().any(|u| u == trimmed) {
                        Some("reviewer".to_string())
                    } else {
                        None
                    }
                });
            let tz_offset_secs = card.and_then(|c| {
                c.tz_offset_secs
                    .or_else(|| c.timezone.as_deref().and_then(infer_tz_offset_secs))
            });
            members.push(DreamTopicMember {
                uid: trimmed.to_string(),
                name,
                role,
                tz_offset_secs,
            });
            if members.len() >= MAX_MEMBERS_PER_TOPIC {
                break;
            }
        }
        members.sort_by(|a, b| a.uid.cmp(&b.uid));

        topics.push(DreamTopicContext {
            channel_id: ch.channel_id,
            channel_name: ch.name.trim_start_matches('#').to_string(),
            topic_purpose,
            members,
        });
    }

    topics.sort_by(|a, b| a.channel_id.cmp(&b.channel_id));
    topics.truncate(MAX_ACTIVE_TOPICS);
    topics
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brain::channels::{upsert_channel_meta, ChannelMeta};
    use crate::brain::contacts::{upsert_contact, ContactUpdate};

    // 2026-12-18T03:00:00Z = 11:00 UTC+8 (CST) / 12:00 UTC+9 (JST) / 19:00-1d UTC-8 (PST)
    const SAMPLE_UTC_0300_MS: i64 = 1_797_562_800_000;

    fn sample_topics() -> Vec<DreamTopicContext> {
        vec![DreamTopicContext {
            channel_id: "C01DESIGN01".into(),
            channel_name: "design-systems".into(),
            topic_purpose: "Design reviews and frontend polish".into(),
            members: vec![
                DreamTopicMember {
                    uid: "U01ALICE001".into(),
                    name: "Alice".into(),
                    role: Some("designer".into()),
                    tz_offset_secs: Some(8 * 3_600), // 11:00 at SAMPLE_UTC_0300_MS
                },
                DreamTopicMember {
                    uid: "U01BOB00002".into(),
                    name: "Bob".into(),
                    role: Some("frontend".into()),
                    tz_offset_secs: Some(9 * 3_600), // 12:00 at SAMPLE_UTC_0300_MS
                },
                DreamTopicMember {
                    uid: "U01CAROL003".into(),
                    name: "Carol".into(),
                    role: Some("pm".into()),
                    tz_offset_secs: Some(8 * 3_600), // 11:00 at SAMPLE_UTC_0300_MS
                },
                DreamTopicMember {
                    uid: "U01NIGHT004".into(),
                    name: "Dave".into(),
                    role: Some("eng".into()),
                    tz_offset_secs: Some(-5 * 3_600), // 22:00 (prev day) at SAMPLE_UTC_0300_MS
                },
                DreamTopicMember {
                    uid: "U01NOTZ0005".into(),
                    name: "Eve".into(),
                    role: None,
                    tz_offset_secs: None,
                },
            ],
        }]
    }

    fn daytime_gate() -> TopicShareGateContext {
        TopicShareGateContext {
            now_ms: SAMPLE_UTC_0300_MS,
            fallback_local_hour: 11,
            host_quiet_hours_active: false,
        }
    }

    #[test]
    fn guardrail1_rejects_unjoined_dm_broadcast_leaks_and_bullet_lists() {
        let topics = sample_topics();
        let cooldown = TopicProactiveCooldownData::default();
        let gate = daytime_gate();

        // Owner DM (D...) rejected
        let dm = DreamTopicShare {
            channel_id: "D01OWNERDM1".into(),
            mention_uids: vec![],
            message: "刚解锁了新的可视化设计工具，挺好用的。".into(),
        };
        assert!(matches!(
            evaluate_topic_share(&dm, &topics, &cooldown, gate),
            TopicShareDecision::Reject { ref reason } if reason.starts_with("invalid_or_dm_channel")
        ));

        // Unjoined channel rejected
        let unjoined = DreamTopicShare {
            channel_id: "C01UNJOINED".into(),
            mention_uids: vec![],
            message: "刚解锁了新的可视化设计工具，挺好用的。".into(),
        };
        assert!(matches!(
            evaluate_topic_share(&unjoined, &topics, &cooldown, gate),
            TopicShareDecision::Reject { ref reason } if reason.starts_with("channel_not_joined")
        ));

        // Broadcast mentions rejected
        for bad in [
            "<!channel> 新技能已就绪",
            "<!here> 大家可以试试",
            "<!everyone> 通知一下",
            "<!subteam^S01234567> 看下这个",
        ] {
            let share = DreamTopicShare {
                channel_id: "C01DESIGN01".into(),
                mention_uids: vec![],
                message: bad.into(),
            };
            assert_eq!(
                evaluate_topic_share(&share, &topics, &cooldown, gate),
                TopicShareDecision::Reject {
                    reason: "broadcast_mention_forbidden".into()
                }
            );
        }

        // Internal leaks & private notes rejected
        for leaky in [
            "刚更新了 /Users/demo/config.toml 里的配置",
            "按 SOUL.md 调整了表达方式",
            "在 USER.md 里记录了偏好",
            "从 Private Notes 里同步过来的想法",
            "会话 01JABCDEFGHJKMNPQRSTVWXYZ1 刚跑完",
        ] {
            let share = DreamTopicShare {
                channel_id: "C01DESIGN01".into(),
                mention_uids: vec![],
                message: leaky.into(),
            };
            assert_eq!(
                evaluate_topic_share(&share, &topics, &cooldown, gate),
                TopicShareDecision::Reject {
                    reason: "internal_or_private_leak".into()
                }
            );
        }

        // Robotic bullet list rejected
        let bullets = DreamTopicShare {
            channel_id: "C01DESIGN01".into(),
            mention_uids: vec![],
            message: "刚升级了能力：\n- 支持了新图表\n- 优化了响应速度".into(),
        };
        assert_eq!(
            evaluate_topic_share(&bullets, &topics, &cooldown, gate),
            TopicShareDecision::Reject {
                reason: "robotic_bullet_list_forbidden".into()
            }
        );

        // Over 360 chars rejected
        let too_long = DreamTopicShare {
            channel_id: "C01DESIGN01".into(),
            mention_uids: vec![],
            message: "长".repeat(TOPIC_SHARE_MAX_CHARS + 1),
        };
        assert_eq!(
            evaluate_topic_share(&too_long, &topics, &cooldown, gate),
            TopicShareDecision::Reject {
                reason: "message_too_long".into()
            }
        );
    }

    #[test]
    fn guardrail2_enforces_24h_cooldown_and_colleague_work_hours() {
        let topics = sample_topics();
        let gate = daytime_gate();

        // Active 24h cooldown blocks same channel
        let mut cooldown = TopicProactiveCooldownData::default();
        cooldown
            .last_shared_at_ms
            .insert("C01DESIGN01".into(), SAMPLE_UTC_0300_MS - 3_600_000);
        let ok_share = DreamTopicShare {
            channel_id: "C01DESIGN01".into(),
            mention_uids: vec!["U01ALICE001".into()],
            message: "刚升级完设计走查能力，下次评审直接 @我就行。".into(),
        };
        assert_eq!(
            evaluate_topic_share(&ok_share, &topics, &cooldown, gate),
            TopicShareDecision::Reject {
                reason: "channel_cooldown_active".into()
            }
        );

        // After 24h elapses, cooldown clears
        cooldown.last_shared_at_ms.insert(
            "C01DESIGN01".into(),
            SAMPLE_UTC_0300_MS - TOPIC_PROACTIVE_COOLDOWN_MS,
        );
        assert!(matches!(
            evaluate_topic_share(&ok_share, &topics, &cooldown, gate),
            TopicShareDecision::Allow { .. }
        ));

        // Night-time colleague (22:00 EST) rejected even though Alice is at 11:00 CST
        let night_colleague = DreamTopicShare {
            channel_id: "C01DESIGN01".into(),
            mention_uids: vec!["U01ALICE001".into(), "U01NIGHT004".into()],
            message: "刚升级完设计走查能力，下次评审直接 @我就行。".into(),
        };
        assert!(matches!(
            evaluate_topic_share(
                &night_colleague,
                &topics,
                &TopicProactiveCooldownData::default(),
                gate
            ),
            TopicShareDecision::Reject { ref reason }
                if reason == "colleague_outside_work_hours:U01NIGHT004:hour_22"
        ));

        // Mentioned colleague without timezone falls back to host clock + host quiet hours
        let unknown_tz_share = DreamTopicShare {
            channel_id: "C01DESIGN01".into(),
            mention_uids: vec!["U01NOTZ0005".into()],
            message: "刚升级完设计走查能力，下次评审直接 @我就行。".into(),
        };
        let quiet_gate = TopicShareGateContext {
            now_ms: SAMPLE_UTC_0300_MS,
            fallback_local_hour: 11,
            host_quiet_hours_active: true,
        };
        assert_eq!(
            evaluate_topic_share(
                &unknown_tz_share,
                &topics,
                &TopicProactiveCooldownData::default(),
                quiet_gate
            ),
            TopicShareDecision::Reject {
                reason: "host_quiet_hours_active".into()
            }
        );
    }

    #[test]
    fn guardrail3_strips_unverified_uids_caps_to_two_and_formats_without_duplication() {
        let topics = sample_topics();
        let cooldown = TopicProactiveCooldownData::default();
        let gate = daytime_gate();

        // Unverified UID + 3 verified UIDs -> unverified stripped, capped to first 2, cleanly prefixed
        let share = DreamTopicShare {
            channel_id: "C01DESIGN01".into(),
            mention_uids: vec![
                "U01FAKE9999".into(),
                "U123".into(),
                "U01ALICE001".into(),
                "U01BOB00002".into(),
                "U01ALICE001".into(),
                "U01CAROL003".into(),
            ],
            message: "刚升级完组件对比工具，做设计走查顺手了不少。".into(),
        };
        let decision = evaluate_topic_share(&share, &topics, &cooldown, gate);
        assert_eq!(
            decision,
            TopicShareDecision::Allow {
                channel_id: "C01DESIGN01".into(),
                verified_mentions: vec!["U01ALICE001".into(), "U01BOB00002".into()],
                formatted_message:
                    "<@U01ALICE001> <@U01BOB00002> 刚升级完组件对比工具，做设计走查顺手了不少。"
                        .into(),
            }
        );

        // Already-embedded <@U01ALICE001> is NOT duplicated; only missing <@U01BOB00002> is prepended
        let embedded = DreamTopicShare {
            channel_id: "C01DESIGN01".into(),
            mention_uids: vec!["U01ALICE001".into(), "U01BOB00002".into()],
            message: "<@U01ALICE001> 刚升级完组件对比工具，做设计走查顺手了不少。".into(),
        };
        let decision2 = evaluate_topic_share(&embedded, &topics, &cooldown, gate);
        assert_eq!(
            decision2,
            TopicShareDecision::Allow {
                channel_id: "C01DESIGN01".into(),
                verified_mentions: vec!["U01ALICE001".into(), "U01BOB00002".into()],
                formatted_message:
                    "<@U01BOB00002> <@U01ALICE001> 刚升级完组件对比工具，做设计走查顺手了不少。"
                        .into(),
            }
        );

        // Hallucinated inline <@U01GHOST999> in message is rejected
        let ghost_inline = DreamTopicShare {
            channel_id: "C01DESIGN01".into(),
            mention_uids: vec![],
            message: "<@U01GHOST999> 刚升级完工具，试试看。".into(),
        };
        assert_eq!(
            evaluate_topic_share(&ghost_inline, &topics, &cooldown, gate),
            TopicShareDecision::Reject {
                reason: "unverified_inline_mention:U01GHOST999".into()
            }
        );
    }

    #[test]
    fn cooldown_store_persists_atomically_and_rejects_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        let store = TopicProactiveCooldownStore::new(dir.path());
        assert!(store.load().last_shared_at_ms.is_empty());

        store
            .record_shared("C01DESIGN01", SAMPLE_UTC_0300_MS)
            .unwrap();
        let reloaded = store.load();
        assert_eq!(
            reloaded.last_shared_at_ms.get("C01DESIGN01"),
            Some(&SAMPLE_UTC_0300_MS)
        );

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(store.path())
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }
    }

    #[test]
    fn collect_active_topics_includes_only_joined_cg_channels_with_enriched_members() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path();
        let moss_home = moss::home_dir(state);
        std::fs::create_dir_all(&moss_home).unwrap();

        upsert_contact(
            &moss_home,
            &ContactUpdate {
                user_id: "U01ALICE001".into(),
                display_name: Some("Alice".into()),
                role: Some("Design Lead".into()),
                timezone: Some("Asia/Shanghai".into()),
                tz_offset_secs: Some(8 * 3_600),
                ..ContactUpdate::default()
            },
        )
        .unwrap();

        // Joined C channel -> included
        upsert_channel_meta(
            &moss_home,
            &ChannelMeta {
                channel_id: "C01DESIGN01".into(),
                name: "design-systems".into(),
                topic: Some("UI polish".into()),
                purpose: Some("Component library".into()),
                is_private: false,
                is_member: Some(true),
                member_ids: vec!["U01ALICE001".into()],
                ..ChannelMeta::default()
            },
        )
        .unwrap();

        // Unjoined channel -> excluded
        upsert_channel_meta(
            &moss_home,
            &ChannelMeta {
                channel_id: "C01UNJOINED".into(),
                name: "other".into(),
                is_private: false,
                is_member: Some(false),
                member_ids: vec!["U01ALICE001".into()],
                ..ChannelMeta::default()
            },
        )
        .unwrap();

        // DM channel -> excluded
        upsert_channel_meta(
            &moss_home,
            &ChannelMeta {
                channel_id: "D01OWNERDM1".into(),
                name: "owner-dm".into(),
                is_private: true,
                is_member: Some(true),
                member_ids: vec!["U01ALICE001".into()],
                ..ChannelMeta::default()
            },
        )
        .unwrap();

        let topics = collect_active_topics(state);
        assert_eq!(topics.len(), 1);
        assert_eq!(topics[0].channel_id, "C01DESIGN01");
        assert_eq!(topics[0].channel_name, "design-systems");
        assert_eq!(topics[0].topic_purpose, "UI polish · Component library");
        assert_eq!(topics[0].members.len(), 1);
        assert_eq!(topics[0].members[0].uid, "U01ALICE001");
        assert_eq!(topics[0].members[0].name, "Alice");
        assert_eq!(topics[0].members[0].role.as_deref(), Some("Design Lead"));
        assert_eq!(topics[0].members[0].tz_offset_secs, Some(8 * 3_600));
    }
}
