//! 1.5-second per-`(ChatKey, user)` burst message coalescing buffer (T1.3).
//!
//! Rapid consecutive Slack messages from the same user in the same thread or DM
//! are coalesced into a single Moss turn:
//! - Opening a bucket schedules a flush [`BURST_WINDOW`] (1.5s) later.
//! - Additional messages in the same bucket slide the deadline forward up to
//!   [`BURST_MAX_WAIT`] (6s) from the first message.
//! - Each bucket retains at most [`BURST_MAX_ITEMS`] (20) messages; any rapid
//!   overflow is dropped and noted explicitly at the end of `merged_text`.
//! - Distinct users or distinct threads/channels NEVER coalesce.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::slack::routing::ChatKey;

/// Idle gap after the most recent message in a burst before flushing.
pub const BURST_WINDOW: Duration = Duration::from_millis(1500);

/// Hard upper bound from the first message in a burst before flushing,
/// preventing unbounded delay during sustained typing bursts.
pub const BURST_MAX_WAIT: Duration = Duration::from_secs(6);

/// Maximum retained messages per `(ChatKey, user_id)` burst bucket.
pub const BURST_MAX_ITEMS: usize = 20;

/// Coalescing identity: distinct users or distinct conversations/threads never merge.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BurstKey {
    pub chat_key: ChatKey,
    pub user_id: String,
}

impl BurstKey {
    pub fn new(chat_key: ChatKey, user_id: impl Into<String>) -> Self {
        Self {
            chat_key,
            user_id: user_id.into(),
        }
    }
}

/// One inbound Slack message buffered into a burst bucket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BurstItem<M = ()> {
    pub ts: String,
    pub text: String,
    pub meta: M,
}

impl BurstItem<()> {
    pub fn simple(ts: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            ts: ts.into(),
            text: text.into(),
            meta: (),
        }
    }
}

impl<M> BurstItem<M> {
    pub fn new(ts: impl Into<String>, text: impl Into<String>, meta: M) -> Self {
        Self {
            ts: ts.into(),
            text: text.into(),
            meta,
        }
    }
}

/// Result returned by [`BurstBuffer::push`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PushOutcome {
    /// `true` when this item opened a new bucket (caller should attach `:eyes:` immediately).
    pub opened_bucket: bool,
    /// `true` when the item's text was retained; `false` when dropped due to the queue cap.
    pub accepted: bool,
    /// Number of retained items currently buffered in the bucket.
    pub retained_count: usize,
    /// Number of overflow items dropped in the bucket so far.
    pub dropped_count: usize,
}

/// A finalized burst ready for dispatch (or returned when cancelled via `!stop`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlushedBurst<M = ()> {
    pub key: BurstKey,
    pub opened_at: Instant,
    pub first_ts: String,
    pub last_ts: String,
    pub item_timestamps: Vec<String>,
    pub meta: M,
    pub merged_text: String,
    pub item_count: usize,
    pub dropped_count: usize,
}

#[derive(Debug)]
struct Bucket<M> {
    opened_at: Instant,
    deadline: Instant,
    first_ts: String,
    last_ts: String,
    item_timestamps: Vec<String>,
    meta: M,
    texts: Vec<String>,
    dropped_count: usize,
}

impl<M> Bucket<M> {
    fn into_flushed(self, key: BurstKey) -> FlushedBurst<M> {
        let item_count = self.texts.len();
        let mut merged_text = self.texts.join("\n");
        if self.dropped_count > 0 {
            if !merged_text.is_empty() {
                merged_text.push('\n');
            }
            merged_text.push_str(&format!(
                "[… {} rapid message{} omitted]",
                self.dropped_count,
                if self.dropped_count == 1 { "" } else { "s" }
            ));
        }
        FlushedBurst {
            key,
            opened_at: self.opened_at,
            first_ts: self.first_ts,
            last_ts: self.last_ts,
            item_timestamps: self.item_timestamps,
            meta: self.meta,
            merged_text,
            item_count,
            dropped_count: self.dropped_count,
        }
    }
}

/// Clock-injected burst coalescing buffer keyed by `(ChatKey, user_id)`.
#[derive(Debug)]
pub struct BurstBuffer<M = ()> {
    window: Duration,
    max_wait: Duration,
    max_items: usize,
    buckets: HashMap<BurstKey, Bucket<M>>,
}

impl<M> Default for BurstBuffer<M> {
    fn default() -> Self {
        Self::new()
    }
}

impl<M> BurstBuffer<M> {
    pub fn new() -> Self {
        Self::with_limits(BURST_WINDOW, BURST_MAX_WAIT, BURST_MAX_ITEMS)
    }

    pub fn with_limits(window: Duration, max_wait: Duration, max_items: usize) -> Self {
        Self {
            window,
            max_wait,
            max_items: max_items.max(1),
            buckets: HashMap::new(),
        }
    }

    /// Buffer `item` under `key` at clock instant `now`.
    pub fn push(&mut self, key: BurstKey, item: BurstItem<M>, now: Instant) -> PushOutcome {
        if let Some(bucket) = self.buckets.get_mut(&key) {
            let max_deadline = bucket.opened_at + self.max_wait;
            let extended = (now + self.window).min(max_deadline);
            if extended > bucket.deadline {
                bucket.deadline = extended;
            }
            bucket.last_ts = item.ts.clone();

            let accepted = if bucket.texts.len() < self.max_items {
                bucket.texts.push(item.text);
                bucket.item_timestamps.push(item.ts);
                true
            } else {
                bucket.dropped_count += 1;
                false
            };

            PushOutcome {
                opened_bucket: false,
                accepted,
                retained_count: bucket.texts.len(),
                dropped_count: bucket.dropped_count,
            }
        } else {
            let initial_wait = self.window.min(self.max_wait);
            let bucket = Bucket {
                opened_at: now,
                deadline: now + initial_wait,
                first_ts: item.ts.clone(),
                last_ts: item.ts.clone(),
                item_timestamps: vec![item.ts],
                meta: item.meta,
                texts: vec![item.text],
                dropped_count: 0,
            };
            self.buckets.insert(key, bucket);
            PushOutcome {
                opened_bucket: true,
                accepted: true,
                retained_count: 1,
                dropped_count: 0,
            }
        }
    }

    /// Drain all buckets whose deadline has been reached (`now >= deadline`),
    /// sorted deterministically by `(opened_at, first_ts, user_id)`.
    pub fn drain_due(&mut self, now: Instant) -> Vec<FlushedBurst<M>> {
        let due_keys: Vec<BurstKey> = self
            .buckets
            .iter()
            .filter(|(_, b)| now >= b.deadline)
            .map(|(k, _)| k.clone())
            .collect();
        let mut flushed: Vec<FlushedBurst<M>> = due_keys
            .into_iter()
            .filter_map(|k| self.buckets.remove(&k).map(|b| b.into_flushed(k)))
            .collect();
        sort_flushed(&mut flushed);
        flushed
    }

    /// Drain every buffered bucket immediately (e.g. during graceful shutdown).
    pub fn drain_all(&mut self) -> Vec<FlushedBurst<M>> {
        let mut flushed: Vec<FlushedBurst<M>> = self
            .buckets
            .drain()
            .map(|(k, b)| b.into_flushed(k))
            .collect();
        sort_flushed(&mut flushed);
        flushed
    }

    /// Drop and return all buffered buckets belonging to `(channel_id, root_ts)`
    /// (used by `!stop` so callers can also remove any `:eyes:` reaction).
    pub fn cancel_thread(&mut self, channel_id: &str, root_ts: &str) -> Vec<FlushedBurst<M>> {
        let matching_keys: Vec<BurstKey> = self
            .buckets
            .iter()
            .filter(|(k, b)| {
                let same_channel = k.chat_key.channel_id == channel_id;
                let same_thread = k.chat_key.thread_ts.as_deref() == Some(root_ts)
                    || (k.chat_key.thread_ts.is_none() && b.first_ts == root_ts);
                same_channel && same_thread
            })
            .map(|(k, _)| k.clone())
            .collect();
        let mut cancelled: Vec<FlushedBurst<M>> = matching_keys
            .into_iter()
            .filter_map(|k| self.buckets.remove(&k).map(|b| b.into_flushed(k)))
            .collect();
        sort_flushed(&mut cancelled);
        cancelled
    }

    /// Replace a still-buffered message's text in place when Slack delivers a
    /// `message_changed` edit before the burst flushes. Matches strictly on
    /// `(channel_id, user_id, ts)` so one user can never mutate another's burst.
    pub fn replace_item_text(
        &mut self,
        channel_id: &str,
        user_id: &str,
        ts: &str,
        new_text: String,
    ) -> bool {
        for (key, bucket) in &mut self.buckets {
            if key.chat_key.channel_id == channel_id && key.user_id == user_id {
                if let Some(pos) = bucket.item_timestamps.iter().position(|t| t == ts) {
                    if let Some(slot) = bucket.texts.get_mut(pos) {
                        *slot = new_text;
                        return true;
                    }
                }
            }
        }
        false
    }

    /// Earliest flush deadline across all buffered buckets, for idle-loop wakeups.
    pub fn next_deadline(&self) -> Option<Instant> {
        self.buckets.values().map(|b| b.deadline).min()
    }

    /// Number of currently active burst buckets.
    pub fn len(&self) -> usize {
        self.buckets.len()
    }

    pub fn is_empty(&self) -> bool {
        self.buckets.is_empty()
    }
}

fn sort_flushed<M>(items: &mut [FlushedBurst<M>]) {
    items.sort_by(|a, b| {
        a.opened_at
            .cmp(&b.opened_at)
            .then_with(|| a.first_ts.cmp(&b.first_ts))
            .then_with(|| a.key.user_id.cmp(&b.key.user_id))
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(channel: &str, thread: Option<&str>, user: &str) -> BurstKey {
        let chat_key = ChatKey::new("T0123456789", channel, thread.map(str::to_string)).unwrap();
        BurstKey::new(chat_key, user)
    }

    #[test]
    fn coalesces_rapid_same_user_messages_and_respects_max_wait_ceiling() {
        let mut buf: BurstBuffer<&str> = BurstBuffer::new();
        let t0 = Instant::now();
        let k = key("C0123456789", Some("1700000000.000100"), "U0123456789");

        // First push opens bucket with deadline t0 + 1.5s.
        let r1 = buf.push(
            k.clone(),
            BurstItem::new("1700000000.000100", "line 1", "meta-first"),
            t0,
        );
        assert!(r1.opened_bucket);
        assert!(r1.accepted);
        assert_eq!(r1.retained_count, 1);
        assert_eq!(buf.next_deadline(), Some(t0 + BURST_WINDOW));

        // Not due yet at t0 + 1.0s.
        assert!(buf.drain_due(t0 + Duration::from_millis(1000)).is_empty());

        // Second message at t0 + 1.0s extends deadline to t0 + 2.5s.
        let r2 = buf.push(
            k.clone(),
            BurstItem::new("1700000001.000100", "line 2", "meta-second"),
            t0 + Duration::from_millis(1000),
        );
        assert!(!r2.opened_bucket);
        assert!(r2.accepted);
        assert_eq!(r2.retained_count, 2);
        assert_eq!(buf.next_deadline(), Some(t0 + Duration::from_millis(2500)));

        // Not due at t0 + 2.4s; due at t0 + 2.5s.
        assert!(buf.drain_due(t0 + Duration::from_millis(2400)).is_empty());
        let flushed = buf.drain_due(t0 + Duration::from_millis(2500));
        assert_eq!(flushed.len(), 1);
        assert_eq!(flushed[0].first_ts, "1700000000.000100");
        assert_eq!(flushed[0].last_ts, "1700000001.000100");
        assert_eq!(flushed[0].meta, "meta-first");
        assert_eq!(flushed[0].merged_text, "line 1\nline 2");
        assert_eq!(flushed[0].item_count, 2);
        assert_eq!(flushed[0].dropped_count, 0);
        assert!(buf.is_empty());

        // Sustained typing burst hits BURST_MAX_WAIT (6s) ceiling even with messages every 1s.
        for i in 0..7u64 {
            let at = t0 + Duration::from_secs(10 + i);
            buf.push(
                k.clone(),
                BurstItem::new(format!("170000001{i}.000100"), format!("m{i}"), "m"),
                at,
            );
        }
        // Opened at t0 + 10s -> hard max_wait deadline is t0 + 16s.
        assert_eq!(buf.next_deadline(), Some(t0 + Duration::from_secs(16)));
        assert!(buf.drain_due(t0 + Duration::from_millis(15_999)).is_empty());
        let capped = buf.drain_due(t0 + Duration::from_secs(16));
        assert_eq!(capped.len(), 1);
        assert_eq!(capped[0].item_count, 7);
        assert_eq!(capped[0].merged_text, "m0\nm1\nm2\nm3\nm4\nm5\nm6");
    }

    #[test]
    fn separates_distinct_users_in_same_thread_and_distinct_threads_of_same_user() {
        let mut buf: BurstBuffer = BurstBuffer::new();
        let t0 = Instant::now();

        let u1_t1 = key("C0123456789", Some("1700000000.000100"), "U0111111111");
        let u2_t1 = key("C0123456789", Some("1700000000.000100"), "U0222222222");
        let u1_t2 = key("C0123456789", Some("1700000000.000900"), "U0111111111");

        assert!(
            buf.push(
                u1_t1.clone(),
                BurstItem::simple("1700000000.000101", "u1 in t1"),
                t0
            )
            .opened_bucket
        );
        assert!(
            buf.push(
                u2_t1.clone(),
                BurstItem::simple("1700000000.000102", "u2 in t1"),
                t0 + Duration::from_millis(100)
            )
            .opened_bucket
        );
        assert!(
            buf.push(
                u1_t2.clone(),
                BurstItem::simple("1700000000.000901", "u1 in t2"),
                t0 + Duration::from_millis(200)
            )
            .opened_bucket
        );

        assert_eq!(buf.len(), 3);

        let flushed = buf.drain_due(t0 + Duration::from_secs(5));
        assert_eq!(flushed.len(), 3);
        assert_eq!(flushed[0].key, u1_t1);
        assert_eq!(flushed[0].merged_text, "u1 in t1");
        assert_eq!(flushed[1].key, u2_t1);
        assert_eq!(flushed[1].merged_text, "u2 in t1");
        assert_eq!(flushed[2].key, u1_t2);
        assert_eq!(flushed[2].merged_text, "u1 in t2");
    }

    #[test]
    fn caps_queue_at_20_with_explicit_notice() {
        let mut buf: BurstBuffer = BurstBuffer::new();
        let t0 = Instant::now();
        let k = key("D0123456789", Some("1700000000.000100"), "U0123456789");

        for i in 1..=25usize {
            let at = t0 + Duration::from_millis((i as u64) * 50);
            let outcome = buf.push(
                k.clone(),
                BurstItem::simple(format!("1700000000.{i:06}"), format!("msg-{i}")),
                at,
            );
            assert_eq!(outcome.opened_bucket, i == 1);
            if i <= BURST_MAX_ITEMS {
                assert!(outcome.accepted, "item {i} should be retained");
                assert_eq!(outcome.retained_count, i);
                assert_eq!(outcome.dropped_count, 0);
            } else {
                assert!(!outcome.accepted, "item {i} should be dropped");
                assert_eq!(outcome.retained_count, BURST_MAX_ITEMS);
                assert_eq!(outcome.dropped_count, i - BURST_MAX_ITEMS);
            }
        }

        let flushed = buf.drain_due(t0 + Duration::from_secs(10));
        assert_eq!(flushed.len(), 1);
        let burst = &flushed[0];
        assert_eq!(burst.item_count, BURST_MAX_ITEMS);
        assert_eq!(burst.dropped_count, 5);
        assert_eq!(burst.item_timestamps.len(), BURST_MAX_ITEMS);
        assert!(burst.merged_text.contains("msg-1\n"));
        assert!(burst.merged_text.contains("msg-20\n"));
        assert!(!burst.merged_text.contains("msg-21"));
        assert!(
            burst.merged_text.contains("5 rapid messages omitted"),
            "missing omission notice: {}",
            burst.merged_text
        );
    }

    #[test]
    fn cancel_thread_clears_only_matching_thread_and_returns_metadata() {
        let mut buf: BurstBuffer<&str> = BurstBuffer::new();
        let t0 = Instant::now();

        let target_u1 = key("C0123456789", Some("1700000000.000100"), "U0111111111");
        let target_u2 = key("C0123456789", Some("1700000000.000100"), "U0222222222");
        let other_thread = key("C0123456789", Some("1700000000.000900"), "U0111111111");
        let other_channel = key("C0999999999", Some("1700000000.000100"), "U0111111111");

        buf.push(
            target_u1,
            BurstItem::new("1700000000.000101", "drop me 1", "m1"),
            t0,
        );
        buf.push(
            target_u2,
            BurstItem::new("1700000000.000102", "drop me 2", "m2"),
            t0 + Duration::from_millis(10),
        );
        buf.push(
            other_thread.clone(),
            BurstItem::new("1700000000.000901", "keep thread", "m3"),
            t0 + Duration::from_millis(20),
        );
        buf.push(
            other_channel.clone(),
            BurstItem::new("1700000000.000103", "keep channel", "m4"),
            t0 + Duration::from_millis(30),
        );

        let cancelled = buf.cancel_thread("C0123456789", "1700000000.000100");
        assert_eq!(cancelled.len(), 2);
        assert_eq!(cancelled[0].first_ts, "1700000000.000101");
        assert_eq!(cancelled[1].first_ts, "1700000000.000102");

        // Remaining buckets are untouched and flush normally.
        assert_eq!(buf.len(), 2);
        let remaining = buf.drain_due(t0 + Duration::from_secs(5));
        assert_eq!(remaining.len(), 2);
        assert_eq!(remaining[0].key, other_thread);
        assert_eq!(remaining[1].key, other_channel);
    }

    #[test]
    fn replace_item_text_updates_matching_buffered_message_only() {
        let mut buf: BurstBuffer = BurstBuffer::new();
        let t0 = Instant::now();
        let k_alice = key("D0123456789", None, "U0ALICE");
        let k_bob = key("D0123456789", None, "U0BOB");

        buf.push(
            k_alice.clone(),
            BurstItem::simple("1700000001.0001", "first"),
            t0,
        );
        buf.push(
            k_alice,
            BurstItem::simple("1700000002.0001", "typo line"),
            t0 + Duration::from_millis(200),
        );
        buf.push(k_bob, BurstItem::simple("1700000002.0001", "bob line"), t0);

        // Wrong user or wrong channel returns false without mutating.
        assert!(!buf.replace_item_text("C0999999999", "U0ALICE", "1700000002.0001", "x".into()));
        assert!(!buf.replace_item_text("D0123456789", "U0OTHER", "1700000002.0001", "x".into()));

        // Exact match updates Alice's second item only; Bob's bucket is untouched.
        assert!(buf.replace_item_text(
            "D0123456789",
            "U0ALICE",
            "1700000002.0001",
            "fixed line".into(),
        ));
        let flushed = buf.drain_all();
        let alice = flushed.iter().find(|f| f.key.user_id == "U0ALICE").unwrap();
        let bob = flushed.iter().find(|f| f.key.user_id == "U0BOB").unwrap();
        assert_eq!(alice.merged_text, "first\nfixed line");
        assert_eq!(bob.merged_text, "bob line");
    }
}
