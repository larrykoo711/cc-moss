//! `moss::dream`: Idle sleep-time consolidation & self-evolution data model,
//! Plane-A private persistence (`<state>/moss/dream/`), eligibility gate,
//! deterministic collectors, and safe incremental consolidation helpers.
//!
//! Safety invariants:
//! - Strictly Plane A (`OwnerPrivate`); never exposed to Plane B channel workers.
//! - Read-only base invariant: Dream NEVER modifies built-in skills or `SOUL.md`.
//! - Zero OwnerMain context bloat: runs deterministically in Rust and (optionally)
//!   via an isolated short-lived subprocess, never injecting maintenance prompts
//!   into OwnerMain's live conversation history.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

use crate::ask::parse_time;
use crate::brain::contacts::{
    get_contact, list_contacts, normalize_language, normalize_mbti, normalize_mbti_confidence,
    upsert_contact, ContactCard, ContactUpdate,
};
use crate::brain::CallerScope;
use crate::config::DreamConfig;
use crate::debug::{log_dir_for_state, read_events, DebugLevel, EventFilter};
use crate::fs_atomic::write_atomic_private;
use crate::moss;
use crate::moss::act::read_audit_entries;
use crate::moss::chat;
use crate::moss::feedback::{normalize_rating, summarize_feedback};
use crate::moss::inspect::redact as inspect_redact;
use crate::moss::topic_share::{collect_active_topics, DreamTopicContext, DreamTopicShare};
use crate::registry::Registry;
use crate::slack::{self, redact_text};
use crate::slot::Status;
use crate::stale_binary::{inspect_pid, BinaryState};
use crate::store_dir::ensure_private_dir;
use crate::todos::TodoStore;

/// Maximum retained historical Dream run JSON files under `<state>/moss/dream/runs/`.
pub const MAX_RETAINED_RUNS: usize = 30;

/// Relative path inside `<state>/moss/` where Dream writes incremental memory notes.
pub const DREAM_NOTES_REL: &str = "memory/dream-notes.md";

/// 24 hours in milliseconds for Stage-1 lookback scans.
pub const DREAM_LOOKBACK_MS: i64 = 86_400_000;

/// 30 days in milliseconds for stale staging/temp file cleanup.
pub const STAGING_PRUNE_AGE_MS: i64 = 30 * 86_400_000;

/// Minimum cooldown between Owner-facing Dream stories (72 hours) so stories stay rare and delightful.
pub const DREAM_STORY_MIN_INTERVAL_MS: i64 = 72 * 3_600_000;

/// Maximum age before a deferred overnight Dream story expires without sending (18 hours).
pub const DREAM_STORY_MAX_AGE_MS: i64 = 18 * 3_600_000;

/// Plain-text assistant reply character threshold flagging L2/L3 delivery candidates.
const VOICE_MAX_PLAIN_CHARS: usize = 1_400;

/// Plain-text assistant reply line threshold flagging L2/L3 delivery candidates.
const VOICE_MAX_PLAIN_LINES: usize = 28;

/// Outbox Markdown brief character threshold flagging brief bloat (target: ≤650-char Executive Pyramid).
const OUTBOX_BRIEF_MAX_CHARS: usize = 900;

/// Outbox Markdown brief non-empty line threshold flagging brief bloat.
const OUTBOX_BRIEF_MAX_NON_EMPTY_LINES: usize = 40;

/// Maximum number of most-recent staged outbox `.md` briefs scanned per Dream cycle.
const OUTBOX_BRIEF_SCAN_CAP: usize = 20;

/// Maximum byte size read from a single outbox `.md` file during Dream bloat audit (256 KiB).
const OUTBOX_BRIEF_MAX_READ_BYTES: u64 = 256 * 1024;

/// Residual mechanical/internal template phrases audited by `SlackVoice`.
const ROBOTIC_VOICE_TEMPLATES: &[(&str, &str)] = &[
    ("回「", "bracketed-reply-prompt"),
    ("点一下确认就生效", "mechanical-confirm-copy"),
    ("有进展马上同步你", "canned-progress-filler"),
    ("Host Mac reboot", "raw-host-reboot-banner"),
    ("API error (attempt", "raw-api-retry-error"),
    ("本机", "internal-host-wording"),
    ("moss-kube", "internal-codename"),
    ("USER.md", "internal-filename"),
    ("PERSONA_DIALS.md", "internal-filename"),
    ("slot_id", "internal-field-name"),
];

/// How a Dream cycle was triggered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DreamTrigger {
    Scheduled,
    Manual,
}

impl DreamTrigger {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Scheduled => "scheduled",
            Self::Manual => "manual",
        }
    }
}

/// Execution mode for a Dream cycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DreamMode {
    /// Deterministic Stage 1 + isolated reflection Stage 2.
    Hybrid,
    /// Stage 1 deterministic collectors & safe hygiene only (`--no-llm`, offline, or dry-run).
    DeterministicOnly,
}

impl DreamMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Hybrid => "hybrid",
            Self::DeterministicOnly => "deterministic_only",
        }
    }
}

/// Final outcome status for a Dream cycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DreamStatus {
    Completed,
    Skipped,
    Failed,
}

impl DreamStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Completed => "completed",
            Self::Skipped => "skipped",
            Self::Failed => "failed",
        }
    }
}

/// The 4 orthogonal Phase-1 Moss Dream modules.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DreamModuleId {
    MemorySpace,
    SlackVoice,
    Colleagues,
    FleetOps,
}

impl DreamModuleId {
    pub const ALL: [Self; 4] = [
        Self::MemorySpace,
        Self::SlackVoice,
        Self::Colleagues,
        Self::FleetOps,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::MemorySpace => "memory_space",
            Self::SlackVoice => "slack_voice",
            Self::Colleagues => "colleagues",
            Self::FleetOps => "fleet_ops",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "memory" | "memory_space" | "space" => Some(Self::MemorySpace),
            "voice" | "slack_voice" | "slack" => Some(Self::SlackVoice),
            "colleagues" | "colleague" | "contacts" | "mbti" => Some(Self::Colleagues),
            "ops" | "fleet" | "fleet_ops" | "retro" => Some(Self::FleetOps),
            _ => None,
        }
    }

    pub fn display_label(self, zh: bool) -> &'static str {
        match (self, zh) {
            (Self::MemorySpace, true) => "记忆与空间整理",
            (Self::MemorySpace, false) => "Memory & Space",
            (Self::SlackVoice, true) => "Slack 表达复盘",
            (Self::SlackVoice, false) => "Slack Voice",
            (Self::Colleagues, true) => "同事画像演进",
            (Self::Colleagues, false) => "Colleague Intelligence",
            (Self::FleetOps, true) => "机队与运维复盘",
            (Self::FleetOps, false) => "Fleet & Ops Retro",
        }
    }
}

/// Per-module outcome inside a [`DreamReport`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DreamModuleSummary {
    pub module: DreamModuleId,
    pub enabled: bool,
    pub findings_count: usize,
    pub actions_count: usize,
    pub summary: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub highlights: Vec<String>,
}

/// Complete record of a single Dream cycle persisted under `runs/<run_id>.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DreamReport {
    pub run_id: String,
    pub started_at_ms: i64,
    pub finished_at_ms: i64,
    pub trigger: DreamTrigger,
    pub mode: DreamMode,
    pub status: DreamStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skip_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default)]
    pub dry_run: bool,
    #[serde(default)]
    pub modules: Vec<DreamModuleSummary>,
    #[serde(default)]
    pub actions_applied: Vec<String>,
    #[serde(default)]
    pub proposals_created: Vec<String>,
    #[serde(default)]
    pub digest_markdown: String,
    #[serde(default)]
    pub digest_delivered: bool,
    #[serde(default)]
    pub worth_sharing: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dream_story: Option<String>,
}

impl DreamReport {
    pub fn total_findings(&self) -> usize {
        self.modules.iter().map(|m| m.findings_count).sum()
    }

    pub fn total_actions(&self) -> usize {
        self.actions_applied.len()
    }

    /// True when the cycle uncovered actionable findings, applied improvements,
    /// or created evolution proposals worth surfacing in the private console archive.
    pub fn has_noteworthy_signal(&self) -> bool {
        self.status == DreamStatus::Completed
            && (self.total_findings() > 0
                || !self.actions_applied.is_empty()
                || !self.proposals_created.is_empty())
    }

    /// True ONLY when this Dream cycle produced a genuinely high-value breakthrough
    /// with a validated, leak-free artistic dream story suitable for Owner daytime DM.
    ///
    /// Deterministic-only runs, routine hygiene, and ordinary findings stay 100% silent on Slack.
    pub fn has_high_value_story(&self) -> bool {
        self.status == DreamStatus::Completed
            && self.mode == DreamMode::Hybrid
            && self.worth_sharing
            && self
                .dream_story
                .as_deref()
                .and_then(validate_dream_story)
                .is_some()
            && (!self.proposals_created.is_empty() || self.actions_applied.len() >= 2)
    }
}

/// Durable summary state persisted at `<state>/moss/dream/state.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DreamState {
    pub last_run_at_ms: Option<i64>,
    pub last_run_id: Option<String>,
    pub last_status: Option<DreamStatus>,
    pub last_trigger: Option<DreamTrigger>,
    pub consecutive_failures: u32,
    pub total_runs: u64,
    pub pending_digest_run_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_story_sent_at_ms: Option<i64>,
}

/// Result of evaluating whether a scheduled Dream cycle may run right now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DreamEligibility {
    pub eligible: bool,
    pub reason: String,
    pub next_eligible_at_ms: Option<i64>,
}

/// Inputs required to evaluate scheduled Dream eligibility.
#[derive(Debug, Clone, Copy)]
pub struct DreamGateInput {
    pub host_mode_enabled: bool,
    pub network_offline: bool,
    pub local_hour: u8,
    pub now_ms: i64,
    pub last_human_activity_ms: Option<i64>,
    pub owner_turn_active: bool,
}

/// Deterministic eligibility gate for scheduled Moss Dream cycles.
pub fn evaluate_dream_eligibility(
    cfg: DreamConfig,
    state: &DreamState,
    input: DreamGateInput,
) -> DreamEligibility {
    let cfg = cfg.clamped();
    if !input.host_mode_enabled {
        return DreamEligibility {
            eligible: false,
            reason: "host_mode_disabled".into(),
            next_eligible_at_ms: None,
        };
    }
    if !cfg.enabled {
        return DreamEligibility {
            eligible: false,
            reason: "dream_disabled".into(),
            next_eligible_at_ms: None,
        };
    }
    if input.network_offline {
        return DreamEligibility {
            eligible: false,
            reason: "network_offline".into(),
            next_eligible_at_ms: None,
        };
    }
    if !cfg.in_window(input.local_hour) {
        return DreamEligibility {
            eligible: false,
            reason: format!(
                "outside_window_{:02}:00-{:02}:00",
                cfg.window_start_hour, cfg.window_end_hour
            ),
            next_eligible_at_ms: None,
        };
    }
    let interval_ms = i64::from(cfg.min_interval_hours) * 3_600_000;
    if let Some(last) = state.last_run_at_ms {
        let next = last.saturating_add(interval_ms);
        if input.now_ms < next {
            return DreamEligibility {
                eligible: false,
                reason: "interval_not_elapsed".into(),
                next_eligible_at_ms: Some(next),
            };
        }
    }
    if input.owner_turn_active {
        return DreamEligibility {
            eligible: false,
            reason: "owner_turn_active".into(),
            next_eligible_at_ms: None,
        };
    }
    let idle_ms = i64::from(cfg.min_idle_mins) * 60_000;
    if let Some(last_human) = input.last_human_activity_ms {
        let ready_at = last_human.saturating_add(idle_ms);
        if input.now_ms < ready_at {
            return DreamEligibility {
                eligible: false,
                reason: "idle_threshold_not_met".into(),
                next_eligible_at_ms: Some(ready_at),
            };
        }
    }
    DreamEligibility {
        eligible: true,
        reason: "ready".into(),
        next_eligible_at_ms: None,
    }
}

/// Compact Stage-1 evidence bundle fed into the optional isolated Stage-2
/// reflection pass (kept small & redacted — never raw dumps).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DreamEvidenceBundle {
    pub generated_at_ms: i64,
    pub host_mode: bool,
    pub memory_space_notes: Vec<String>,
    pub slack_voice_notes: Vec<String>,
    pub colleague_notes: Vec<String>,
    pub fleet_ops_notes: Vec<String>,
    /// Joined Slack Topic channels (`C`/`G`) and verified members available for optional
    /// cross-Topic proactive value sharing.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub active_topics: Vec<DreamTopicContext>,
}

/// Structured output returned by an isolated Stage-2 LLM reflection pass.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct DreamReflection {
    /// Short, clean memory consolidation bullets to append to `memory/dream-notes.md`.
    pub memory_notes: Vec<String>,
    /// Safe colleague profile refinements (only `language` / `mbti` / `mbti_confidence` / `mbti_notes`).
    pub colleague_updates: Vec<DreamColleagueHint>,
    /// Optional high-impact self-upgrade ideas (routed as proposals, NEVER auto-editing base skills).
    pub upgrade_ideas: Vec<String>,
    /// Optional private summary for the local console archive (NEVER sent to Slack).
    pub morning_digest: Option<String>,
    /// True ONLY when this Dream yielded a genuinely major upgrade or breakthrough worth sharing.
    pub worth_sharing: bool,
    /// Brief, warm, lightly humorous, artistically stylized human dream story (never ops/telemetry).
    pub dream_story: Option<String>,
    /// Optional cross-Topic proactive shares (default empty; strictly gated by deterministic guardrails).
    #[serde(default)]
    pub topic_shares: Vec<DreamTopicShare>,
}

/// Safe colleague enrichment hint emitted by Stage 1 or Stage 2.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DreamColleagueHint {
    pub user_id: String,
    pub language: Option<String>,
    pub mbti: Option<String>,
    pub mbti_confidence: Option<String>,
    pub mbti_notes: Option<String>,
}

/// File-backed Plane-A store under `<state>/moss/dream/`.
pub struct DreamStore {
    root: PathBuf,
}

impl DreamStore {
    pub fn new(state_dir: &Path) -> Self {
        Self {
            root: moss::home_dir(state_dir).join("dream"),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn state_path(&self) -> PathBuf {
        self.root.join("state.json")
    }

    pub fn runs_dir(&self) -> PathBuf {
        self.root.join("runs")
    }

    pub fn latest_digest_path(&self) -> PathBuf {
        self.root.join("latest-digest.md")
    }

    pub fn load_state(&self) -> DreamState {
        let Ok(raw) = std::fs::read_to_string(self.state_path()) else {
            return DreamState::default();
        };
        serde_json::from_str(&raw).unwrap_or_default()
    }

    pub fn save_state(&self, state: &DreamState) -> Result<()> {
        ensure_private_dir(&self.root)?;
        let bytes = serde_json::to_vec_pretty(state)?;
        write_atomic_private(&self.state_path(), &bytes)
            .with_context(|| format!("failed to write {}", self.state_path().display()))
    }

    pub fn save_report(&self, report: &DreamReport) -> Result<PathBuf> {
        let runs_dir = self.runs_dir();
        ensure_private_dir(&runs_dir)?;
        let safe_id: String = report
            .run_id
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .collect();
        let filename = if safe_id.is_empty() {
            format!("dream-{}.json", report.started_at_ms)
        } else {
            format!("{safe_id}.json")
        };
        let path = runs_dir.join(filename);
        let bytes = serde_json::to_vec_pretty(report)?;
        write_atomic_private(&path, &bytes)
            .with_context(|| format!("failed to write {}", path.display()))?;

        if !report.digest_markdown.trim().is_empty() && !report.dry_run {
            let _ = write_atomic_private(
                &self.latest_digest_path(),
                report.digest_markdown.as_bytes(),
            );
        }
        self.prune_old_runs();
        Ok(path)
    }

    pub fn load_report(&self, run_id: &str) -> Option<DreamReport> {
        let safe_id: String = run_id
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .collect();
        if safe_id.is_empty() {
            return None;
        }
        let path = self.runs_dir().join(format!("{safe_id}.json"));
        let raw = std::fs::read_to_string(path).ok()?;
        serde_json::from_str(&raw).ok()
    }

    /// List recent Dream reports sorted newest-first (`started_at_ms` descending).
    pub fn list_reports(&self, limit: usize) -> Vec<DreamReport> {
        let Ok(rd) = std::fs::read_dir(self.runs_dir()) else {
            return Vec::new();
        };
        let mut reports: Vec<DreamReport> = rd
            .flatten()
            .filter(|e| e.path().extension().and_then(|s| s.to_str()) == Some("json"))
            .filter_map(|e| {
                let raw = std::fs::read_to_string(e.path()).ok()?;
                serde_json::from_str::<DreamReport>(&raw).ok()
            })
            .collect();
        reports.sort_by_key(|a| std::cmp::Reverse(a.started_at_ms));
        reports.truncate(limit);
        reports
    }

    pub fn latest_report(&self) -> Option<DreamReport> {
        self.list_reports(1).into_iter().next()
    }

    fn prune_old_runs(&self) {
        let Ok(rd) = std::fs::read_dir(self.runs_dir()) else {
            return;
        };
        let mut entries: Vec<(i64, PathBuf)> = rd
            .flatten()
            .filter(|e| e.path().extension().and_then(|s| s.to_str()) == Some("json"))
            .map(|e| {
                let p = e.path();
                let ts = std::fs::read_to_string(&p)
                    .ok()
                    .and_then(|r| serde_json::from_str::<DreamReport>(&r).ok())
                    .map(|r| r.started_at_ms)
                    .unwrap_or(0);
                (ts, p)
            })
            .collect();
        if entries.len() <= MAX_RETAINED_RUNS {
            return;
        }
        entries.sort_by_key(|a| std::cmp::Reverse(a.0));
        for (_, old) in entries.into_iter().skip(MAX_RETAINED_RUNS) {
            let _ = std::fs::remove_file(old);
        }
    }
}

/// Build a concise, warm, zero-leak deterministic Morning Digest in Host first-person voice.
pub fn render_deterministic_digest(report: &DreamReport, zh: bool) -> String {
    let mut lines: Vec<String> = Vec::new();
    if zh {
        lines.push("昨晚趁空闲顺手把我这边整理了一下：".into());
    } else {
        lines.push("While things were quiet overnight, I tidied up a few items on my side:".into());
    }

    for m in &report.modules {
        if !m.enabled {
            continue;
        }
        if m.findings_count == 0 && m.actions_count == 0 {
            continue;
        }
        let label = m.module.display_label(zh);
        lines.push(format!("- **{label}**：{}", m.summary));
        for h in m.highlights.iter().take(2) {
            lines.push(format!("  - {h}"));
        }
    }

    if !report.actions_applied.is_empty() {
        let header = if zh {
            format!("- **已自动收口**（{} 项）：", report.actions_applied.len())
        } else {
            format!(
                "- **Auto-tidied** ({} item(s)):",
                report.actions_applied.len()
            )
        };
        lines.push(header);
        for act in report.actions_applied.iter().take(3) {
            lines.push(format!("  - {act}"));
        }
    }

    if !report.proposals_created.is_empty() {
        let header = if zh {
            format!(
                "- **待你拍板的进化建议**（{} 项）：",
                report.proposals_created.len()
            )
        } else {
            format!(
                "- **Self-upgrade ideas awaiting your call** ({} item(s)):",
                report.proposals_created.len()
            )
        };
        lines.push(header);
        for prop in report.proposals_created.iter().take(3) {
            lines.push(format!("  - {prop}"));
        }
    }

    if lines.len() == 1 {
        if zh {
            return "昨晚趁空闲巡了一圈记忆、表达、同事画像和运行状态，一切都很干净，没什么需要你操心的。".into();
        }
        return "Did a quiet sweep across memory, voice quality, colleague notes, and fleet health overnight — everything looks clean and nothing needs your attention.".into();
    }

    lines.join("\n")
}

// ------------------------------------------------------------------ Hygiene & Safety Helpers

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

fn is_regular_no_follow(path: &Path) -> Option<std::fs::Metadata> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return None;
    }
    Some(meta)
}

fn is_dir_no_follow(path: &Path) -> bool {
    std::fs::symlink_metadata(path)
        .map(|m| !m.file_type().is_symlink() && m.file_type().is_dir())
        .unwrap_or(false)
}

fn file_mtime_ms(meta: &std::fs::Metadata) -> Option<i64> {
    let modified = meta.modified().ok()?;
    let dur = modified.duration_since(std::time::UNIX_EPOCH).ok()?;
    i64::try_from(dur.as_millis()).ok()
}

fn is_crockford_ulid_token(token: &str) -> bool {
    if token.len() != 26 {
        return false;
    }
    let bytes = token.as_bytes();
    if bytes[0] != b'0' {
        return false;
    }
    let mut has_digit = false;
    let mut has_alpha = false;
    for &b in bytes {
        let valid = matches!(
            b,
            b'0'..=b'9'
                | b'A'..=b'H'
                | b'J'..=b'K'
                | b'M'..=b'N'
                | b'P'..=b'T'
                | b'V'..=b'Z'
        );
        if !valid {
            return false;
        }
        if b.is_ascii_digit() {
            has_digit = true;
        } else {
            has_alpha = true;
        }
    }
    has_digit && has_alpha
}

/// Returns `true` when `text` contains internal implementation artifacts that MUST NEVER
/// appear in an Owner-facing Morning Digest or persisted Dream note (absolute host paths,
/// internal config/prompt filenames, 26-char ULIDs, or secret prefixes).
pub fn contains_internal_leak(text: &str) -> bool {
    const FORBIDDEN_MARKERS: &[&str] = &[
        "/Users/",
        "/home/",
        "/private/",
        "/var/",
        "/tmp/",
        "C:\\",
        "SOUL.md",
        "PERSONA_DIALS.md",
        "USER.md",
        "config.toml",
        "registry.db",
        "chat.jsonl",
        "audit.jsonl",
        "slot_id",
        "moss-kube",
        "xoxb-",
        "xapp-",
        "sk-ant-",
        "ghp_",
    ];
    if FORBIDDEN_MARKERS.iter().any(|m| text.contains(m)) {
        return true;
    }
    text.split(|c: char| !c.is_ascii_alphanumeric())
        .any(is_crockford_ulid_token)
}

/// Ops, audit, telemetry, and robotic greeting phrases that MUST NEVER appear
/// inside an Owner-facing Dream story.
const FORBIDDEN_DREAM_STORY_PHRASES: &[&str] = &[
    "夜间复盘",
    "今天的重点",
    "零报错",
    "报错",
    "非致命",
    "告警",
    "日志里",
    "运行中任务",
    "待办在跟进",
    "记忆空间",
    "外发简报",
    "表情回应",
    "巡检",
    "帮你整理好了",
    "新的一天祝你顺心",
    "有需要随时叫我",
    "morning summary",
    "zero errors",
    "warnings in logs",
    "running tasks",
    "audit report",
    "non-fatal",
];

fn is_dream_story_list_line(trimmed: &str) -> bool {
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

/// Validate and normalize an artistic Dream story before Owner daytime delivery.
///
/// Rejects empty or overly long (>280 chars) text, internal leaks, bulleted or
/// numbered list lines, and ops/audit/telemetry phrasing.
pub fn validate_dream_story(raw: &str) -> Option<String> {
    let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");
    let trimmed = normalized.trim();
    if trimmed.is_empty() {
        return None;
    }

    let mut lines: Vec<&str> = Vec::new();
    let mut blank_run = 0usize;
    for line in trimmed.lines() {
        let clean_line = line.trim_end();
        if clean_line.trim().is_empty() {
            blank_run += 1;
            if blank_run == 1 {
                lines.push("");
            }
        } else {
            blank_run = 0;
            lines.push(clean_line);
        }
    }
    let cleaned = lines.join("\n").trim().to_string();
    if cleaned.is_empty() || cleaned.chars().count() > 280 {
        return None;
    }
    if contains_internal_leak(&cleaned) {
        return None;
    }
    if cleaned
        .lines()
        .any(|line| is_dream_story_list_line(line.trim_start()))
    {
        return None;
    }
    let lower = cleaned.to_lowercase();
    if FORBIDDEN_DREAM_STORY_PHRASES
        .iter()
        .any(|phrase| lower.contains(phrase))
    {
        return None;
    }
    Some(cleaned)
}

/// Return `true` strictly during Owner's daytime waking window (`09:15 <= local < 20:30`).
///
/// Overnight and early-morning hours (`00:00–09:14` and `20:30–23:59`) are ALWAYS blocked.
pub fn is_owner_daytime_story_window(local_hour: u8, local_minute: u8) -> bool {
    if local_hour > 23 || local_minute > 59 {
        return false;
    }
    const START_MINS: u16 = 9 * 60 + 15; // 09:15 (555)
    const END_MINS: u16 = 20 * 60 + 30; // 20:30 (1230)
    let mins = u16::from(local_hour) * 60 + u16::from(local_minute);
    (START_MINS..END_MINS).contains(&mins)
}

/// Redact secrets, strip absolute filesystem paths and raw ULIDs, collapse whitespace,
/// and clamp to `max_chars` so Dream evidence bundles stay compact and leak-free.
pub fn sanitize_dream_snippet(raw: &str, max_chars: usize) -> String {
    let redacted = inspect_redact(&redact_text(raw));
    let mut tokens: Vec<String> = Vec::new();
    for tok in redacted.split_whitespace() {
        let cleaned_tok = if tok.starts_with("/Users/")
            || tok.starts_with("/home/")
            || tok.starts_with("/private/")
            || tok.starts_with("/var/")
            || tok.starts_with("/tmp/")
        {
            "<path>"
        } else if tok.trim_matches(|c: char| !c.is_ascii_alphanumeric()).len() == 26
            && is_crockford_ulid_token(tok.trim_matches(|c: char| !c.is_ascii_alphanumeric()))
        {
            "<id>"
        } else {
            tok
        };
        tokens.push(cleaned_tok.to_string());
    }
    let joined = tokens.join(" ");
    let mut out: String = joined
        .chars()
        .filter(|c| !c.is_control())
        .take(max_chars)
        .collect();
    if joined.chars().count() > max_chars && max_chars > 3 {
        out = out.chars().take(max_chars - 1).collect();
        out.push('…');
    }
    out.trim().to_string()
}

fn normalize_bullet_key(line: &str) -> Option<String> {
    let trimmed = line.trim();
    let body = trimmed
        .strip_prefix("- ")
        .or_else(|| trimmed.strip_prefix("* "))
        .or_else(|| trimmed.strip_prefix("• "))?;
    let collapsed = body
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    (!collapsed.is_empty()).then_some(collapsed)
}

fn count_duplicate_bullets(content: &str) -> (usize, Vec<String>) {
    let mut seen = HashSet::new();
    let mut dup_count = 0usize;
    let mut samples = Vec::new();
    for line in content.lines() {
        if let Some(key) = normalize_bullet_key(line) {
            if !seen.insert(key) {
                dup_count += 1;
                if samples.len() < 3 {
                    samples.push(sanitize_dream_snippet(line.trim(), 80));
                }
            }
        }
    }
    (dup_count, samples)
}

fn deduplicate_bullets_in_text(content: &str) -> (String, usize) {
    let mut seen = HashSet::new();
    let mut out_lines: Vec<&str> = Vec::new();
    let mut removed = 0usize;
    for line in content.lines() {
        if let Some(key) = normalize_bullet_key(line) {
            if !seen.insert(key) {
                removed += 1;
                continue;
            }
        }
        out_lines.push(line);
    }
    let mut rebuilt = out_lines.join("\n");
    if content.ends_with('\n') && !rebuilt.ends_with('\n') {
        rebuilt.push('\n');
    }
    (rebuilt, removed)
}

/// Safely append deduplicated concise bullets to `<state>/moss/memory/dream-notes.md`.
///
/// Creates `<state>/moss/memory/` privately if absent, refuses symlinks, never touches
/// `SOUL.md` or read-only built-in skills, and returns the count of newly appended notes.
pub fn append_dream_notes(state_dir: &Path, date_label: &str, notes: &[String]) -> Result<usize> {
    if notes.is_empty() {
        return Ok(0);
    }
    let moss_home = moss::home_dir(state_dir);
    reject_symlink(&moss_home, "moss home")?;
    ensure_private_dir(&moss_home)?;
    let notes_path = moss_home.join(DREAM_NOTES_REL);
    let memory_dir = notes_path
        .parent()
        .context("dream-notes.md missing parent directory")?;
    reject_symlink(memory_dir, "moss memory dir")?;
    ensure_private_dir(memory_dir)?;
    reject_symlink(&notes_path, DREAM_NOTES_REL)?;

    let existing = match std::fs::read_to_string(&notes_path) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e).with_context(|| format!("read {}", notes_path.display())),
    };

    let mut seen: HashSet<String> = existing.lines().filter_map(normalize_bullet_key).collect();
    let mut fresh: Vec<String> = Vec::new();
    for raw in notes {
        let trimmed = raw.trim().trim_start_matches(['-', '*', '•', ' ']).trim();
        let cleaned = sanitize_dream_snippet(trimmed, 280);
        if cleaned.is_empty() || contains_internal_leak(&cleaned) {
            continue;
        }
        let key = cleaned
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase();
        if seen.insert(key) {
            fresh.push(cleaned);
        }
    }
    if fresh.is_empty() {
        return Ok(0);
    }

    let safe_date: String = date_label
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(*c, '-' | '_' | ' ' | ':'))
        .take(32)
        .collect();
    let heading = if safe_date.is_empty() {
        "## Dream Notes".to_string()
    } else {
        format!("## {safe_date}")
    };

    let mut content = if existing.trim().is_empty() {
        String::from("# Dream Notes\n\n")
    } else {
        let mut s = existing;
        if !s.ends_with('\n') {
            s.push('\n');
        }
        s
    };

    if !content.contains(&format!("{heading}\n")) {
        if !content.ends_with("\n\n") {
            content.push('\n');
        }
        content.push_str(&heading);
        content.push('\n');
    }
    for note in &fresh {
        content.push_str(&format!("- {note}\n"));
    }

    write_atomic_private(&notes_path, content.as_bytes())
        .with_context(|| format!("write {}", notes_path.display()))?;
    Ok(fresh.len())
}

// ------------------------------------------------------------------ Stage 1 Deterministic Collectors

/// Combined output from Stage-1 deterministic collectors across enabled modules.
#[derive(Debug, Clone, Default)]
pub struct Stage1Outcome {
    pub modules: Vec<DreamModuleSummary>,
    pub actions_applied: Vec<String>,
    pub evidence: DreamEvidenceBundle,
}

impl Stage1Outcome {
    /// True when Stage 1 collected at least one redacted note worth reflecting on in Stage 2.
    pub fn has_evidence(&self) -> bool {
        !self.evidence.memory_space_notes.is_empty()
            || !self.evidence.slack_voice_notes.is_empty()
            || !self.evidence.colleague_notes.is_empty()
            || !self.evidence.fleet_ops_notes.is_empty()
    }
}

/// Run Stage-1 deterministic collectors & safe hygiene across all 4 orthogonal Dream modules.
///
/// When `dry_run == true`, NEVER mutates any file or Brain contact record.
pub fn run_stage1_collectors(
    state_dir: &Path,
    cfg: DreamConfig,
    host_mode: bool,
    now_ms: i64,
    dry_run: bool,
    only_module: Option<DreamModuleId>,
    zh: bool,
) -> Stage1Outcome {
    let mut outcome = Stage1Outcome {
        modules: Vec::with_capacity(4),
        actions_applied: Vec::new(),
        evidence: DreamEvidenceBundle {
            generated_at_ms: now_ms,
            host_mode,
            ..DreamEvidenceBundle::default()
        },
    };

    let run_mod = |m: DreamModuleId, cfg_enabled: bool| -> bool {
        match only_module {
            Some(target) => target == m,
            None => cfg_enabled,
        }
    };

    // 1. Memory & Space
    if run_mod(DreamModuleId::MemorySpace, cfg.modules.memory_space) {
        let (summary, actions, notes) = collect_memory_space(state_dir, now_ms, dry_run, zh);
        outcome.modules.push(summary);
        outcome.actions_applied.extend(actions);
        outcome.evidence.memory_space_notes.extend(notes);
    } else {
        outcome
            .modules
            .push(disabled_summary(DreamModuleId::MemorySpace, zh));
    }

    // 2. Slack Voice
    if run_mod(DreamModuleId::SlackVoice, cfg.modules.slack_voice) {
        let (summary, actions, notes) =
            collect_slack_voice_with_dry_run(state_dir, now_ms, dry_run, zh);
        outcome.modules.push(summary);
        outcome.actions_applied.extend(actions);
        outcome.evidence.slack_voice_notes.extend(notes);
    } else {
        outcome
            .modules
            .push(disabled_summary(DreamModuleId::SlackVoice, zh));
    }

    // 3. Colleagues
    if run_mod(DreamModuleId::Colleagues, cfg.modules.colleagues) {
        let (summary, actions, notes) = collect_colleagues(state_dir, now_ms, dry_run, zh);
        outcome.modules.push(summary);
        outcome.actions_applied.extend(actions);
        outcome.evidence.colleague_notes.extend(notes);
    } else {
        outcome
            .modules
            .push(disabled_summary(DreamModuleId::Colleagues, zh));
    }

    // 4. Fleet & Ops
    if run_mod(DreamModuleId::FleetOps, cfg.modules.fleet_ops) {
        let (summary, actions, notes) = collect_fleet_ops(state_dir, now_ms, zh);
        outcome.modules.push(summary);
        outcome.actions_applied.extend(actions);
        outcome.evidence.fleet_ops_notes.extend(notes);
    } else {
        outcome
            .modules
            .push(disabled_summary(DreamModuleId::FleetOps, zh));
    }

    // 5. Active joined Slack Topic channels & verified members (read-only context for Stage 2)
    outcome.evidence.active_topics = collect_active_topics(state_dir);

    outcome
}

fn disabled_summary(module: DreamModuleId, zh: bool) -> DreamModuleSummary {
    DreamModuleSummary {
        module,
        enabled: false,
        findings_count: 0,
        actions_count: 0,
        summary: if zh {
            "模块已关闭".into()
        } else {
            "Module disabled".into()
        },
        highlights: Vec::new(),
    }
}

fn count_markdown_files(dir: &Path) -> usize {
    if !is_dir_no_follow(dir) {
        return 0;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return 0;
    };
    rd.flatten()
        .filter(|e| {
            let p = e.path();
            p.extension().and_then(|s| s.to_str()) == Some("md")
                && is_regular_no_follow(&p).is_some()
        })
        .count()
}

fn is_staging_temp_filename(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    name.ends_with(".tmp") || name.ends_with(".part")
}

/// Inspect `dir` (non-recursively, plus `outbox/tmp/` when `scan_tmp_subdir` is true):
/// returns `(regular_deliverables_count, stale_staging_paths)`.
///
/// Strictly classifies ONLY files inside `outbox/tmp/` or `*.tmp`/`*.part` artifacts
/// older than 30 days as stale staging junk; user deliverables and inbox attachments
/// are NEVER included in `stale_staging_paths`.
fn scan_artifacts_and_staging(
    dir: &Path,
    now_ms: i64,
    scan_tmp_subdir: bool,
) -> (usize, Vec<PathBuf>) {
    let mut regular_count = 0usize;
    let mut stale_staging = Vec::new();
    if !is_dir_no_follow(dir) {
        return (0, stale_staging);
    }
    if let Ok(rd) = std::fs::read_dir(dir) {
        for entry in rd.flatten() {
            let path = entry.path();
            let Some(meta) = is_regular_no_follow(&path) else {
                continue;
            };
            if is_staging_temp_filename(&path) {
                if let Some(mtime) = file_mtime_ms(&meta) {
                    if now_ms.saturating_sub(mtime) > STAGING_PRUNE_AGE_MS {
                        stale_staging.push(path);
                    }
                }
            } else {
                regular_count += 1;
            }
        }
    }

    if scan_tmp_subdir {
        let tmp_dir = dir.join("tmp");
        if is_dir_no_follow(&tmp_dir) {
            if let Ok(rd) = std::fs::read_dir(&tmp_dir) {
                for entry in rd.flatten() {
                    let path = entry.path();
                    let Some(meta) = is_regular_no_follow(&path) else {
                        continue;
                    };
                    if let Some(mtime) = file_mtime_ms(&meta) {
                        if now_ms.saturating_sub(mtime) > STAGING_PRUNE_AGE_MS {
                            stale_staging.push(path);
                        }
                    }
                }
            }
        }
    }

    (regular_count, stale_staging)
}

/// Stage-1 Module 1 (`MemorySpace`): inspect `MEMORY.md`, `memory/*.md`, `journal/*.md`,
/// `outbox/`, and `media-inbox/`; detect duplicate bullets and prune >30d staging temp files.
pub fn collect_memory_space(
    state_dir: &Path,
    now_ms: i64,
    dry_run: bool,
    zh: bool,
) -> (DreamModuleSummary, Vec<String>, Vec<String>) {
    let moss_home = moss::home_dir(state_dir);
    let mut findings = 0usize;
    let mut actions_count = 0usize;
    let mut actions = Vec::new();
    let mut highlights = Vec::new();
    let mut notes = Vec::new();

    let memory_md_path = moss_home.join("MEMORY.md");
    let dream_notes_path = moss_home.join(DREAM_NOTES_REL);
    let memory_dir = moss_home.join("memory");
    let journal_dir = moss_home.join("journal");
    let outbox_dir = moss_home.join("outbox");
    let media_inbox_dir = moss_home.join("media-inbox");

    let memory_files = count_markdown_files(&memory_dir)
        + usize::from(is_regular_no_follow(&memory_md_path).is_some());
    let journal_files = count_markdown_files(&journal_dir);
    let (outbox_files, mut stale_temps) = scan_artifacts_and_staging(&outbox_dir, now_ms, true);
    let (inbox_files, inbox_stale_temps) =
        scan_artifacts_and_staging(&media_inbox_dir, now_ms, false);
    stale_temps.extend(inbox_stale_temps);

    // Detect duplicates in MEMORY.md (read-only audit; never destructively overwrite curated MEMORY.md)
    let mut memory_dups = 0usize;
    if is_regular_no_follow(&memory_md_path).is_some() {
        if let Ok(raw) = std::fs::read_to_string(&memory_md_path) {
            let (dups, samples) = count_duplicate_bullets(&raw);
            memory_dups = dups;
            if dups > 0 {
                findings += dups;
                highlights.push(if zh {
                    format!("长期记忆中发现 {dups} 条重复要点，建议合并精简")
                } else {
                    format!("Found {dups} duplicate bullet(s) in long-term memory notes")
                });
                notes.push(format!(
                    "memory_duplicates={dups} samples={}",
                    samples.join(" | ")
                ));
            }
        }
    }

    // Detect & safely deduplicate Dream-owned `memory/dream-notes.md`
    let mut dream_note_dups = 0usize;
    if is_regular_no_follow(&dream_notes_path).is_some() {
        if let Ok(raw) = std::fs::read_to_string(&dream_notes_path) {
            let (rebuilt, removed) = deduplicate_bullets_in_text(&raw);
            dream_note_dups = removed;
            if removed > 0 {
                findings += removed;
                if !dry_run && write_atomic_private(&dream_notes_path, rebuilt.as_bytes()).is_ok() {
                    actions_count += 1;
                    actions.push(if zh {
                        format!("清理夜间笔记中的 {removed} 条重复要点")
                    } else {
                        format!("Deduplicated {removed} repeated bullet(s) in nightly notes")
                    });
                } else {
                    highlights.push(if zh {
                        format!("夜间笔记中发现 {removed} 条重复要点（预览模式未改动）")
                    } else {
                        format!("Found {removed} duplicate bullet(s) in nightly notes (dry-run)")
                    });
                }
            }
        }
    }

    // Stale staging/temp files older than 30 days
    let stale_count = stale_temps.len();
    if stale_count > 0 {
        findings += stale_count;
        if !dry_run {
            let mut removed = 0usize;
            for p in &stale_temps {
                // Re-verify non-symlink right before unlink
                if is_regular_no_follow(p).is_some() && std::fs::remove_file(p).is_ok() {
                    removed += 1;
                }
            }
            if removed > 0 {
                actions_count += removed;
                actions.push(if zh {
                    format!("清理超过 30 天的临时暂存文件 {removed} 个（保留全部正式交付件与附件）")
                } else {
                    format!("Pruned {removed} expired (>30d) staging temp file(s); deliverables & inbox kept intact")
                });
                highlights.push(if zh {
                    format!("已清理 {removed} 个超期临时文件")
                } else {
                    format!("Pruned {removed} expired staging temp file(s)")
                });
            }
        } else {
            highlights.push(if zh {
                format!("发现 {stale_count} 个超过 30 天的临时暂存文件待清理")
            } else {
                format!(
                    "Found {stale_count} expired (>30d) staging temp file(s) eligible for cleanup"
                )
            });
        }
        notes.push(format!(
            "stale_staging_files={stale_count} dry_run={dry_run}"
        ));
    }

    if memory_files > 0 || journal_files > 0 || outbox_files > 0 || inbox_files > 0 {
        notes.push(format!(
            "space_counts memory_files={memory_files} journal_files={journal_files} outbox_deliverables={outbox_files} inbox_attachments={inbox_files} memory_dups={memory_dups} dream_note_dups={dream_note_dups}"
        ));
    }

    let summary_text = if findings == 0 && actions_count == 0 {
        if zh {
            format!(
                "巡检 {memory_files} 份记忆、{journal_files} 篇日志、{outbox_files} 份交付件与 {inbox_files} 份附件，未发现重复或超期临时文件"
            )
        } else {
            format!(
                "Scanned {memory_files} memory file(s), {journal_files} journal(s), {outbox_files} deliverable(s), and {inbox_files} attachment(s); clean"
            )
        }
    } else if zh {
        format!(
            "巡检 {memory_files} 份记忆与 {journal_files} 篇日志，发现 {findings} 处可整理项、自动收口 {actions_count} 项"
        )
    } else {
        format!(
            "Scanned {memory_files} memory file(s) & {journal_files} journal(s); {findings} finding(s), {actions_count} auto-tidied"
        )
    };

    (
        DreamModuleSummary {
            module: DreamModuleId::MemorySpace,
            enabled: true,
            findings_count: findings,
            actions_count,
            summary: summary_text,
            highlights,
        },
        actions,
        notes,
    )
}

fn list_chat_jsonl_paths(moss_home: &Path) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    let main_chat = chat::path(moss_home);
    if is_regular_no_follow(&main_chat).is_some() {
        paths.push(main_chat);
    }
    let workers_dir = moss_home.join("workers");
    if is_dir_no_follow(&workers_dir) {
        if let Ok(rd) = std::fs::read_dir(&workers_dir) {
            for entry in rd.flatten() {
                let wdir = entry.path();
                if !is_dir_no_follow(&wdir) {
                    continue;
                }
                let wchat = chat::path(&wdir);
                if is_regular_no_follow(&wchat).is_some() {
                    paths.push(wchat);
                }
            }
        }
    }
    paths
}

fn reply_has_delivery_indicator(text: &str) -> bool {
    text.contains("📎")
        || text.contains("deliver")
        || text.contains("Canvas")
        || text.contains("canvas")
        || text.contains("[file]")
        || text.contains("已上传")
        || text.contains("附件")
}

/// Read additional feedback signals from legacy/test `<state>/moss/feedback.jsonl`
/// within `[cutoff_ms, now_ms]`, returning `(positive, negative)`.
fn read_extra_feedback_jsonl(moss_home: &Path, cutoff_ms: i64) -> (usize, usize) {
    let path = moss_home.join("feedback.jsonl");
    if is_regular_no_follow(&path).is_none() {
        return (0, 0);
    }
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return (0, 0);
    };
    let mut pos = 0usize;
    let mut neg = 0usize;
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) else {
            continue;
        };
        if let Some(at) = val.get("at").and_then(|v| v.as_str()) {
            if let Some(ts) = parse_time(at) {
                if ts < cutoff_ms {
                    continue;
                }
            }
        }
        let rating_raw = val
            .get("rating")
            .or_else(|| val.get("signal"))
            .or_else(|| val.get("vote"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        match normalize_rating(rating_raw) {
            Some("up") => pos += 1,
            Some("down") => neg += 1,
            _ => {}
        }
    }
    (pos, neg)
}

#[derive(Debug, Clone, Default)]
struct OutboxBriefAudit {
    scanned: usize,
    bloated: usize,
    samples: Vec<String>,
}

/// Produce a leak-free display label for an outbox brief filename, stripping any
/// leading `<26-char-ULID>-` staging prefix and internal markers.
fn safe_outbox_brief_label(path: &Path) -> String {
    let raw_name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("brief.md");
    let stripped = match raw_name.split_once('-') {
        Some((prefix, rest)) if is_crockford_ulid_token(prefix) && !rest.is_empty() => rest,
        _ => raw_name,
    };
    let cleaned = sanitize_dream_snippet(stripped, 48);
    if cleaned.is_empty() || contains_internal_leak(&cleaned) {
        "brief.md".to_string()
    } else {
        cleaned
    }
}

/// Scan recent staged Markdown briefs under `<moss_home>/outbox/files/*.md` within the
/// Dream lookback window (bounded to the latest [`OUTBOX_BRIEF_SCAN_CAP`] regular,
/// non-symlink files) and flag any brief exceeding [`OUTBOX_BRIEF_MAX_CHARS`] Unicode
/// chars or [`OUTBOX_BRIEF_MAX_NON_EMPTY_LINES`] non-empty lines.
fn audit_recent_outbox_briefs(moss_home: &Path, cutoff_ms: i64) -> OutboxBriefAudit {
    use std::io::Read;

    let mut audit = OutboxBriefAudit::default();
    if !is_dir_no_follow(moss_home) {
        return audit;
    }
    let outbox_dir = moss_home.join("outbox");
    if !is_dir_no_follow(&outbox_dir) {
        return audit;
    }
    let files_dir = outbox_dir.join("files");
    if !is_dir_no_follow(&files_dir) {
        return audit;
    }
    let Ok(rd) = std::fs::read_dir(&files_dir) else {
        return audit;
    };

    let mut candidates: Vec<(i64, PathBuf)> = Vec::new();
    for entry in rd.flatten() {
        let path = entry.path();
        let is_md = path
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("md"));
        if !is_md {
            continue;
        }
        let Some(meta) = is_regular_no_follow(&path) else {
            continue;
        };
        let Some(mtime) = file_mtime_ms(&meta) else {
            continue;
        };
        if mtime < cutoff_ms {
            continue;
        }
        candidates.push((mtime, path));
    }

    candidates.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    candidates.truncate(OUTBOX_BRIEF_SCAN_CAP);

    for (_, path) in candidates {
        // Re-verify non-symlink regular file immediately before reading.
        let Some(meta) = is_regular_no_follow(&path) else {
            continue;
        };
        let Ok(file) = std::fs::File::open(&path) else {
            continue;
        };
        let mut buf = Vec::with_capacity(meta.len().min(OUTBOX_BRIEF_MAX_READ_BYTES) as usize);
        if file
            .take(OUTBOX_BRIEF_MAX_READ_BYTES)
            .read_to_end(&mut buf)
            .is_err()
        {
            continue;
        }
        let text = String::from_utf8_lossy(&buf);
        let char_len = text.chars().count();
        let non_empty_lines = text.lines().filter(|l| !l.trim().is_empty()).count();
        audit.scanned += 1;

        let oversized_bytes = meta.len() > OUTBOX_BRIEF_MAX_READ_BYTES;
        if oversized_bytes
            || char_len > OUTBOX_BRIEF_MAX_CHARS
            || non_empty_lines > OUTBOX_BRIEF_MAX_NON_EMPTY_LINES
        {
            audit.bloated += 1;
            if audit.samples.len() < 3 {
                let label = safe_outbox_brief_label(&path);
                let suffix = if oversized_bytes { "+" } else { "" };
                audit.samples.push(format!(
                    "{label} ({char_len}{suffix}c/{non_empty_lines}{suffix}L)"
                ));
            }
        }
    }

    audit
}

/// Stage-1 Module 2 (`SlackVoice`): audit last-24h assistant replies across Owner DM & worker
/// `chat.jsonl`, recent staged outbox `.md` briefs (`outbox/files/*.md`), and recent Owner
/// feedback (including 7-day thumbs-down reason badges) for length/delivery hygiene, brief
/// bloat, anti-echo calibration & mechanical templates.
pub fn collect_slack_voice(
    state_dir: &Path,
    now_ms: i64,
    zh: bool,
) -> (DreamModuleSummary, Vec<String>, Vec<String>) {
    collect_slack_voice_with_dry_run(state_dir, now_ms, true, zh)
}

pub fn collect_slack_voice_with_dry_run(
    state_dir: &Path,
    now_ms: i64,
    dry_run: bool,
    zh: bool,
) -> (DreamModuleSummary, Vec<String>, Vec<String>) {
    let moss_home = moss::home_dir(state_dir);
    let cutoff_ms = now_ms.saturating_sub(DREAM_LOOKBACK_MS);

    let mut replies_scanned = 0usize;
    let mut replies_with_reactions = 0usize;
    let mut long_replies = 0usize;
    let mut long_samples: Vec<String> = Vec::new();
    let mut template_hits_total = 0usize;
    let mut template_categories: BTreeMap<&'static str, usize> = BTreeMap::new();

    for chat_path in list_chat_jsonl_paths(&moss_home) {
        let Ok(raw) = std::fs::read_to_string(&chat_path) else {
            continue;
        };
        for line in raw.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let Ok(entry) = serde_json::from_str::<chat::Line>(trimmed) else {
                continue;
            };
            if entry.state.is_some() {
                continue;
            }
            let from = entry.from.as_deref().unwrap_or("");
            if from != chat::FROM_MOSS && from != "assistant" {
                continue;
            }
            if let Some(ts) = parse_time(&entry.at) {
                if ts < cutoff_ms {
                    continue;
                }
            }
            let has_reactions = !entry.reactions.is_empty();
            if entry.silent {
                if has_reactions {
                    replies_scanned += 1;
                    replies_with_reactions += 1;
                }
                continue;
            }
            let text = entry.text.as_deref().unwrap_or("");
            if text.trim().is_empty() && !has_reactions {
                continue;
            }
            replies_scanned += 1;
            if has_reactions {
                replies_with_reactions += 1;
            }

            let char_len = text.chars().count();
            let line_count = text.lines().count();
            if (char_len > VOICE_MAX_PLAIN_CHARS || line_count > VOICE_MAX_PLAIN_LINES)
                && !reply_has_delivery_indicator(text)
            {
                long_replies += 1;
                if long_samples.len() < 3 {
                    let preview = sanitize_dream_snippet(text, 90);
                    long_samples.push(format!("{char_len}c/{line_count}L: {preview}"));
                }
            }

            let mut matched_this_reply = false;
            for &(needle, category) in ROBOTIC_VOICE_TEMPLATES {
                if text.contains(needle) {
                    *template_categories.entry(category).or_insert(0) += 1;
                    matched_this_reply = true;
                }
            }
            if matched_this_reply {
                template_hits_total += 1;
            }
        }
    }

    let fb_summary = summarize_feedback(&moss_home, 1, now_ms);
    let fb_summary_7d = summarize_feedback(&moss_home, 7, now_ms);
    let (extra_pos, extra_neg) = read_extra_feedback_jsonl(&moss_home, cutoff_ms);
    let pos_feedback = fb_summary.up + extra_pos;
    let neg_feedback = fb_summary.down + extra_neg;
    let brief_audit = audit_recent_outbox_briefs(&moss_home, cutoff_ms);

    let findings = long_replies + template_hits_total + neg_feedback + brief_audit.bloated;
    let mut highlights = Vec::new();
    let mut notes = Vec::new();
    let mut actions = Vec::new();

    if brief_audit.bloated > 0 {
        highlights.push(if zh {
            format!(
                "近 24h 有 {} 份外发简报篇幅偏长（>900 字或 >40 非空行），建议收紧到 ≤650 字金字塔简报，复杂主题改用 archify 可视化 Explainer",
                brief_audit.bloated
            )
        } else {
            format!(
                "{} outbound brief(s) exceeded concise scan limits (>900 chars or >40 non-empty lines); tighten to the ≤650-char Executive Pyramid or use an archify Explainer HTML",
                brief_audit.bloated
            )
        });
        notes.push(format!(
            "bloated_outbox_briefs={}/{} examples=[{}]",
            brief_audit.bloated,
            brief_audit.scanned,
            brief_audit.samples.join("; ")
        ));
    }

    if long_replies > 0 {
        highlights.push(if zh {
            format!("近 24h 有 {long_replies} 条超长纯文本回复（>1400 字或 >28 行），建议改为文件/Canvas 交付")
        } else {
            format!("{long_replies} overly long plain-text reply/replies (>1400 chars or >28 lines) better suited for file/Canvas delivery")
        });
        notes.push(format!(
            "long_plain_replies={long_replies} examples=[{}]",
            long_samples.join("; ")
        ));
    }

    if template_hits_total > 0 {
        let cats: Vec<String> = template_categories
            .iter()
            .map(|(k, v)| format!("{k}×{v}"))
            .collect();
        highlights.push(if zh {
            format!("近 24h 有 {template_hits_total} 条回复带有机械模板或内部术语残留")
        } else {
            format!("{template_hits_total} reply/replies contained residual mechanical template or internal wording")
        });
        notes.push(format!(
            "robotic_template_replies={template_hits_total} categories=[{}]",
            cats.join(", ")
        ));
    }

    if pos_feedback > 0 || neg_feedback > 0 {
        highlights.push(if zh {
            format!("近 24h 收到反馈：正向 {pos_feedback} 次、负向 {neg_feedback} 次")
        } else {
            format!("24h Owner feedback: {pos_feedback} positive, {neg_feedback} negative")
        });
        notes.push(format!(
            "feedback_24h positive={pos_feedback} negative={neg_feedback}"
        ));
    }

    // Distill recurring 7-day Owner thumbs-down reason badges into safe incremental Dream memory notes.
    let mut feedback_lessons: Vec<String> = Vec::new();
    let mut reason_pairs: Vec<String> = Vec::new();
    for (tag, count) in &fb_summary_7d.reason_counts {
        if tag == "skip" || *count == 0 {
            continue;
        }
        reason_pairs.push(format!("{tag}×{count}"));
        let lesson = match tag.as_str() {
            "too_long" => Some(if zh {
                format!("近期点踩反馈「太啰嗦」（近 7 天 {count} 次）：日常问答控制在 1–3 句大白话，复杂细节改发文档")
            } else {
                format!("Recent Owner feedback flagged overly wordy replies ({count}x in 7d): keep casual answers to 1–3 plain sentences and offload dense details to files")
            }),
            "echoing" => Some(if zh {
                format!("近期点踩反馈「复述原话」（近 7 天 {count} 次）：回复直接给行动结果与新信息，禁止复述对方刚说过的话")
            } else {
                format!("Recent Owner feedback flagged echoing/parroting ({count}x in 7d): reply with the action/result directly and never restate what the Owner just said")
            }),
            "too_ai" => Some(if zh {
                format!("近期点踩反馈「语气太 AI」（近 7 天 {count} 次）：去掉套话和模板过渡句，像真人同事一样自然沟通")
            } else {
                format!("Recent Owner feedback flagged AI-sounding tone ({count}x in 7d): drop boilerplate transitions and speak plainly like a real teammate")
            }),
            "inaccurate" => Some(if zh {
                format!("近期点踩反馈「不够准」（近 7 天 {count} 次）：结论前先用工具核验现网状态，不确定直接说明")
            } else {
                format!("Recent Owner feedback flagged inaccuracy ({count}x in 7d): verify live state with tools before stating conclusions and admit uncertainty plainly")
            }),
            _ => None,
        };
        if let Some(l) = lesson {
            feedback_lessons.push(l);
        }
    }
    if !reason_pairs.is_empty() {
        notes.push(format!("feedback_7d_reasons=[{}]", reason_pairs.join(", ")));
        if !dry_run && !feedback_lessons.is_empty() {
            let date_label: String = crate::slot::rfc3339(now_ms).chars().take(10).collect();
            if let Ok(added) = append_dream_notes(state_dir, &date_label, &feedback_lessons) {
                if added > 0 {
                    actions.push(if zh {
                        format!("根据近期点踩标签自动沉淀了 {added} 条表达自省笔记")
                    } else {
                        format!("Distilled {added} voice self-calibration lesson(s) from Owner feedback badges")
                    });
                }
            }
        }
    }

    if replies_scanned >= 8 && replies_with_reactions == 0 {
        notes.push(format!(
            "emoji_reactions=0/{replies_scanned} hint=remember_natural_reactions_when_fitting"
        ));
    } else if replies_with_reactions > 0 {
        notes.push(format!(
            "emoji_reactions={replies_with_reactions}/{replies_scanned}"
        ));
    }

    if (replies_scanned > 0 || brief_audit.scanned > 0) && notes.is_empty() {
        if brief_audit.scanned > 0 {
            notes.push(format!(
                "voice_audit replies_24h={replies_scanned} outbox_briefs_24h={} clean=true",
                brief_audit.scanned
            ));
        } else {
            notes.push(format!(
                "voice_audit replies_24h={replies_scanned} clean=true"
            ));
        }
    }

    let summary_text = if findings == 0 {
        if brief_audit.scanned > 0 {
            if zh {
                format!(
                    "复盘近 24h 的 {replies_scanned} 条回复与 {} 份外发简报，长度与表达均自然清晰（正向反馈 {pos_feedback} 次）",
                    brief_audit.scanned
                )
            } else {
                format!(
                    "Reviewed {replies_scanned} reply/replies & {} outbound brief(s) in the last 24h — length and tone look natural ({pos_feedback} positive feedback)",
                    brief_audit.scanned
                )
            }
        } else if zh {
            format!("复盘近 24h 的 {replies_scanned} 条回复，长度与表达均自然清晰（正向反馈 {pos_feedback} 次）")
        } else {
            format!("Reviewed {replies_scanned} reply/replies in the last 24h — length and tone look natural ({pos_feedback} positive feedback)")
        }
    } else if brief_audit.scanned > 0 {
        if zh {
            format!(
                "复盘近 24h 的 {replies_scanned} 条回复与 {} 份外发简报，发现 {findings} 处表达可优化项",
                brief_audit.scanned
            )
        } else {
            format!(
                "Reviewed {replies_scanned} reply/replies & {} outbound brief(s) in the last 24h — {findings} voice improvement finding(s)",
                brief_audit.scanned
            )
        }
    } else if zh {
        format!("复盘近 24h 的 {replies_scanned} 条回复，发现 {findings} 处表达可优化项")
    } else {
        format!("Reviewed {replies_scanned} reply/replies in the last 24h — {findings} voice improvement finding(s)")
    };

    let actions_count = actions.len();
    (
        DreamModuleSummary {
            module: DreamModuleId::SlackVoice,
            enabled: true,
            findings_count: findings,
            actions_count,
            summary: summary_text,
            highlights,
        },
        actions,
        notes,
    )
}

fn is_cjk_char(c: char) -> bool {
    matches!(
        c,
        '\u{4E00}'..='\u{9FFF}'
            | '\u{3400}'..='\u{4DBF}'
            | '\u{F900}'..='\u{FAFF}'
    )
}

/// Detect dominant language (`"zh"` or `"en"`) from a slice of recent speaker messages.
///
/// Requires `>= 3` messages and clear dominance:
/// - `>= 80%` CJK ratio -> `Some("zh")`
/// - `>= 80%` ASCII Latin word ratio -> `Some("en")`
pub fn detect_dominant_language(messages: &[String]) -> Option<&'static str> {
    if messages.len() < 3 {
        return None;
    }
    let mut cjk_chars = 0usize;
    let mut latin_words = 0usize;
    for msg in messages {
        for ch in msg.chars() {
            if is_cjk_char(ch) {
                cjk_chars += 1;
            }
        }
        for tok in msg.split(|c: char| !c.is_ascii_alphanumeric()) {
            if !tok.is_empty() && tok.chars().any(|c| c.is_ascii_alphabetic()) {
                latin_words += 1;
            }
        }
    }
    let total = cjk_chars + latin_words;
    if total < 3 {
        return None;
    }
    if cjk_chars * 100 >= total * 80 {
        Some("zh")
    } else if latin_words * 100 >= total * 80 {
        Some("en")
    } else {
        None
    }
}

fn looks_like_slack_uid(raw: &str) -> bool {
    let trimmed = raw.trim();
    trimmed.len() >= 6
        && trimmed.len() <= 24
        && (trimmed.starts_with('U') || trimmed.starts_with('W'))
        && trimmed.chars().all(|c| c.is_ascii_alphanumeric())
}

fn extract_speaker_from_text<'a>(
    text: &'a str,
    username_to_uid: &HashMap<String, String>,
) -> Option<(String, &'a str)> {
    let trimmed = text.trim();
    // Pattern 1: "[U0123456] message" or "<@U0123456> message"
    if let Some(rest) = trimmed.strip_prefix('[') {
        if let Some((tag, body)) = rest.split_once(']') {
            let candidate = tag.trim().trim_start_matches('@');
            if looks_like_slack_uid(candidate) {
                return Some((candidate.to_string(), body.trim_start_matches([':', ' '])));
            }
        }
    }
    if let Some(rest) = trimmed.strip_prefix("<@") {
        if let Some((tag, body)) = rest.split_once('>') {
            let candidate = tag.split('|').next().unwrap_or("").trim();
            if looks_like_slack_uid(candidate) {
                return Some((candidate.to_string(), body.trim_start_matches([':', ' '])));
            }
        }
    }
    // Pattern 2: "U0123456: message" or "@username: message"
    if let Some((prefix, body)) = trimmed.split_once(':') {
        let cand = prefix.trim();
        if looks_like_slack_uid(cand) {
            return Some((cand.to_string(), body.trim()));
        }
        if let Some(uname) = cand.strip_prefix('@') {
            if let Some(uid) = username_to_uid.get(&uname.to_ascii_lowercase()) {
                return Some((uid.clone(), body.trim()));
            }
        }
    }
    None
}

/// Collect recent 24h inbound messages per Slack `user_id` from both `chat.jsonl`
/// (Owner DM + worker rooms) and Brain `threads/*/*.md`.
fn collect_recent_speaker_messages(
    state_dir: &Path,
    moss_home: &Path,
    contacts: &[ContactCard],
    cutoff_ms: i64,
) -> HashMap<String, Vec<String>> {
    let mut by_user: HashMap<String, Vec<String>> = HashMap::new();
    let owner_uid = slack::read_status(state_dir).and_then(|s| s.owner_user_id);
    let mut username_to_uid: HashMap<String, String> = HashMap::new();
    for c in contacts {
        if let Some(ref uname) = c.username {
            username_to_uid.insert(uname.trim().to_ascii_lowercase(), c.user_id.clone());
        }
    }

    // Source 1: Owner DM + worker chat.jsonl
    for chat_path in list_chat_jsonl_paths(moss_home) {
        let Ok(raw) = std::fs::read_to_string(&chat_path) else {
            continue;
        };
        for line in raw.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) else {
                continue;
            };
            if val.get("state").and_then(|v| v.as_str()).is_some() {
                continue;
            }
            let from = val.get("from").and_then(|v| v.as_str()).unwrap_or("");
            if !chat::is_human_sender(from) {
                continue;
            }
            if let Some(at) = val.get("at").and_then(|v| v.as_str()) {
                if let Some(ts) = parse_time(at) {
                    if ts < cutoff_ms {
                        continue;
                    }
                }
            }
            let text = val
                .get("text")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            if text.is_empty() {
                continue;
            }
            let explicit_uid = val
                .get("user_id")
                .or_else(|| val.get("speaker_id"))
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);

            if let Some(uid) = explicit_uid {
                by_user.entry(uid).or_default().push(text.to_string());
            } else if let Some((uid, body)) = extract_speaker_from_text(text, &username_to_uid) {
                if !body.is_empty() {
                    by_user.entry(uid).or_default().push(body.to_string());
                }
            } else if from == chat::FROM_SLACK_OWNER {
                if let Some(ref uid) = owner_uid {
                    by_user
                        .entry(uid.clone())
                        .or_default()
                        .push(text.to_string());
                }
            }
        }
    }

    // Source 2: Brain threads (`<state>/moss/threads/<cid>/<root_ts>.md`)
    // Format: `- [RFC3339] <user_id>: <summary>`
    let threads_dir = moss_home.join("threads");
    if is_dir_no_follow(&threads_dir) {
        if let Ok(ch_dirs) = std::fs::read_dir(&threads_dir) {
            for ch_entry in ch_dirs.flatten() {
                let ch_path = ch_entry.path();
                if !is_dir_no_follow(&ch_path) {
                    continue;
                }
                let Ok(files) = std::fs::read_dir(&ch_path) else {
                    continue;
                };
                for f_entry in files.flatten() {
                    let f_path = f_entry.path();
                    if f_path.extension().and_then(|s| s.to_str()) != Some("md")
                        || is_regular_no_follow(&f_path).is_none()
                    {
                        continue;
                    }
                    let Ok(raw) = std::fs::read_to_string(&f_path) else {
                        continue;
                    };
                    for line in raw.lines() {
                        let Some(rest) = line.trim().strip_prefix("- [") else {
                            continue;
                        };
                        let Some((ts_str, after_ts)) = rest.split_once("] ") else {
                            continue;
                        };
                        if let Some(ts) = parse_time(ts_str) {
                            if ts < cutoff_ms {
                                continue;
                            }
                        }
                        if let Some((uid_raw, msg_body)) = after_ts.split_once(": ") {
                            let uid = uid_raw.trim();
                            let body = msg_body.trim();
                            if looks_like_slack_uid(uid) && !body.is_empty() {
                                by_user
                                    .entry(uid.to_string())
                                    .or_default()
                                    .push(body.to_string());
                            }
                        }
                    }
                }
            }
        }
    }

    by_user
}

fn contact_safe_label(card: &ContactCard) -> String {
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

/// Stage-1 Module 3 (`Colleagues`): audit missing language/timezone tags, auto-backfill
/// `language` when >=3 recent messages show >=80% dominance (unless `dry_run`), and
/// gather compact style evidence for Stage-2 MBTI refinement.
pub fn collect_colleagues(
    state_dir: &Path,
    now_ms: i64,
    dry_run: bool,
    zh: bool,
) -> (DreamModuleSummary, Vec<String>, Vec<String>) {
    let moss_home = moss::home_dir(state_dir);
    let cutoff_ms = now_ms.saturating_sub(DREAM_LOOKBACK_MS);
    let contacts = list_contacts(&moss_home, &CallerScope::OwnerPrivate).unwrap_or_default();
    let messages_by_user =
        collect_recent_speaker_messages(state_dir, &moss_home, &contacts, cutoff_ms);

    let mut missing_lang = 0usize;
    let mut missing_tz = 0usize;
    let mut backfilled = 0usize;
    let mut actions = Vec::new();
    let mut highlights = Vec::new();
    let mut notes = Vec::new();

    for card in &contacts {
        let mut effective_lang = card.language.clone();
        if effective_lang.is_none() {
            if let Some(msgs) = messages_by_user.get(&card.user_id) {
                if let Some(inferred) = detect_dominant_language(msgs) {
                    if !dry_run {
                        let update = ContactUpdate {
                            user_id: card.user_id.clone(),
                            language: Some(inferred.to_string()),
                            ..ContactUpdate::default()
                        };
                        if upsert_contact(&moss_home, &update).is_ok() {
                            backfilled += 1;
                            effective_lang = Some(inferred.to_string());
                            let label = contact_safe_label(card);
                            actions.push(if zh {
                                format!("根据近期消息自动补全同事 {label} 的语言标签为 `{inferred}`")
                            } else {
                                format!("Backfilled language tag `{inferred}` for colleague {label} from recent messages")
                            });
                        }
                    } else {
                        let label = contact_safe_label(card);
                        highlights.push(if zh {
                            format!("同事 {label} 可根据近期消息自动补全语言为 `{inferred}`（预览模式）")
                        } else {
                            format!("Colleague {label} qualifies for language backfill `{inferred}` (dry-run)")
                        });
                    }
                }
            }
        }

        if effective_lang.is_none() {
            missing_lang += 1;
        }
        if card.timezone.is_none() {
            missing_tz += 1;
        }

        if let Some(msgs) = messages_by_user.get(&card.user_id) {
            if !msgs.is_empty() {
                let locked = matches!(card.mbti_confidence.as_deref(), Some("high" | "confirmed"));
                let avg_chars: usize =
                    msgs.iter().map(|m| m.chars().count()).sum::<usize>() / msgs.len().max(1);
                let sample_excerpts: Vec<String> = msgs
                    .iter()
                    .take(3)
                    .map(|m| sanitize_dream_snippet(m, 64))
                    .collect();
                notes.push(format!(
                    "colleague user_id={} msgs_24h={} avg_chars={} lang={} tz={} mbti={} mbti_conf={} mbti_locked={} samples=[{}]",
                    card.user_id,
                    msgs.len(),
                    avg_chars,
                    effective_lang.as_deref().unwrap_or("unset"),
                    card.timezone.as_deref().unwrap_or("unset"),
                    card.mbti.as_deref().unwrap_or("unset"),
                    card.mbti_confidence.as_deref().unwrap_or("unset"),
                    locked,
                    sample_excerpts.join(" | ")
                ));
            }
        }
    }

    let findings = missing_lang + missing_tz;
    if missing_lang > 0 || missing_tz > 0 {
        highlights.push(if zh {
            format!("仍有 {missing_lang} 位同事缺语言标签、{missing_tz} 位缺时区标签")
        } else {
            format!(
                "{missing_lang} colleague(s) missing language tag, {missing_tz} missing timezone"
            )
        });
    }
    if backfilled > 0 {
        highlights.push(if zh {
            format!("已自动补全 {backfilled} 位同事的语言偏好")
        } else {
            format!("Auto-backfilled language preference for {backfilled} colleague(s)")
        });
    }

    let total_contacts = contacts.len();
    let summary_text = if findings == 0 && backfilled == 0 {
        if zh {
            format!("巡检 {total_contacts} 份同事画像，核心标签完整")
        } else {
            format!("Checked {total_contacts} colleague profile(s); core tags complete")
        }
    } else if zh {
        format!("巡检 {total_contacts} 份同事画像，自动补全 {backfilled} 项，另有 {findings} 处待补标签")
    } else {
        format!("Checked {total_contacts} colleague profile(s); auto-backfilled {backfilled}, {findings} missing tag(s)")
    };

    (
        DreamModuleSummary {
            module: DreamModuleId::Colleagues,
            enabled: true,
            findings_count: findings,
            actions_count: backfilled,
            summary: summary_text,
            highlights,
        },
        actions,
        notes,
    )
}

fn read_legacy_todos_json_counts(state_dir: &Path) -> Option<(usize, usize)> {
    let path = state_dir.join("todos.json");
    is_regular_no_follow(&path)?;
    let raw = std::fs::read_to_string(&path).ok()?;
    let val = serde_json::from_str::<serde_json::Value>(&raw).ok()?;
    let arr = val
        .as_array()
        .or_else(|| val.get("items").and_then(|v| v.as_array()))
        .or_else(|| val.get("todos").and_then(|v| v.as_array()))?;
    let mut open = 0usize;
    let mut done = 0usize;
    for item in arr {
        let col = item
            .get("column")
            .or_else(|| item.get("status"))
            .and_then(|v| v.as_str())
            .unwrap_or("backlog");
        if col.eq_ignore_ascii_case("done") || col.eq_ignore_ascii_case("completed") {
            done += 1;
        } else {
            open += 1;
        }
    }
    Some((open, done))
}

fn is_skipped_flight_event(ev: &crate::debug::DebugEvent) -> bool {
    if let Some(reason) = ev.reason.as_deref() {
        if reason.trim().starts_with("skipped:") {
            return true;
        }
    }
    if let Some(dec) = ev.decision.as_deref() {
        let d = dec.trim();
        if d.eq_ignore_ascii_case("skip")
            || d.eq_ignore_ascii_case("skipped")
            || d.starts_with("skipped:")
        {
            return true;
        }
    }
    false
}

/// Stage-1 Module 4 (`FleetOps`): audit last-24h `audit.jsonl`, Todos board,
/// `registry.db` slot health/stale binaries, and `flight-recorder` warn/error events.
pub fn collect_fleet_ops(
    state_dir: &Path,
    now_ms: i64,
    zh: bool,
) -> (DreamModuleSummary, Vec<String>, Vec<String>) {
    let moss_home = moss::home_dir(state_dir);
    let cutoff_ms = now_ms.saturating_sub(DREAM_LOOKBACK_MS);

    let mut findings = 0usize;
    let mut highlights = Vec::new();
    let mut notes = Vec::new();

    // 1. Audit log (last 24h)
    let audit_entries = read_audit_entries(state_dir, 500);
    let mut audit_24h = 0usize;
    let mut audit_errors = 0usize;
    for e in &audit_entries {
        if let Some(ts) = parse_time(&e.at) {
            if ts < cutoff_ms {
                continue;
            }
        }
        audit_24h += 1;
        let out = e.outcome.to_ascii_lowercase();
        if out.contains("err")
            || out.contains("fail")
            || out.contains("deny")
            || out.contains("deni")
            || out.contains("refus")
            || out.contains("block")
        {
            audit_errors += 1;
        }
    }
    if audit_errors > 0 {
        findings += audit_errors;
        highlights.push(if zh {
            format!("近 24h 审计日志中有 {audit_errors} 条异常或拦截记录（共 {audit_24h} 条）")
        } else {
            format!("{audit_errors} failed/denied audit action(s) in the last 24h (of {audit_24h} total)")
        });
    }

    // 2. Todos board (`<state>/moss/todos/` or fallback `<state>/todos.json`)
    let todo_store = TodoStore::new(moss_home);
    let (todo_open, todo_doing, todo_review, todo_done) = match todo_store.counts() {
        Ok(c) if c.total > 0 => (c.backlog + c.doing + c.review, c.doing, c.review, c.done),
        _ => match read_legacy_todos_json_counts(state_dir) {
            Some((open, done)) => (open, 0, 0, done),
            None => (0, 0, 0, 0),
        },
    };
    if todo_review > 0 {
        findings += todo_review;
        highlights.push(if zh {
            format!("待办看板有 {todo_review} 项停留在待审核列（进行中 {todo_doing} 项）")
        } else {
            format!("{todo_review} todo(s) awaiting review ({todo_doing} in progress)")
        });
    }

    // 3. Registry slots (`running` vs `interrupted`, stale binaries)
    let mut running_slots = 0usize;
    let mut interrupted_slots = 0usize;
    let mut stale_binaries = 0usize;
    let db_path = state_dir.join("registry.db");
    if is_regular_no_follow(&db_path).is_some() {
        if let Ok(registry) = Registry::open_read_only(&db_path) {
            if let Ok(slots) = registry.slots() {
                for slot in &slots {
                    if slot.archived_at_ms.is_some() {
                        continue;
                    }
                    match slot.status {
                        Status::Running => {
                            running_slots += 1;
                            if let Some(pid) = slot.pid {
                                let obs = inspect_pid(pid, &slot.agent, None);
                                if matches!(
                                    obs.state,
                                    BinaryState::Unlinked | BinaryState::Outdated
                                ) {
                                    stale_binaries += 1;
                                }
                            }
                        }
                        Status::Interrupted => interrupted_slots += 1,
                        Status::Closed => {}
                    }
                }
            }
        }
    }
    if interrupted_slots > 0 {
        findings += interrupted_slots;
        highlights.push(if zh {
            format!("当前有 {interrupted_slots} 个中断待恢复会话（运行中 {running_slots} 个）")
        } else {
            format!("{interrupted_slots} interrupted session(s) ready to restore ({running_slots} running)")
        });
    }
    if stale_binaries > 0 {
        findings += stale_binaries;
        highlights.push(if zh {
            format!("检测到 {stale_binaries} 个运行中会话仍使用旧版二进制")
        } else {
            format!("{stale_binaries} running session(s) on stale binary")
        });
    }

    // 4. Flight-recorder warn/error counts (ignoring `skipped:` entries)
    let log_root = log_dir_for_state(state_dir);
    let mut fr_warns = 0usize;
    let mut fr_errors = 0usize;
    let mut fr_components: BTreeMap<String, usize> = BTreeMap::new();
    let filter = EventFilter {
        since_ms: Some(cutoff_ms),
        min_level: Some(DebugLevel::Warn),
        limit: Some(500),
        ..EventFilter::default()
    };
    if let Ok(events) = read_events(&log_root, &filter) {
        for ev in &events {
            if is_skipped_flight_event(ev) {
                continue;
            }
            match ev.level {
                DebugLevel::Warn => fr_warns += 1,
                DebugLevel::Error => fr_errors += 1,
                _ => continue,
            }
            *fr_components.entry(ev.component.clone()).or_insert(0) += 1;
        }
    }
    if fr_errors > 0 || fr_warns > 0 {
        findings += fr_errors + fr_warns;
        let top_comp: Vec<String> = fr_components
            .iter()
            .take(3)
            .map(|(k, v)| format!("{k}×{v}"))
            .collect();
        highlights.push(if zh {
            format!(
                "近 24h 飞行记录器捕捉 {fr_errors} 条错误、{fr_warns} 条告警（主要模块：{}）",
                top_comp.join("、")
            )
        } else {
            format!(
                "Flight recorder captured {fr_errors} error(s) & {fr_warns} warning(s) in 24h ({})",
                top_comp.join(", ")
            )
        });
    }

    if audit_24h > 0
        || todo_open > 0
        || running_slots > 0
        || interrupted_slots > 0
        || fr_errors > 0
        || fr_warns > 0
    {
        notes.push(format!(
            "fleet_ops audit_24h={audit_24h} audit_errors={audit_errors} todos_open={todo_open} todos_review={todo_review} todos_done={todo_done} slots_running={running_slots} slots_interrupted={interrupted_slots} stale_binaries={stale_binaries} fr_errors={fr_errors} fr_warns={fr_warns}"
        ));
    }

    let summary_text = if findings == 0 {
        if zh {
            format!("运行平稳：活跃会话 {running_slots} 个，近 24h 审计 {audit_24h} 条无异常，飞行记录器无告警")
        } else {
            format!("Fleet healthy: {running_slots} active session(s), {audit_24h} audit record(s) with no errors, 0 flight-recorder alerts")
        }
    } else if zh {
        format!("运行复盘发现 {findings} 项关注点（运行中 {running_slots} / 中断 {interrupted_slots}，待办未完 {todo_open}）")
    } else {
        format!("Ops retro surfaced {findings} item(s) ({running_slots} running / {interrupted_slots} interrupted, {todo_open} open todos)")
    };

    (
        DreamModuleSummary {
            module: DreamModuleId::FleetOps,
            enabled: true,
            findings_count: findings,
            actions_count: 0,
            summary: summary_text,
            highlights,
        },
        Vec::new(),
        notes,
    )
}

// ------------------------------------------------------------------ Stage 2 Safe Parsing & Apply

/// Parse a structured [`DreamReflection`] JSON payload from an isolated Stage-2 subprocess,
/// gracefully stripping markdown code fences or surrounding commentary.
pub fn parse_dream_reflection_json(raw: &str) -> Option<DreamReflection> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(parsed) = serde_json::from_str::<DreamReflection>(trimmed) {
        return Some(parsed);
    }

    // Strip ```json ... ``` or ``` ... ``` fences
    let unfenced = if let Some(start) = trimmed.find("```") {
        let after_open = &trimmed[start + 3..];
        let body_start = after_open.find('\n').map(|i| i + 1).unwrap_or(0);
        let body = &after_open[body_start..];
        if let Some(end) = body.rfind("```") {
            body[..end].trim()
        } else {
            body.trim()
        }
    } else {
        trimmed
    };
    if let Ok(parsed) = serde_json::from_str::<DreamReflection>(unfenced) {
        return Some(parsed);
    }

    // Extract first top-level JSON object `{ ... }`
    let first_brace = unfenced.find('{')?;
    let last_brace = unfenced.rfind('}')?;
    if last_brace <= first_brace {
        return None;
    }
    serde_json::from_str::<DreamReflection>(&unfenced[first_brace..=last_brace]).ok()
}

/// Apply one Stage-2 [`DreamColleagueHint`] safely to an existing contact card.
///
/// Safety invariants:
/// - Only updates existing contacts (never fabricates new contact cards from LLM output).
/// - NEVER overwrites user-curated `high` or `confirmed` MBTI assessments.
/// - Caps LLM-inferred `mbti_confidence` to `"low"` or `"medium"`.
/// - Validates all normalized values via `moss_core::brain::contacts`.
pub fn apply_safe_colleague_hint(
    state_dir: &Path,
    hint: &DreamColleagueHint,
) -> Result<Option<String>> {
    let uid = hint.user_id.trim();
    if !looks_like_slack_uid(uid) {
        return Ok(None);
    }
    let moss_home = moss::home_dir(state_dir);
    let Some(existing) = get_contact(&moss_home, uid, &CallerScope::OwnerPrivate)? else {
        return Ok(None);
    };

    let mut update = ContactUpdate {
        user_id: existing.user_id.clone(),
        ..ContactUpdate::default()
    };
    let mut changed_fields: Vec<&'static str> = Vec::new();

    if existing.language.is_none() {
        if let Some(lang) = hint.language.as_deref().and_then(normalize_language) {
            update.language = Some(lang);
            changed_fields.push("language");
        }
    }

    let mbti_locked = matches!(
        existing.mbti_confidence.as_deref(),
        Some("high" | "confirmed")
    );
    if !mbti_locked {
        if let Some(mbti) = hint.mbti.as_deref().and_then(normalize_mbti) {
            if existing.mbti.as_deref() != Some(mbti.as_str()) {
                update.mbti = Some(mbti);
                changed_fields.push("mbti");
            }
        }
        if let Some(conf) = hint
            .mbti_confidence
            .as_deref()
            .and_then(normalize_mbti_confidence)
        {
            // Never auto-promote LLM hints above "medium"
            let capped = match conf.as_str() {
                "high" | "confirmed" => "medium".to_string(),
                _ => conf,
            };
            if existing.mbti_confidence.as_deref() != Some(capped.as_str()) {
                update.mbti_confidence = Some(capped);
                changed_fields.push("mbti_confidence");
            }
        }
        if let Some(notes) = hint.mbti_notes.as_deref() {
            let clean = sanitize_dream_snippet(notes, 180);
            if !clean.is_empty()
                && !contains_internal_leak(&clean)
                && existing.mbti_notes.as_deref() != Some(clean.as_str())
            {
                update.mbti_notes = Some(clean);
                changed_fields.push("mbti_notes");
            }
        }
    }

    if changed_fields.is_empty() {
        return Ok(None);
    }

    upsert_contact(&moss_home, &update)?;
    let label = contact_safe_label(&existing);
    Ok(Some(format!(
        "Refined {} ({})",
        label,
        changed_fields.join(", ")
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dream_gate_enforces_host_window_offline_interval_and_idle() {
        let cfg = DreamConfig::default(); // 02:00..06:00, 25m idle, 20h interval
        let state = DreamState::default();
        let now = 1_700_000_000_000_i64;

        // 1. Steward mode blocked
        let r = evaluate_dream_eligibility(
            cfg,
            &state,
            DreamGateInput {
                host_mode_enabled: false,
                network_offline: false,
                local_hour: 3,
                now_ms: now,
                last_human_activity_ms: None,
                owner_turn_active: false,
            },
        );
        assert!(!r.eligible);
        assert_eq!(r.reason, "host_mode_disabled");

        // 2. Network offline blocked
        let r = evaluate_dream_eligibility(
            cfg,
            &state,
            DreamGateInput {
                host_mode_enabled: true,
                network_offline: true,
                local_hour: 3,
                now_ms: now,
                last_human_activity_ms: None,
                owner_turn_active: false,
            },
        );
        assert!(!r.eligible);
        assert_eq!(r.reason, "network_offline");

        // 3. Outside window blocked
        let r = evaluate_dream_eligibility(
            cfg,
            &state,
            DreamGateInput {
                host_mode_enabled: true,
                network_offline: false,
                local_hour: 14,
                now_ms: now,
                last_human_activity_ms: None,
                owner_turn_active: false,
            },
        );
        assert!(!r.eligible);
        assert!(r.reason.starts_with("outside_window_"));

        // 4. Recent human activity blocked
        let r = evaluate_dream_eligibility(
            cfg,
            &state,
            DreamGateInput {
                host_mode_enabled: true,
                network_offline: false,
                local_hour: 3,
                now_ms: now,
                last_human_activity_ms: Some(now - 10 * 60_000),
                owner_turn_active: false,
            },
        );
        assert!(!r.eligible);
        assert_eq!(r.reason, "idle_threshold_not_met");

        // 5. All gates satisfied -> eligible!
        let r = evaluate_dream_eligibility(
            cfg,
            &state,
            DreamGateInput {
                host_mode_enabled: true,
                network_offline: false,
                local_hour: 3,
                now_ms: now,
                last_human_activity_ms: Some(now - 30 * 60_000),
                owner_turn_active: false,
            },
        );
        assert!(r.eligible);
        assert_eq!(r.reason, "ready");

        // 6. Interval not elapsed after a recent run -> blocked
        let ran = DreamState {
            last_run_at_ms: Some(now - 2 * 3_600_000),
            ..Default::default()
        };
        let r = evaluate_dream_eligibility(
            cfg,
            &ran,
            DreamGateInput {
                host_mode_enabled: true,
                network_offline: false,
                local_hour: 3,
                now_ms: now,
                last_human_activity_ms: None,
                owner_turn_active: false,
            },
        );
        assert!(!r.eligible);
        assert_eq!(r.reason, "interval_not_elapsed");
    }

    #[test]
    fn dream_store_persists_state_reports_and_prunes_retention() {
        let tmp = tempfile::tempdir().unwrap();
        let store = DreamStore::new(tmp.path());

        let st = DreamState {
            last_run_at_ms: Some(1000),
            last_run_id: Some("dream-1".into()),
            last_status: Some(DreamStatus::Completed),
            last_trigger: Some(DreamTrigger::Manual),
            consecutive_failures: 0,
            total_runs: 1,
            pending_digest_run_id: None,
            last_story_sent_at_ms: None,
        };
        store.save_state(&st).unwrap();
        assert_eq!(store.load_state(), st);

        for i in 0..(MAX_RETAINED_RUNS + 4) {
            let rep = DreamReport {
                run_id: format!("dream-{i:03}"),
                started_at_ms: 10_000 + i as i64 * 1000,
                finished_at_ms: 10_500 + i as i64 * 1000,
                trigger: DreamTrigger::Manual,
                mode: DreamMode::DeterministicOnly,
                status: DreamStatus::Completed,
                skip_reason: None,
                error: None,
                dry_run: false,
                modules: vec![],
                actions_applied: vec![],
                proposals_created: vec![],
                digest_markdown: format!("digest {i}"),
                digest_delivered: false,
                worth_sharing: false,
                dream_story: None,
            };
            store.save_report(&rep).unwrap();
        }
        let all = store.list_reports(100);
        assert_eq!(all.len(), MAX_RETAINED_RUNS);
        assert_eq!(all[0].run_id, format!("dream-{:03}", MAX_RETAINED_RUNS + 3));
        assert!(store.latest_digest_path().exists());
    }

    #[test]
    fn memory_space_detects_duplicates_and_safely_prunes_only_expired_staging_temp() {
        let tmp = tempfile::tempdir().unwrap();
        let state = tmp.path();
        let moss_home = moss::home_dir(state);
        std::fs::create_dir_all(moss_home.join("memory")).unwrap();
        std::fs::create_dir_all(moss_home.join("journal")).unwrap();
        std::fs::create_dir_all(moss_home.join("outbox/tmp")).unwrap();
        std::fs::create_dir_all(moss_home.join("media-inbox")).unwrap();

        // SOUL.md must never be touched
        let soul = moss_home.join("SOUL.md");
        std::fs::write(&soul, "# Soul\nOriginal\n").unwrap();

        // MEMORY.md with one duplicate bullet
        std::fs::write(
            moss_home.join("MEMORY.md"),
            "# Memory\n- Prefer concise replies\n- Keep logs clean\n- prefer  concise replies\n",
        )
        .unwrap();

        // dream-notes.md with a duplicate bullet
        std::fs::write(
            moss_home.join(DREAM_NOTES_REL),
            "# Dream Notes\n\n## 2026-01-01\n- Ship daily summaries\n- Ship daily summaries\n",
        )
        .unwrap();

        std::fs::write(moss_home.join("journal/2026-01-01.md"), "daily log\n").unwrap();

        // Deliverables & inbox attachments must NEVER be deleted
        let deliverable = moss_home.join("outbox/report.pdf");
        let inbox_img = moss_home.join("media-inbox/screenshot.png");
        let stale_tmp_sub = moss_home.join("outbox/tmp/scratch.txt");
        let stale_part = moss_home.join("outbox/upload.part");
        std::fs::write(&deliverable, b"real report").unwrap();
        std::fs::write(&inbox_img, b"real attachment").unwrap();
        std::fs::write(&stale_tmp_sub, b"old staging").unwrap();
        std::fs::write(&stale_part, b"partial").unwrap();

        // Simulate "now" 45 days in the future so mtime is >30d old
        let now = crate::slot::now_ms() + 45 * 86_400_000;

        // Dry run: detects findings, mutates NOTHING
        let (dry_sum, dry_actions, _) = collect_memory_space(state, now, true, false);
        assert!(dry_sum.findings_count >= 4);
        assert_eq!(dry_sum.actions_count, 0);
        assert!(dry_actions.is_empty());
        assert!(stale_tmp_sub.exists());
        assert!(stale_part.exists());

        // Real run: prunes ONLY temp/staging files & deduplicates dream-notes.md
        let (sum, actions, _) = collect_memory_space(state, now, false, false);
        assert!(sum.actions_count >= 3);
        assert!(!actions.is_empty());
        assert!(
            !stale_tmp_sub.exists(),
            "expired outbox/tmp file must be pruned"
        );
        assert!(!stale_part.exists(), "expired .part file must be pruned");
        assert!(
            deliverable.exists(),
            "user deliverable must NEVER be deleted"
        );
        assert!(inbox_img.exists(), "inbox attachment must NEVER be deleted");
        assert_eq!(
            std::fs::read_to_string(&soul).unwrap(),
            "# Soul\nOriginal\n"
        );

        // append_dream_notes deduplicates across repeated calls
        let added = append_dream_notes(
            state,
            "2026-02-15",
            &[
                "Ship daily summaries".into(), // already exists!
                "Use Canvas for long specs".into(),
                "use canvas for long specs".into(), // dup within same batch
            ],
        )
        .unwrap();
        assert_eq!(added, 1);
    }

    #[test]
    fn slack_voice_audits_long_replies_robotic_templates_and_feedback() {
        let tmp = tempfile::tempdir().unwrap();
        let state = tmp.path();
        let moss_home = moss::home_dir(state);
        std::fs::create_dir_all(&moss_home).unwrap();
        let now = 1_750_000_000_000_i64;
        let recent_iso = crate::slot::rfc3339(now - 3_600_000);

        let long_text = "x".repeat(1_500);
        let robotic_text = "请回「确认」并注意 moss-kube 的 slot_id 状态";
        chat::append(
            &moss_home,
            &chat::Line::message("m1", &recent_iso, chat::FROM_MOSS, &long_text),
        )
        .unwrap();
        chat::append(
            &moss_home,
            &chat::Line::message("m2", &recent_iso, chat::FROM_MOSS, robotic_text),
        )
        .unwrap();

        // Worker chat with clean reply
        let worker_home = moss_home.join("workers/C0123456789");
        std::fs::create_dir_all(&worker_home).unwrap();
        chat::append(
            &worker_home,
            &chat::Line::message(
                "m3",
                &recent_iso,
                chat::FROM_MOSS,
                "All green, ready to merge.",
            ),
        )
        .unwrap();

        // Feedback signals in feedback.jsonl
        std::fs::write(
            moss_home.join("feedback.jsonl"),
            format!(
                "{{\"at\":\"{recent_iso}\",\"msg_id\":\"m3\",\"rating\":\"up\"}}\n\
                 {{\"at\":\"{recent_iso}\",\"msg_id\":\"m2\",\"rating\":\"down\"}}\n"
            ),
        )
        .unwrap();

        let (summary, _actions, notes) = collect_slack_voice(state, now, false);
        assert_eq!(summary.module, DreamModuleId::SlackVoice);
        assert_eq!(summary.findings_count, 3); // 1 long + 1 robotic + 1 negative feedback
        assert!(notes.iter().any(|n| n.contains("long_plain_replies=1")));
        assert!(notes
            .iter()
            .any(|n| n.contains("robotic_template_replies=1")));
        assert!(notes.iter().any(|n| n.contains("positive=1 negative=1")));
        for n in &notes {
            assert!(
                !contains_internal_leak(n),
                "evidence note leaked internal data: {n}"
            );
        }
    }

    #[test]
    fn colleagues_backfills_dominant_language_and_preserves_high_confidence_mbti() {
        let tmp = tempfile::tempdir().unwrap();
        let state = tmp.path();
        let moss_home = moss::home_dir(state);
        std::fs::create_dir_all(&moss_home).unwrap();
        let now = 1_750_000_000_000_i64;
        let recent_iso = crate::slot::rfc3339(now - 1_800_000);

        // Contact A: missing language & timezone; speaks Chinese >= 3 messages
        upsert_contact(
            &moss_home,
            &ContactUpdate {
                user_id: "U01ZHUSER01".into(),
                display_name: Some("Alice".into()),
                ..ContactUpdate::default()
            },
        )
        .unwrap();

        // Contact B: missing language; speaks English >= 3 messages; has HIGH confidence MBTI
        upsert_contact(
            &moss_home,
            &ContactUpdate {
                user_id: "U02ENUSER02".into(),
                display_name: Some("Bob".into()),
                timezone: Some("America/Los_Angeles".into()),
                mbti: Some("INTJ".into()),
                mbti_confidence: Some("high".into()),
                mbti_notes: Some("Curated by owner".into()),
                ..ContactUpdate::default()
            },
        )
        .unwrap();

        // Record recent messages in worker chat.jsonl
        let worker_home = moss_home.join("workers/C0123456789");
        std::fs::create_dir_all(&worker_home).unwrap();
        for (idx, msg) in [
            "U01ZHUSER01: 今天下午三点确认发布清单",
            "U01ZHUSER01: 请帮我检查一下接口变更文档",
            "U01ZHUSER01: 好的，没问题，我们按计划推进",
            "U02ENUSER02: Please review the migration plan before noon",
            "U02ENUSER02: Looks solid, let us run the smoke tests now",
            "U02ENUSER02: Shipping the release candidate shortly",
        ]
        .iter()
        .enumerate()
        {
            chat::append(
                &worker_home,
                &chat::Line::message(
                    &format!("c{idx}"),
                    &recent_iso,
                    chat::FROM_SLACK_CHANNEL,
                    msg,
                ),
            )
            .unwrap();
        }

        // Dry run does not mutate contacts
        let (dry_sum, dry_acts, _) = collect_colleagues(state, now, true, false);
        assert_eq!(dry_sum.actions_count, 0);
        assert!(dry_acts.is_empty());
        assert_eq!(
            get_contact(&moss_home, "U01ZHUSER01", &CallerScope::OwnerPrivate)
                .unwrap()
                .unwrap()
                .language,
            None
        );

        // Live run backfills both languages losslessly
        let (sum, acts, notes) = collect_colleagues(state, now, false, false);
        assert_eq!(sum.actions_count, 2);
        assert_eq!(acts.len(), 2);
        assert_eq!(
            get_contact(&moss_home, "U01ZHUSER01", &CallerScope::OwnerPrivate)
                .unwrap()
                .unwrap()
                .language
                .as_deref(),
            Some("zh")
        );
        let bob = get_contact(&moss_home, "U02ENUSER02", &CallerScope::OwnerPrivate)
            .unwrap()
            .unwrap();
        assert_eq!(bob.language.as_deref(), Some("en"));
        assert_eq!(bob.mbti.as_deref(), Some("INTJ"));
        assert_eq!(bob.mbti_confidence.as_deref(), Some("high"));
        assert!(!notes.is_empty());

        // Stage-2 hint MUST NOT overwrite Bob's high-confidence MBTI
        let blocked = apply_safe_colleague_hint(
            state,
            &DreamColleagueHint {
                user_id: "U02ENUSER02".into(),
                language: None,
                mbti: Some("ENFP".into()),
                mbti_confidence: Some("medium".into()),
                mbti_notes: Some("Attempted overwrite".into()),
            },
        )
        .unwrap();
        assert!(blocked.is_none());
        let bob_after = get_contact(&moss_home, "U02ENUSER02", &CallerScope::OwnerPrivate)
            .unwrap()
            .unwrap();
        assert_eq!(bob_after.mbti.as_deref(), Some("INTJ"));
        assert_eq!(bob_after.mbti_notes.as_deref(), Some("Curated by owner"));

        // Stage-2 hint CAN safely refine Alice's unset MBTI (capped at medium)
        let applied = apply_safe_colleague_hint(
            state,
            &DreamColleagueHint {
                user_id: "U01ZHUSER01".into(),
                language: None,
                mbti: Some("INFJ".into()),
                mbti_confidence: Some("high".into()), // must be capped to medium!
                mbti_notes: Some("Structured and collaborative".into()),
            },
        )
        .unwrap();
        assert!(applied.is_some());
        let alice = get_contact(&moss_home, "U01ZHUSER01", &CallerScope::OwnerPrivate)
            .unwrap()
            .unwrap();
        assert_eq!(alice.mbti.as_deref(), Some("INFJ"));
        assert_eq!(alice.mbti_confidence.as_deref(), Some("medium"));
    }

    #[test]
    fn fleet_ops_summarizes_audit_todos_and_flight_recorder_ignoring_skipped() {
        let tmp = tempfile::tempdir().unwrap();
        let state = tmp.path();
        let moss_home = moss::home_dir(state);
        std::fs::create_dir_all(&moss_home).unwrap();
        let now = crate::slot::now_ms();
        let recent_iso = crate::slot::rfc3339(now - 600_000);

        // Audit log: 1 ok, 1 error
        std::fs::write(
            state.join("audit.jsonl"),
            format!(
                "{{\"schema\":1,\"at\":\"{recent_iso}\",\"by\":\"moss\",\"outcome\":\"ok\",\"message\":\"done\"}}\n\
                 {{\"schema\":1,\"at\":\"{recent_iso}\",\"by\":\"moss\",\"outcome\":\"denied\",\"message\":\"blocked\"}}\n"
            ),
        )
        .unwrap();

        // Todos: 1 review item
        let store = TodoStore::new(moss_home.clone());
        store
            .create(crate::todos::NewTodo {
                title: "Verify release checklist".into(),
                column: crate::todos::TodoColumn::Review,
                ..Default::default()
            })
            .unwrap();

        // Flight recorder: 1 real warn, 1 skipped warn (must be ignored!)
        let log_root = log_dir_for_state(state);
        let dbg_cfg = crate::config::DebugConfig::default();
        let ev_real = crate::debug::DebugEvent::builder(DebugLevel::Warn, "slack", "rate_limited")
            .ts_ms(now - 300_000)
            .reason("http 429")
            .build();
        let ev_skipped =
            crate::debug::DebugEvent::builder(DebugLevel::Warn, "courier", "skip_tick")
                .ts_ms(now - 200_000)
                .reason("skipped: quiet_hours")
                .build();
        assert!(crate::debug::record_event(&log_root, &dbg_cfg, ev_real));
        assert!(crate::debug::record_event(&log_root, &dbg_cfg, ev_skipped));

        let (summary, _actions, notes) = collect_fleet_ops(state, now, false);
        assert_eq!(summary.module, DreamModuleId::FleetOps);
        // 1 audit error + 1 todo in review + 1 real flight-recorder warn = 3 (skipped ignored!)
        assert_eq!(summary.findings_count, 3);
        assert!(notes.iter().any(|n| n.contains("fr_warns=1")));
        assert!(!contains_internal_leak(&summary.summary));
    }

    #[test]
    fn leak_detector_and_reflection_parser_enforce_safety() {
        assert!(contains_internal_leak("Checked /Users/alice/work"));
        assert!(contains_internal_leak("Updated SOUL.md yesterday"));
        assert!(contains_internal_leak(
            "Session 01JABCDEFGHJKMNPQRSTVWXYZ0 failed"
        ));
        assert!(!contains_internal_leak(
            "Tidied overnight notes and refreshed two colleague language tags."
        ));

        let fenced = "Here is the reflection:\n```json\n{\"memory_notes\":[\"Keep briefs short\"],\"morning_digest\":\"Tidied up overnight.\"}\n```\n";
        let parsed = parse_dream_reflection_json(fenced).unwrap();
        assert_eq!(parsed.memory_notes, vec!["Keep briefs short"]);
        assert_eq!(
            parsed.morning_digest.as_deref(),
            Some("Tidied up overnight.")
        );
        assert!(parse_dream_reflection_json("not json at all").is_none());
    }

    #[test]
    fn slack_voice_flags_bloated_outbox_brief_and_passes_crisp_brief() {
        // 1. Bloated 1,400-char Markdown brief in outbox/files/ triggers Dream brief-bloat finding.
        let bloated_tmp = tempfile::tempdir().unwrap();
        let bloated_state = bloated_tmp.path();
        let bloated_files = moss::home_dir(bloated_state).join("outbox/files");
        std::fs::create_dir_all(&bloated_files).unwrap();

        let bloated_body = format!("# Detailed Brief\n\n> Verdict\n\n{}", "a".repeat(1_375));
        assert!(bloated_body.chars().count() >= 1_400);
        // Use a realistic ULID-prefixed staged filename to verify zero-leak sanitization too.
        std::fs::write(
            bloated_files.join("01JABCDEFGHJKMNPQRSTVWXYZ0-routing-brief.md"),
            &bloated_body,
        )
        .unwrap();

        let now = crate::slot::now_ms();
        let (summary_en, _actions, notes_en) = collect_slack_voice(bloated_state, now, false);
        assert_eq!(summary_en.module, DreamModuleId::SlackVoice);
        assert_eq!(summary_en.findings_count, 1);
        assert!(summary_en
            .highlights
            .iter()
            .any(|h| h.contains("Executive Pyramid") && h.contains("archify")));
        assert!(notes_en
            .iter()
            .any(|n| n.contains("bloated_outbox_briefs=1/1") && n.contains("routing-brief.md")));
        for text in notes_en
            .iter()
            .chain(summary_en.highlights.iter())
            .chain(std::iter::once(&summary_en.summary))
        {
            assert!(
                !contains_internal_leak(text),
                "brief-bloat output leaked internal data: {text}"
            );
        }

        let (summary_zh, _, _) = collect_slack_voice(bloated_state, now, true);
        assert_eq!(summary_zh.findings_count, 1);
        assert!(summary_zh
            .highlights
            .iter()
            .any(|h| h.contains("650") && h.contains("archify")));

        // 2. Crisp 500-char Markdown brief in outbox/files/ triggers zero bloat findings.
        let crisp_tmp = tempfile::tempdir().unwrap();
        let crisp_state = crisp_tmp.path();
        let crisp_files = moss::home_dir(crisp_state).join("outbox/files");
        std::fs::create_dir_all(&crisp_files).unwrap();

        let crisp_body = format!(
            "# Quick Brief\n\n> Ship phase 1 tonight.\n\n{}",
            "b".repeat(460)
        );
        assert!(crisp_body.chars().count() <= 550);
        std::fs::write(crisp_files.join("crisp-brief.md"), &crisp_body).unwrap();

        let (crisp_summary, _, crisp_notes) = collect_slack_voice(crisp_state, now, false);
        assert_eq!(crisp_summary.findings_count, 0);
        assert!(crisp_summary.highlights.is_empty());
        assert!(!crisp_notes
            .iter()
            .any(|n| n.contains("bloated_outbox_briefs")));
    }

    #[test]
    fn slack_voice_outbox_brief_audit_enforces_line_limit_symlinks_cap_and_lookback() {
        let tmp = tempfile::tempdir().unwrap();
        let state = tmp.path();
        let files_dir = moss::home_dir(state).join("outbox/files");
        std::fs::create_dir_all(&files_dir).unwrap();

        // 1. Short char count (<900) but >40 non-empty lines triggers bloat finding.
        let many_lines = (1..=45)
            .map(|i| format!("- item {i}"))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(many_lines.chars().count() < OUTBOX_BRIEF_MAX_CHARS);
        std::fs::write(files_dir.join("many-lines.md"), &many_lines).unwrap();

        // 2. Symlink pointing to an external bloated file must be ignored safely.
        #[cfg(unix)]
        {
            let outside = tmp.path().join("external-bloated.md");
            std::fs::write(&outside, "z".repeat(2_000)).unwrap();
            std::os::unix::fs::symlink(&outside, files_dir.join("symlink-brief.md")).unwrap();
        }

        let now = crate::slot::now_ms();
        let (summary, _, notes) = collect_slack_voice(state, now, false);
        assert_eq!(summary.findings_count, 1);
        assert!(notes
            .iter()
            .any(|n| n.contains("bloated_outbox_briefs=1/1") && n.contains("many-lines.md")));

        // 3. Outside 24h Dream lookback window -> ignored.
        let future_now = now + 2 * DREAM_LOOKBACK_MS;
        let (aged_summary, _, _) = collect_slack_voice(state, future_now, false);
        assert_eq!(aged_summary.findings_count, 0);

        // 4. Bounded scan cap (<= OUTBOX_BRIEF_SCAN_CAP = 20 files).
        let cap_tmp = tempfile::tempdir().unwrap();
        let cap_files = moss::home_dir(cap_tmp.path()).join("outbox/files");
        std::fs::create_dir_all(&cap_files).unwrap();
        let huge = "w".repeat(1_200);
        for i in 0..(OUTBOX_BRIEF_SCAN_CAP + 5) {
            std::fs::write(cap_files.join(format!("brief-{i:02}.md")), &huge).unwrap();
        }
        let audit = audit_recent_outbox_briefs(
            &moss::home_dir(cap_tmp.path()),
            now.saturating_sub(DREAM_LOOKBACK_MS),
        );
        assert_eq!(audit.scanned, OUTBOX_BRIEF_SCAN_CAP);
        assert_eq!(audit.bloated, OUTBOX_BRIEF_SCAN_CAP);
    }

    #[test]
    fn owner_daytime_story_window_blocks_night_and_early_morning() {
        assert!(!is_owner_daytime_story_window(0, 0));
        assert!(!is_owner_daytime_story_window(3, 4));
        assert!(!is_owner_daytime_story_window(9, 14));
        assert!(is_owner_daytime_story_window(9, 15));
        assert!(is_owner_daytime_story_window(12, 0));
        assert!(is_owner_daytime_story_window(20, 29));
        assert!(!is_owner_daytime_story_window(20, 30));
        assert!(!is_owner_daytime_story_window(23, 59));
        assert!(!is_owner_daytime_story_window(24, 0));
        assert!(!is_owner_daytime_story_window(12, 60));
    }

    #[test]
    fn validate_dream_story_rejects_ops_dumps_lists_leaks_and_accepts_artistic_stories() {
        // 1. Actual overnight bulleted ops audit pattern MUST be rejected
        let ops_audit = "早安！昨晚我做了一次安静的夜间复盘，帮你整理好了今天的重点：\n\
            - 系统运行很稳：过去 24 小时零报错、3 个运行中任务无中断，记忆空间也整洁无重复，目前只剩 1 项待办在跟进。\n\
            - 排版与篇幅要收紧：昨天两份外发简报都偏长。\n\
            - 告警轻量巡检：日志里有 15 条非致命告警。";
        assert!(validate_dream_story(ops_audit).is_none());

        // 2. Single-paragraph ops/telemetry or canned greeting phrases MUST be rejected
        assert!(validate_dream_story("昨晚做完夜间复盘，新的一天祝你顺心！").is_none());
        assert!(validate_dream_story(
            "Good morning! Here is your Morning Summary with Zero Errors."
        )
        .is_none());
        assert!(validate_dream_story("Found some Non-Fatal warnings in logs overnight.").is_none());
        assert!(validate_dream_story("昨晚巡检了一下，有需要随时叫我。").is_none());

        // 3. Bulleted or numbered lists MUST be rejected even without ops keywords
        assert!(
            validate_dream_story("昨晚梦到了两件事：\n- 纸船漂过灯塔\n- 猫头鹰在修钟表").is_none()
        );
        assert!(validate_dream_story("1. 梦见自己在修旧指南针\n2. 醒来发现方向顺多了").is_none());
        assert!(validate_dream_story("  • 一颗会发光的鹅卵石").is_none());
        assert!(validate_dream_story("· 一本自动折页的笔记本").is_none());

        // 4. Internal leaks, empty text, and >280 chars MUST be rejected
        assert!(validate_dream_story("   \n\n  ").is_none());
        assert!(validate_dream_story("昨晚梦见有人把 SOUL.md 折成了纸飞机。").is_none());
        assert!(
            validate_dream_story("Dreamed of a quiet train at /Users/alice/station.").is_none()
        );
        assert!(validate_dream_story(&"梦".repeat(281)).is_none());

        // 5. Warm, lightly humorous, artistically stylized stories pass cleanly
        let zh_story = "  昨晚做了个挺奇妙的梦，梦见自己把一屋子乱飘的便签叠成了一只会认路的纸鹤。它绕着桌灯转了两圈，忽然就知道该先落到哪张桌上，醒来觉得脑子轻快了不少。  ";
        let validated_zh =
            validate_dream_story(zh_story).expect("warm Chinese dream story should pass");
        assert_eq!(validated_zh, zh_story.trim());

        let en_story = "Had a funny dream where a cluttered drawer of tangled compass needles suddenly snapped north on its own.\n\n\n\nWoke up feeling like I finally figured out how to stop over-explaining and point straight to the trail.";
        let validated_en =
            validate_dream_story(en_story).expect("warm English dream story should pass");
        assert!(
            !validated_en.contains("\n\n\n"),
            "excess consecutive newlines must collapse"
        );
        assert!(validated_en.contains("\n\n"));
    }

    #[test]
    fn has_high_value_story_requires_hybrid_substance_and_valid_story() {
        let good_story = Some(
            "昨晚梦见自己在一座飘着云的旧图书馆里，把一堆总是打架的书签换成了一盏会自己指路的小夜灯，醒来觉得看事情顺眼多了。"
                .to_string(),
        );
        let base_report = |mode: DreamMode| DreamReport {
            run_id: "dream-1".into(),
            started_at_ms: 1_000,
            finished_at_ms: 2_000,
            trigger: DreamTrigger::Scheduled,
            mode,
            status: DreamStatus::Completed,
            skip_reason: None,
            error: None,
            dry_run: false,
            modules: vec![DreamModuleSummary {
                module: DreamModuleId::FleetOps,
                enabled: true,
                findings_count: 15,
                actions_count: 0,
                summary: "routine".into(),
                highlights: vec![],
            }],
            actions_applied: vec![],
            proposals_created: vec![],
            digest_markdown: "private console summary".into(),
            digest_delivered: false,
            worth_sharing: true,
            dream_story: good_story.clone(),
        };

        // Findings alone without proposals or >=2 actions -> NOT high-value
        let findings_only = base_report(DreamMode::Hybrid);
        assert!(findings_only.has_noteworthy_signal());
        assert!(!findings_only.has_high_value_story());

        // Only 1 action applied without proposals -> NOT high-value
        let mut one_action = base_report(DreamMode::Hybrid);
        one_action.actions_applied.push("Cleaned one note".into());
        assert!(!one_action.has_high_value_story());

        // Deterministic-only mode -> NEVER high-value even with proposals
        let mut det_with_prop = base_report(DreamMode::DeterministicOnly);
        det_with_prop.proposals_created.push("Upgrade idea".into());
        assert!(!det_with_prop.has_high_value_story());

        // Hybrid + worth_sharing + valid story + proposal -> HIGH-VALUE
        let mut with_proposal = base_report(DreamMode::Hybrid);
        with_proposal.proposals_created.push("Upgrade idea".into());
        assert!(with_proposal.has_high_value_story());

        // Hybrid + worth_sharing + valid story + >=2 actions -> HIGH-VALUE
        let mut two_actions = base_report(DreamMode::Hybrid);
        two_actions.actions_applied.push("Action 1".into());
        two_actions.actions_applied.push("Action 2".into());
        assert!(two_actions.has_high_value_story());

        // worth_sharing = false -> silent
        let mut quiet = with_proposal.clone();
        quiet.worth_sharing = false;
        assert!(!quiet.has_high_value_story());

        // Invalid ops story -> silent
        let mut ops_story = with_proposal;
        ops_story.dream_story = Some("昨晚做完夜间复盘，零报错。".into());
        assert!(!ops_story.has_high_value_story());
    }

    #[test]
    fn dream_serde_backward_compatibility_with_legacy_json() {
        let legacy_report_json = r#"{
            "run_id": "dream-legacy-1",
            "started_at_ms": 100,
            "finished_at_ms": 200,
            "trigger": "scheduled",
            "mode": "hybrid",
            "status": "completed",
            "dry_run": false,
            "modules": [],
            "actions_applied": [],
            "proposals_created": [],
            "digest_markdown": "legacy private digest",
            "digest_delivered": false
        }"#;
        let report: DreamReport = serde_json::from_str(legacy_report_json).unwrap();
        assert!(!report.worth_sharing);
        assert!(report.dream_story.is_none());
        assert!(!report.has_high_value_story());
        assert_eq!(report.digest_markdown, "legacy private digest");

        let legacy_state_json = r#"{
            "last_run_at_ms": 200,
            "last_run_id": "dream-legacy-1",
            "total_runs": 3,
            "pending_digest_run_id": "dream-legacy-1"
        }"#;
        let state: DreamState = serde_json::from_str(legacy_state_json).unwrap();
        assert!(state.last_story_sent_at_ms.is_none());
        assert_eq!(
            state.pending_digest_run_id.as_deref(),
            Some("dream-legacy-1")
        );

        let legacy_reflection_json = r#"{"memory_notes":["Keep notes brief"]}"#;
        let refl = parse_dream_reflection_json(legacy_reflection_json).unwrap();
        assert!(!refl.worth_sharing);
        assert!(refl.dream_story.is_none());
        assert!(refl.topic_shares.is_empty());

        let with_topic_shares = r#"```json
        {
          "memory_notes": ["Keep notes brief"],
          "worth_sharing": false,
          "dream_story": null,
          "topic_shares": [
            {
              "channel_id": "C01DESIGN01",
              "mention_uids": ["U01ALICE001"],
              "message": "刚升级了设计走查工具，下次评审可以直接用起来。"
            }
          ]
        }
        ```"#;
        let parsed_shares = parse_dream_reflection_json(with_topic_shares).unwrap();
        assert_eq!(parsed_shares.topic_shares.len(), 1);
        assert_eq!(parsed_shares.topic_shares[0].channel_id, "C01DESIGN01");
        assert_eq!(
            parsed_shares.topic_shares[0].mention_uids,
            vec!["U01ALICE001".to_string()]
        );
    }
}
