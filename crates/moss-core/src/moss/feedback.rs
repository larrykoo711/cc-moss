//! Enriched Owner DM feedback log (`<moss_home>/feedback-log.jsonl`) and
//! time-windowed summary aggregation for style calibration.
//!
//! Security & compatibility invariants:
//! - Strictly append-only (`0o600`, `O_NOFOLLOW`) — never follows symlinks.
//! - Redacts credentials from `reply_preview` via [`crate::slack::redact_text`]
//!   and clamps previews to 120 characters on both write and read.
//! - Legacy 3-field JSONL rows (`{at, msg_id, rating}` using `"up"`/`"down"` or
//!   `"positive"`/`"negative"`) parse seamlessly alongside enriched entries.
//! - Concurrency-safe reason updates append lightweight records that
//!   [`summarize_feedback`] merges by `msg_id`.

use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

use crate::ask::parse_time;
use crate::slack::redact_text;
use crate::store_dir::ensure_private_dir;

/// Maximum character length of a persisted or summarized `reply_preview`.
pub const MAX_PREVIEW_CHARS: usize = 120;
/// Maximum character length of a normalized `reason_tag`.
const MAX_REASON_TAG_CHARS: usize = 48;
/// Maximum bytes read from `feedback-log.jsonl` during summarization (8 MiB).
const MAX_FEEDBACK_READ_BYTES: u64 = 8 << 20;
/// Maximum number of recent thumbs-down samples returned in [`FeedbackSummary`].
const MAX_RECENT_DOWN_SAMPLES: usize = 5;
/// Milliseconds per calendar day.
const MS_PER_DAY: i64 = 86_400_000;

/// One feedback record stored per line in `<moss_home>/feedback-log.jsonl`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FeedbackEntry {
    pub at: String,
    pub msg_id: String,
    pub rating: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_chars: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_preview: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason_tag: Option<String>,
}

/// Compact representation of a recent thumbs-down feedback entry.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FeedbackSample {
    pub at: String,
    pub msg_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_chars: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_preview: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason_tag: Option<String>,
}

/// Time-windowed aggregation over `<moss_home>/feedback-log.jsonl`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FeedbackSummary {
    pub window_days: u32,
    pub total: usize,
    pub up: usize,
    pub down: usize,
    pub up_rate_pct: Option<f64>,
    pub avg_up_chars: Option<usize>,
    pub avg_down_chars: Option<usize>,
    pub reason_counts: BTreeMap<String, usize>,
    pub recent_down_samples: Vec<FeedbackSample>,
}

/// `<home>/feedback-log.jsonl`.
pub fn feedback_log_path(home: &Path) -> PathBuf {
    home.join("feedback-log.jsonl")
}

/// Normalize `"up"` / `"down"` (and legacy `"positive"` / `"negative"`) ratings.
pub fn normalize_rating(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "up" | "positive" | "thumbs_up" => Some("up"),
        "down" | "negative" | "thumbs_down" => Some("down"),
        _ => None,
    }
}

/// Redact secrets, flatten whitespace/control characters, and clamp to [`MAX_PREVIEW_CHARS`].
pub fn sanitize_preview(raw: &str) -> Option<String> {
    let redacted = redact_text(raw);
    let mut collapsed = String::with_capacity(redacted.len().min(MAX_PREVIEW_CHARS * 4));
    let mut prev_space = false;
    for ch in redacted.chars() {
        if ch.is_control() || ch.is_whitespace() {
            if !prev_space && !collapsed.is_empty() {
                collapsed.push(' ');
                prev_space = true;
            }
        } else {
            collapsed.push(ch);
            prev_space = false;
        }
    }
    let trimmed = collapsed.trim();
    if trimmed.is_empty() {
        return None;
    }
    let clamped: String = trimmed.chars().take(MAX_PREVIEW_CHARS).collect();
    let final_str = clamped.trim_end().to_string();
    (!final_str.is_empty()).then_some(final_str)
}

fn sanitize_reason_tag(raw: &str) -> Option<String> {
    let redacted = redact_text(raw);
    let cleaned: String = redacted
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_REASON_TAG_CHARS)
        .collect();
    let norm = cleaned.trim().to_ascii_lowercase();
    (!norm.is_empty()).then_some(norm)
}

fn sanitize_surface(raw: &str) -> Option<String> {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(32)
        .collect();
    let trimmed = cleaned.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

fn reject_symlink(path: &Path, label: &str) -> Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => {
            bail!("refusing symbolic link at {label}: {}", path.display())
        }
        Ok(_) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e).with_context(|| format!("inspect {label}: {}", path.display())),
    }
}

/// Append one [`FeedbackEntry`] to `<home>/feedback-log.jsonl` (`0o600`, `O_NOFOLLOW`),
/// redacting and clamping `reply_preview` to [`MAX_PREVIEW_CHARS`].
pub fn append_feedback_entry(home: &Path, entry: &FeedbackEntry) -> Result<()> {
    reject_symlink(home, "moss home")?;
    ensure_private_dir(home).with_context(|| format!("ensure moss home {}", home.display()))?;
    let path = feedback_log_path(home);
    reject_symlink(&path, "feedback-log.jsonl")?;

    let rating = normalize_rating(&entry.rating)
        .ok_or_else(|| anyhow::anyhow!("invalid feedback rating `{}`", entry.rating))?;
    let clean = FeedbackEntry {
        at: entry.at.trim().to_string(),
        msg_id: entry.msg_id.trim().to_string(),
        rating: rating.to_string(),
        reply_chars: entry.reply_chars,
        reply_preview: entry.reply_preview.as_deref().and_then(sanitize_preview),
        surface: entry.surface.as_deref().and_then(sanitize_surface),
        reason_tag: entry.reason_tag.as_deref().and_then(sanitize_reason_tag),
    };
    let mut line = serde_json::to_string(&clean).context("serialize feedback entry")?;
    line.push('\n');

    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&path)
        .with_context(|| format!("open {}", path.display()))?;
    file.write_all(line.as_bytes())
        .with_context(|| format!("append {}", path.display()))?;
    Ok(())
}

/// Append a concurrency-safe reason-tag update record for `msg_id` (`rating: "down"`).
///
/// [`summarize_feedback`] deduplicates and merges records by `msg_id`, keeping the
/// latest `reason_tag` alongside the richest `reply_preview` and `reply_chars`.
/// Returns `Ok(false)` without writing if `msg_id` or `reason_tag` is empty.
pub fn update_feedback_reason(
    home: &Path,
    msg_id: &str,
    reason_tag: &str,
    now_iso: &str,
) -> Result<bool> {
    let clean_msg_id = msg_id.trim();
    let Some(clean_tag) = sanitize_reason_tag(reason_tag) else {
        return Ok(false);
    };
    if clean_msg_id.is_empty() {
        return Ok(false);
    }
    let entry = FeedbackEntry {
        at: now_iso.trim().to_string(),
        msg_id: clean_msg_id.to_string(),
        rating: "down".to_string(),
        reply_chars: None,
        reply_preview: None,
        surface: None,
        reason_tag: Some(clean_tag),
    };
    append_feedback_entry(home, &entry)?;
    Ok(true)
}

fn read_feedback_file_no_follow(path: &Path) -> Option<String> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return None;
    }
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
        .ok()?;
    let mut bytes = Vec::new();
    file.take(MAX_FEEDBACK_READ_BYTES)
        .read_to_end(&mut bytes)
        .ok()?;
    match String::from_utf8(bytes) {
        Ok(s) => Some(s),
        Err(e) => Some(String::from_utf8_lossy(e.as_bytes()).into_owned()),
    }
}

struct MergedFeedback {
    at: String,
    at_ms: Option<i64>,
    msg_id: String,
    rating: &'static str,
    reply_chars: Option<usize>,
    reply_preview: Option<String>,
    reason_tag: Option<String>,
    seq: usize,
}

/// Summarize `<home>/feedback-log.jsonl` over the trailing `since_days` window ending at `now_ms`.
///
/// - Deduplicates / merges append-only updates by `msg_id`, keeping the latest `reason_tag`
///   and the richest `reply_preview` / `reply_chars`.
/// - Tolerates legacy 3-field `{at, msg_id, rating}` rows and corrupt lines.
/// - Returns `up_rate_pct: None` when `total == 0`.
pub fn summarize_feedback(home: &Path, since_days: u32, now_ms: i64) -> FeedbackSummary {
    let empty = FeedbackSummary {
        window_days: since_days,
        total: 0,
        up: 0,
        down: 0,
        up_rate_pct: None,
        avg_up_chars: None,
        avg_down_chars: None,
        reason_counts: BTreeMap::new(),
        recent_down_samples: Vec::new(),
    };
    if std::fs::symlink_metadata(home)
        .map(|m| m.file_type().is_symlink() || !m.file_type().is_dir())
        .unwrap_or(true)
    {
        return empty;
    }
    let Some(raw) = read_feedback_file_no_follow(&feedback_log_path(home)) else {
        return empty;
    };

    let mut merged: Vec<MergedFeedback> = Vec::new();
    let mut index_by_msg: HashMap<String, usize> = HashMap::new();

    for (line_idx, line) in raw.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(entry) = serde_json::from_str::<FeedbackEntry>(trimmed) else {
            continue;
        };
        let Some(rating) = normalize_rating(&entry.rating) else {
            continue;
        };
        let at = entry.at.trim().to_string();
        let at_ms = parse_time(&at);
        let msg_id = entry.msg_id.trim().to_string();
        let preview = entry.reply_preview.as_deref().and_then(sanitize_preview);
        let reason = entry.reason_tag.as_deref().and_then(sanitize_reason_tag);

        let key = if msg_id.is_empty() {
            format!("__anon_{line_idx}")
        } else {
            msg_id.clone()
        };

        if let Some(&idx) = index_by_msg.get(&key) {
            let acc = &mut merged[idx];
            if match (acc.at_ms, at_ms) {
                (Some(old), Some(new)) => new >= old,
                (None, Some(_)) => true,
                _ => false,
            } {
                acc.at = at;
                acc.at_ms = at_ms;
            }
            acc.rating = rating;
            if entry.reply_chars.is_some() {
                acc.reply_chars = entry.reply_chars;
            }
            if let Some(p) = preview {
                let keep_new = acc
                    .reply_preview
                    .as_ref()
                    .is_none_or(|old| p.chars().count() >= old.chars().count());
                if keep_new {
                    acc.reply_preview = Some(p);
                }
            }
            if rating == "up" {
                acc.reason_tag = None;
            } else if reason.is_some() {
                acc.reason_tag = reason;
            }
            acc.seq = line_idx;
        } else {
            let idx = merged.len();
            index_by_msg.insert(key, idx);
            merged.push(MergedFeedback {
                at,
                at_ms,
                msg_id,
                rating,
                reply_chars: entry.reply_chars,
                reply_preview: preview,
                reason_tag: if rating == "down" { reason } else { None },
                seq: line_idx,
            });
        }
    }

    let cutoff_ms = if since_days == 0 {
        None
    } else {
        Some(now_ms.saturating_sub((since_days as i64).saturating_mul(MS_PER_DAY)))
    };

    let mut up = 0usize;
    let mut down = 0usize;
    let mut up_chars_sum: u128 = 0;
    let mut up_chars_count = 0usize;
    let mut down_chars_sum: u128 = 0;
    let mut down_chars_count = 0usize;
    let mut reason_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut down_entries: Vec<&MergedFeedback> = Vec::new();

    for item in &merged {
        if let Some(cutoff) = cutoff_ms {
            match item.at_ms {
                Some(ts) if ts >= cutoff => {}
                _ => continue,
            }
        }
        if item.rating == "up" {
            up += 1;
            if let Some(chars) = item.reply_chars {
                up_chars_sum += chars as u128;
                up_chars_count += 1;
            }
        } else {
            down += 1;
            if let Some(chars) = item.reply_chars {
                down_chars_sum += chars as u128;
                down_chars_count += 1;
            }
            if let Some(ref tag) = item.reason_tag {
                *reason_counts.entry(tag.clone()).or_insert(0) += 1;
            }
            down_entries.push(item);
        }
    }

    let total = up + down;
    let up_rate_pct = if total == 0 {
        None
    } else {
        let pct = ((up as f64) * 1000.0 / (total as f64)).round() / 10.0;
        Some(pct)
    };
    let avg_up_chars =
        (up_chars_count > 0).then(|| (up_chars_sum / up_chars_count as u128) as usize);
    let avg_down_chars =
        (down_chars_count > 0).then(|| (down_chars_sum / down_chars_count as u128) as usize);

    down_entries.sort_by(|a, b| {
        b.at_ms
            .unwrap_or(i64::MIN)
            .cmp(&a.at_ms.unwrap_or(i64::MIN))
            .then_with(|| b.seq.cmp(&a.seq))
    });
    let recent_down_samples = down_entries
        .into_iter()
        .take(MAX_RECENT_DOWN_SAMPLES)
        .map(|item| FeedbackSample {
            at: item.at.clone(),
            msg_id: item.msg_id.clone(),
            reply_chars: item.reply_chars,
            reply_preview: item.reply_preview.clone(),
            reason_tag: item.reason_tag.clone(),
        })
        .collect();

    FeedbackSummary {
        window_days: since_days,
        total,
        up,
        down,
        up_rate_pct,
        avg_up_chars,
        avg_down_chars,
        reason_counts,
        recent_down_samples,
    }
}

/// Build a compact single-line live self-calibration cue from recent (trailing 3-day)
/// Owner thumbs-down reason badges (ignoring `"skip"`), so Moss immediately adapts on
/// the very next turn without inflating context.
pub fn active_feedback_calibration_cue(home: &Path, now_ms: i64) -> Option<String> {
    let summary = summarize_feedback(home, 3, now_ms);
    let mut ranked: Vec<(&str, usize)> = summary
        .reason_counts
        .iter()
        .filter(|(tag, count)| tag.as_str() != "skip" && **count > 0)
        .map(|(tag, count)| (tag.as_str(), *count))
        .collect();
    if ranked.is_empty() {
        return None;
    }
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    let top: Vec<String> = ranked
        .into_iter()
        .take(2)
        .map(|(tag, count)| format!("{tag} ({count}x)"))
        .collect();
    Some(format!("recent Owner feedback: avoid {}", top.join(", ")))
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use crate::slot::rfc3339;

    use super::*;

    const BASE_NOW_MS: i64 = 1_797_200_000_000;

    #[test]
    fn empty_or_missing_log_returns_none_up_rate() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("moss");
        let summary = summarize_feedback(&home, 30, BASE_NOW_MS);
        assert_eq!(summary.window_days, 30);
        assert_eq!(summary.total, 0);
        assert_eq!(summary.up, 0);
        assert_eq!(summary.down, 0);
        assert_eq!(summary.up_rate_pct, None);
        assert_eq!(summary.avg_up_chars, None);
        assert_eq!(summary.avg_down_chars, None);
        assert!(summary.reason_counts.is_empty());
        assert!(summary.recent_down_samples.is_empty());

        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(feedback_log_path(&home), "\n   \n").unwrap();
        let empty_file = summarize_feedback(&home, 7, BASE_NOW_MS);
        assert_eq!(empty_file.total, 0);
        assert_eq!(empty_file.up_rate_pct, None);
        assert_eq!(active_feedback_calibration_cue(&home, BASE_NOW_MS), None);
    }

    #[test]
    fn active_feedback_calibration_cue_ranks_recent_reasons_and_ignores_skip() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("moss");
        let now_iso = rfc3339(BASE_NOW_MS - 60_000);
        for (id, tag) in [
            ("m1", "too_long"),
            ("m2", "too_long"),
            ("m3", "echoing"),
            ("m4", "skip"),
        ] {
            append_feedback_entry(
                &home,
                &FeedbackEntry {
                    at: now_iso.clone(),
                    msg_id: id.into(),
                    rating: "down".into(),
                    reply_chars: Some(280),
                    reply_preview: Some("sample".into()),
                    surface: Some("dm".into()),
                    reason_tag: Some(tag.into()),
                },
            )
            .unwrap();
        }
        let cue = active_feedback_calibration_cue(&home, BASE_NOW_MS).unwrap();
        assert_eq!(
            cue,
            "recent Owner feedback: avoid too_long (2x), echoing (1x)"
        );
    }

    #[test]
    fn parses_legacy_three_field_jsonl_alongside_enriched_rows() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("moss");
        std::fs::create_dir_all(&home).unwrap();

        let t1 = rfc3339(BASE_NOW_MS - 3_600_000);
        let t2 = rfc3339(BASE_NOW_MS - 1_800_000);
        let t3 = rfc3339(BASE_NOW_MS - 600_000);
        let legacy_lines = [
            format!(r#"{{"at":"{t1}","msg_id":"m-legacy-1","rating":"up"}}"#),
            format!(r#"{{"at":"{t2}","msg_id":"m-legacy-2","rating":"positive"}}"#),
            format!(r#"{{"at":"{t3}","msg_id":"m-legacy-3","rating":"negative"}}"#),
            "{corrupt json line".to_string(),
        ];
        std::fs::write(feedback_log_path(&home), legacy_lines.join("\n") + "\n").unwrap();

        append_feedback_entry(
            &home,
            &FeedbackEntry {
                at: rfc3339(BASE_NOW_MS - 60_000),
                msg_id: "m-new-1".into(),
                rating: "down".into(),
                reply_chars: Some(920),
                reply_preview: Some("Verbose explanation that ran too long.".into()),
                surface: Some("dm".into()),
                reason_tag: Some("too_long".into()),
            },
        )
        .unwrap();

        let s = summarize_feedback(&home, 7, BASE_NOW_MS);
        assert_eq!(s.total, 4);
        assert_eq!(s.up, 2);
        assert_eq!(s.down, 2);
        assert_eq!(s.up_rate_pct, Some(50.0));
        assert_eq!(s.avg_up_chars, None);
        assert_eq!(s.avg_down_chars, Some(920));
        assert_eq!(s.reason_counts.get("too_long"), Some(&1));
        assert_eq!(s.recent_down_samples.len(), 2);
        assert_eq!(s.recent_down_samples[0].msg_id, "m-new-1");
        assert_eq!(s.recent_down_samples[1].msg_id, "m-legacy-3");
    }

    #[test]
    fn merges_reason_tag_updates_by_msg_id_keeping_richest_preview_and_chars() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("moss");

        append_feedback_entry(
            &home,
            &FeedbackEntry {
                at: rfc3339(BASE_NOW_MS - 120_000),
                msg_id: "msg-42".into(),
                rating: "down".into(),
                reply_chars: Some(840),
                reply_preview: Some("Long structured essay with headings and filler.".into()),
                surface: Some("dm".into()),
                reason_tag: None,
            },
        )
        .unwrap();

        // First reason tag click, then updated to a more specific reason tag.
        assert!(update_feedback_reason(
            &home,
            "msg-42",
            "too_long",
            &rfc3339(BASE_NOW_MS - 90_000),
        )
        .unwrap());
        assert!(
            update_feedback_reason(&home, "msg-42", "too_ai", &rfc3339(BASE_NOW_MS - 30_000),)
                .unwrap()
        );

        // Blank msg_id / reason_tag is a no-op returning Ok(false).
        assert!(!update_feedback_reason(&home, "", "other", &rfc3339(BASE_NOW_MS)).unwrap());
        assert!(!update_feedback_reason(&home, "msg-42", "   ", &rfc3339(BASE_NOW_MS)).unwrap());

        let s = summarize_feedback(&home, 30, BASE_NOW_MS);
        assert_eq!(s.total, 1, "updates for the same msg_id must deduplicate");
        assert_eq!(s.down, 1);
        assert_eq!(s.up, 0);
        assert_eq!(s.up_rate_pct, Some(0.0));
        assert_eq!(s.avg_down_chars, Some(840));
        assert_eq!(s.reason_counts.len(), 1);
        assert_eq!(s.reason_counts.get("too_ai"), Some(&1));
        assert_eq!(s.recent_down_samples.len(), 1);
        assert_eq!(s.recent_down_samples[0].msg_id, "msg-42");
        assert_eq!(s.recent_down_samples[0].reply_chars, Some(840));
        assert_eq!(
            s.recent_down_samples[0].reply_preview.as_deref(),
            Some("Long structured essay with headings and filler.")
        );
        assert_eq!(
            s.recent_down_samples[0].reason_tag.as_deref(),
            Some("too_ai")
        );
    }

    #[test]
    fn filters_by_window_and_caps_recent_down_samples_at_five() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("moss");

        // Outside 7-day window (10 days old) -> excluded when since_days == 7.
        append_feedback_entry(
            &home,
            &FeedbackEntry {
                at: rfc3339(BASE_NOW_MS - 10 * MS_PER_DAY),
                msg_id: "m-old".into(),
                rating: "up".into(),
                reply_chars: Some(200),
                reply_preview: Some("old ok".into()),
                surface: Some("dm".into()),
                reason_tag: None,
            },
        )
        .unwrap();

        // Inside 7-day window: 2 ups and 6 downs.
        for i in 0..2usize {
            append_feedback_entry(
                &home,
                &FeedbackEntry {
                    at: rfc3339(BASE_NOW_MS - (i as i64 + 1) * 3_600_000),
                    msg_id: format!("m-up-{i}"),
                    rating: "up".into(),
                    reply_chars: Some(100 + i * 100), // 100, 200 -> avg 150
                    reply_preview: Some(format!("concise reply {i}")),
                    surface: Some("dm".into()),
                    reason_tag: None,
                },
            )
            .unwrap();
        }
        for i in 0..6usize {
            append_feedback_entry(
                &home,
                &FeedbackEntry {
                    at: rfc3339(BASE_NOW_MS - (6 - i as i64) * 60_000),
                    msg_id: format!("m-down-{i}"),
                    rating: "down".into(),
                    reply_chars: Some(600),
                    reply_preview: Some(format!("down sample {i}")),
                    surface: Some("dm".into()),
                    reason_tag: Some(if i % 2 == 0 { "inaccurate" } else { "too_long" }.into()),
                },
            )
            .unwrap();
        }

        let s7 = summarize_feedback(&home, 7, BASE_NOW_MS);
        assert_eq!(s7.total, 8);
        assert_eq!(s7.up, 2);
        assert_eq!(s7.down, 6);
        assert_eq!(s7.up_rate_pct, Some(25.0));
        assert_eq!(s7.avg_up_chars, Some(150));
        assert_eq!(s7.avg_down_chars, Some(600));
        assert_eq!(s7.reason_counts.get("inaccurate"), Some(&3));
        assert_eq!(s7.reason_counts.get("too_long"), Some(&3));
        assert_eq!(s7.recent_down_samples.len(), 5);
        // Newest-first ordering: m-down-5 down to m-down-1.
        assert_eq!(s7.recent_down_samples[0].msg_id, "m-down-5");
        assert_eq!(s7.recent_down_samples[4].msg_id, "m-down-1");

        // Widening to 30 days includes m-old.
        let s30 = summarize_feedback(&home, 30, BASE_NOW_MS);
        assert_eq!(s30.total, 9);
        assert_eq!(s30.up, 3);
    }

    #[test]
    fn redacts_secrets_clamps_preview_and_refuses_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("moss");

        let long_secret = format!(
            "Token {} {}",
            concat!("xox", "b-1234567890-abcdef123456"),
            "detail ".repeat(40)
        );
        append_feedback_entry(
            &home,
            &FeedbackEntry {
                at: rfc3339(BASE_NOW_MS),
                msg_id: "m-sec".into(),
                rating: "down".into(),
                reply_chars: Some(500),
                reply_preview: Some(long_secret),
                surface: Some("dm".into()),
                reason_tag: Some("other".into()),
            },
        )
        .unwrap();

        let disk_raw = std::fs::read_to_string(feedback_log_path(&home)).unwrap();
        assert!(
            !disk_raw.contains("xoxb-"),
            "secret must be redacted before disk write: {disk_raw}"
        );
        assert!(disk_raw.contains("[REDACTED]"), "{disk_raw}");

        let s = summarize_feedback(&home, 30, BASE_NOW_MS);
        let preview = s.recent_down_samples[0].reply_preview.as_deref().unwrap();
        assert!(preview.chars().count() <= MAX_PREVIEW_CHARS);
        assert!(preview.contains("[REDACTED]"));
        assert!(!preview.contains("xoxb-"));

        // Refuses symlinked feedback-log.jsonl on both write and read.
        let home2 = dir.path().join("moss-symlink");
        std::fs::create_dir_all(&home2).unwrap();
        let outside = dir.path().join("outside.jsonl");
        std::fs::write(
            &outside,
            format!(
                r#"{{"at":"{}","msg_id":"m-ext","rating":"up"}}"#,
                rfc3339(BASE_NOW_MS)
            ) + "\n",
        )
        .unwrap();
        symlink(&outside, feedback_log_path(&home2)).unwrap();

        assert!(append_feedback_entry(
            &home2,
            &FeedbackEntry {
                at: rfc3339(BASE_NOW_MS),
                msg_id: "m-x".into(),
                rating: "up".into(),
                reply_chars: None,
                reply_preview: None,
                surface: None,
                reason_tag: None,
            },
        )
        .is_err());
        assert_eq!(summarize_feedback(&home2, 30, BASE_NOW_MS).total, 0);
    }
}
