//! Antigravity (`agy`) quota sensing, account tracking and failover policy.
//!
//! Everything here is built from three sanctioned sources only:
//! - the JSON payload agy pipes into its `statusLine.command` (the tap),
//! - agy's own log files (read-only: `applyAuthResult` and quota errors),
//! - what a session's pane shows (the quota banner and the model line).
//!
//! No private agy API is called and no credential store is touched. Full
//! emails live only in private `0600` state files; everything meant for people
//! goes through [`mask_email`].

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use crate::fs_atomic;

pub const SCHEMA: u32 = 1;
/// Most the tap reads from stdin.
pub const STDIN_CAP: usize = 256 * 1024;
/// A bucket at or below this fraction is used up.
pub const EXHAUSTED_EPS: f64 = 0.0001;
/// A bucket at or below this fraction is running low.
pub const LOW_FRACTION: f64 = 0.20;
/// Claude must have more than this left before Gemini sessions fail over to it.
pub const CLAUDE_FAILOVER_MIN: f64 = 0.20;
/// Unmatched telemetry newer than this is a terminal session still around.
pub const TERMINAL_RECENT_MS: i64 = 6 * 3_600_000;
/// Telemetry files older than this are pruned.
pub const TELEMETRY_MAX_AGE_MS: i64 = 14 * 86_400_000;
/// A banner/log hit without a reset time counts for this long.
pub const HIT_DEFAULT_MS: i64 = 3_600_000;
/// Window during which a real bucket reading (with a reset time) is protected
/// from being overwritten by an unpopulated `1.0 (reset=None)` placeholder.
pub const PLACEHOLDER_GUARD_MS: i64 = 600_000;
/// Model a Gemini session falls back to.
pub const MODEL_CLAUDE_FAILOVER: &str = "Claude Opus 5.5";
/// Model a Claude session falls back to.
pub const MODEL_GEMINI_FAILOVER: &str = "Gemini 4 Neon";
/// Model names agy's picker offers (longest match wins when parsing panes).
pub const KNOWN_MODELS: &[&str] = &[
    "Gemini 4 Hydrogen",
    "Gemini 4 Carbon",
    "Gemini 4 Neon",
    "Claude Sonnet 5.5",
    "Claude Opus 5.5",
    "Orchestrator",
];
/// The tap's subcommand words, how an installed tap is recognised.
pub const TAP_SUBCOMMAND: &str = "agy statusline-tap";

// ---------------------------------------------------------------- paths

pub fn agy_state_dir(state: &Path) -> PathBuf {
    state.join("agy")
}
pub fn telemetry_dir(state: &Path) -> PathBuf {
    agy_state_dir(state).join("telemetry")
}
pub fn chain_path(state: &Path) -> PathBuf {
    agy_state_dir(state).join("statusline-chain.json")
}
pub fn login_state_path(state: &Path) -> PathBuf {
    agy_state_dir(state).join("login-state.json")
}
pub fn failover_path(state: &Path) -> PathBuf {
    agy_state_dir(state).join("failover.json")
}
pub fn migration_path(state: &Path) -> PathBuf {
    agy_state_dir(state).join("migration.json")
}
pub fn exhaustion_path(state: &Path) -> PathBuf {
    agy_state_dir(state).join("exhaustion.json")
}
pub fn alerts_path(state: &Path) -> PathBuf {
    agy_state_dir(state).join("alerts.json")
}
pub fn dispatch_pause_path(state: &Path) -> PathBuf {
    agy_state_dir(state).join("dispatch-paused.json")
}
pub fn hibernate_path(state: &Path) -> PathBuf {
    agy_state_dir(state).join("hibernate.json")
}
pub fn probe_path(state: &Path) -> PathBuf {
    agy_state_dir(state).join("probe.json")
}
pub fn probe_stamp_path(state: &Path) -> PathBuf {
    agy_state_dir(state).join("probe-last.json")
}
pub fn journal_path(state: &Path) -> PathBuf {
    agy_state_dir(state).join("journal.jsonl")
}
pub fn lock_path(state: &Path) -> PathBuf {
    agy_state_dir(state).join("autopilot.lock")
}

/// agy's `settings.json` under its data dir.
pub fn agy_settings_path(data_dir: &Path) -> PathBuf {
    data_dir.join("settings.json")
}

// ---------------------------------------------------------------- small helpers

/// `o*****42@gmail.com`: first character, stars, last two characters of the
/// local part, then the domain. Anything that is not an email is starred out.
pub fn mask_email(email: &str) -> String {
    let email = email.trim();
    let Some((local, domain)) = email.rsplit_once('@') else {
        return "***".into();
    };
    let chars: Vec<char> = local.chars().collect();
    let masked = match chars.len() {
        0 => "***".to_string(),
        1..=3 => format!("{}***", chars[0]),
        n => {
            let tail: String = chars[n - 2..].iter().collect();
            format!("{}{}{tail}", chars[0], "*".repeat(n - 3))
        }
    };
    format!("{masked}@{domain}")
}

/// `sha256-<12 hex>` of the lowercased email: stable, reveals nothing.
pub fn account_key(email: &str) -> String {
    let hex = crate::brain::snapshot::sha256_hex(email.trim().to_ascii_lowercase().as_bytes());
    format!("sha256-{}", &hex[..12])
}

fn same_email(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

fn clean_str(v: &Value, max: usize) -> Option<String> {
    let s = v.as_str()?;
    let s: String = s.chars().filter(|c| !c.is_control()).take(max).collect();
    let s = s.trim().to_string();
    (!s.is_empty()).then_some(s)
}

fn valid_email(s: &str) -> bool {
    s.len() <= 254
        && s.contains('@')
        && !s.chars().any(|c| c.is_whitespace() || c.is_control())
        && !s.starts_with('@')
        && !s.ends_with('@')
}

/// IDs that are safe as a file stem.
pub fn safe_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Read a small JSON state file (symlink-safe); a missing or broken one reads
/// back as the default.
pub fn load_json<T: DeserializeOwned + Default>(path: &Path) -> T {
    fs_atomic::read_no_follow(path, 4 * 1024 * 1024)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// Write a JSON state file atomically with `0600`.
pub fn save_json<T: Serialize>(path: &Path, value: &T) -> std::io::Result<()> {
    let mut text = serde_json::to_vec_pretty(value).map_err(std::io::Error::other)?;
    text.push(b'\n');
    fs_atomic::write_atomic_private(path, &text)
}

// ---------------------------------------------------------------- families & buckets

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Family {
    Gemini,
    Claude,
    #[default]
    Other,
}

impl Family {
    pub fn as_str(self) -> &'static str {
        match self {
            Family::Gemini => "gemini",
            Family::Claude => "claude",
            Family::Other => "other",
        }
    }
    /// What people call it.
    pub fn label(self) -> &'static str {
        match self {
            Family::Gemini => "Gemini",
            Family::Claude => "Claude",
            Family::Other => "other",
        }
    }
}

/// The quota family a model name draws from.
pub fn model_family(model: &str) -> Family {
    let l = model.to_ascii_lowercase();
    if l.contains("gemini") {
        Family::Gemini
    } else if l.contains("claude")
        || l.contains("anthropic")
        || l.contains("opus")
        || l.contains("sonnet")
        || l.contains("haiku")
    {
        Family::Claude
    } else {
        Family::Other
    }
}

/// The family of a raw quota key such as `gemini-5h` or `3p-weekly`.
pub fn bucket_family(key: &str) -> Family {
    let l = key.to_ascii_lowercase();
    if l.contains("gemini") {
        Family::Gemini
    } else if l.contains("3p")
        || l.contains("claude")
        || l.contains("anthropic")
        || l.contains("third")
        || l.contains("partner")
    {
        Family::Claude
    } else {
        Family::Other
    }
}

/// `5h` or `weekly` for a raw quota key, if it says.
pub fn bucket_window(key: &str) -> Option<&'static str> {
    let l = key.to_ascii_lowercase();
    if l.contains("week") || l.contains("7d") {
        Some("weekly")
    } else if l.contains("5h") || l.contains("hour") {
        Some("5h")
    } else {
        None
    }
}

/// Normalized bucket name: `gemini_5h`, `claude_weekly`, … or a sanitized
/// version of an unknown key.
pub fn bucket_name(key: &str) -> String {
    let fam = bucket_family(key);
    match (fam, bucket_window(key)) {
        (Family::Gemini | Family::Claude, Some(w)) => format!("{}_{w}", fam.as_str()),
        _ => key
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() {
                    c.to_ascii_lowercase()
                } else {
                    '_'
                }
            })
            .take(48)
            .collect(),
    }
}

/// The family of a normalized bucket name.
pub fn name_family(name: &str) -> Family {
    if name.starts_with("gemini_") {
        Family::Gemini
    } else if name.starts_with("claude_") {
        Family::Claude
    } else {
        bucket_family(name)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Bucket {
    pub remaining_fraction: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reset_at_ms: Option<i64>,
    #[serde(default)]
    pub disabled: bool,
}

/// Alias used by CLI usage parsers for a normalized bucket reading.
pub type BucketReading = Bucket;

impl Bucket {
    /// Used up and not yet reset. Disabled buckets (e.g. a 5-hour window not
    /// offered on a plan) never mark a family exhausted on their own.
    pub fn exhausted_at(&self, now_ms: i64) -> bool {
        !self.disabled
            && self.remaining_fraction <= EXHAUSTED_EPS
            && self.reset_at_ms.is_none_or(|r| r > now_ms)
    }
}

// ---------------------------------------------------------------- telemetry

/// One statusline payload, normalized.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct TelemetryRecord {
    #[serde(default)]
    pub schema: u32,
    pub observed_at_ms: i64,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub plan_tier: Option<String>,
    #[serde(default)]
    pub model_display: Option<String>,
    #[serde(default)]
    pub model_family: Family,
    #[serde(default)]
    pub effort: Option<String>,
    #[serde(default)]
    pub conversation_id: Option<String>,
    #[serde(default)]
    pub transcript_path: Option<String>,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub probe: bool,
    #[serde(default)]
    pub buckets: BTreeMap<String, Bucket>,
}

fn num(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().trim_end_matches('%').parse().ok(),
        _ => None,
    }
    .filter(|f: &f64| f.is_finite())
}

/// Parse the payload agy pipes to the statusline. Lenient: unknown keys are
/// ignored, odd types are skipped. `None` only when it is not a JSON object.
pub fn normalize_payload(raw: &[u8], now_ms: i64) -> Option<TelemetryRecord> {
    let v: Value = serde_json::from_slice(raw)
        .ok()
        .or_else(|| serde_json::from_str(String::from_utf8_lossy(raw).trim()).ok())?;
    let obj = v.as_object()?;
    let mut rec = TelemetryRecord {
        schema: SCHEMA,
        observed_at_ms: now_ms,
        ..TelemetryRecord::default()
    };
    rec.email = obj
        .get("email")
        .and_then(|e| clean_str(e, 254))
        .filter(|e| valid_email(e));
    rec.plan_tier = obj.get("plan_tier").and_then(|p| clean_str(p, 80));
    match obj.get("model") {
        Some(Value::Object(m)) => {
            rec.model_display = m
                .get("display_name")
                .and_then(|d| clean_str(d, 80))
                .or_else(|| m.get("id").and_then(|d| clean_str(d, 80)));
            rec.effort = m.get("effort").and_then(|e| clean_str(e, 24));
        }
        Some(other) => rec.model_display = clean_str(other, 80),
        None => {}
    }
    rec.model_family = rec
        .model_display
        .as_deref()
        .map(model_family)
        .unwrap_or_default();
    rec.conversation_id = obj
        .get("conversation_id")
        .or_else(|| obj.get("session_id"))
        .and_then(|c| clean_str(c, 128))
        .filter(|c| safe_id(c));
    rec.transcript_path = obj.get("transcript_path").and_then(|t| clean_str(t, 1024));
    rec.cwd = obj.get("cwd").and_then(|c| clean_str(c, 1024)).or_else(|| {
        obj.get("workspace")
            .and_then(|w| w.get("current_dir"))
            .and_then(|c| clean_str(c, 1024))
    });
    if let Some(Value::Object(quota)) = obj.get("quota") {
        for (key, b) in quota.iter().take(32) {
            let Some(b) = b.as_object() else { continue };
            let Some(remaining) = b
                .get("remaining_fraction")
                .and_then(num)
                .map(|f| f.clamp(0.0, 1.0))
            else {
                continue;
            };
            let reset_at_ms = b
                .get("reset_time")
                .and_then(Value::as_str)
                .and_then(crate::slot::parse_rfc3339_ms)
                .or_else(|| {
                    b.get("reset_in_seconds")
                        .and_then(num)
                        .filter(|s| *s >= 0.0)
                        .map(|s| now_ms + (s * 1000.0) as i64)
                });
            rec.buckets.insert(
                bucket_name(key),
                Bucket {
                    remaining_fraction: remaining,
                    reset_at_ms,
                    disabled: b.get("disabled").and_then(Value::as_bool).unwrap_or(false),
                },
            );
        }
    }
    Some(rec)
}

/// File stem for a record: the conversation id, else a hash of cwd and pid.
pub fn telemetry_stem(rec: &TelemetryRecord, pid: u32) -> String {
    if let Some(id) = rec.conversation_id.as_deref().filter(|c| safe_id(c)) {
        return id.to_string();
    }
    let seed = format!("{}\u{0}{pid}", rec.cwd.as_deref().unwrap_or(""));
    let hex = crate::brain::snapshot::sha256_hex(seed.as_bytes());
    format!("cwd-{}", &hex[..16])
}

/// Write `rec` unless the same reading was written in the last 30 s (agy
/// redraws often; this keeps the tap from syncing a file every second).
pub fn write_telemetry(state: &Path, stem: &str, rec: &TelemetryRecord) -> std::io::Result<bool> {
    if !safe_id(stem) {
        return Ok(false);
    }
    let path = telemetry_dir(state).join(format!("{stem}.json"));
    if let Ok(bytes) = fs_atomic::read_no_follow(&path, 256 * 1024) {
        if let Ok(old) = serde_json::from_slice::<TelemetryRecord>(&bytes) {
            let fresh = rec.observed_at_ms.saturating_sub(old.observed_at_ms) < 30_000;
            let mut a = old.clone();
            a.observed_at_ms = 0;
            let mut b = rec.clone();
            b.observed_at_ms = 0;
            if fresh && a == b {
                return Ok(false);
            }
        }
    }
    save_json(&path, rec)?;
    Ok(true)
}

/// Every telemetry record no older than `max_age_ms` (newest first).
pub fn read_telemetry(state: &Path, now_ms: i64, max_age_ms: i64) -> Vec<TelemetryRecord> {
    let dir = telemetry_dir(state);
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for e in entries.flatten().take(2000) {
        let name = e.file_name();
        let Some(name) = name.to_str() else { continue };
        if !name.ends_with(".json") || name.starts_with('.') {
            continue;
        }
        let Ok(bytes) = fs_atomic::read_no_follow(&e.path(), 256 * 1024) else {
            continue;
        };
        let Ok(rec) = serde_json::from_slice::<TelemetryRecord>(&bytes) else {
            continue;
        };
        if now_ms.saturating_sub(rec.observed_at_ms) <= max_age_ms {
            out.push(rec);
        }
    }
    out.sort_by_key(|r| std::cmp::Reverse(r.observed_at_ms));
    out
}

/// Delete telemetry files untouched for [`TELEMETRY_MAX_AGE_MS`].
pub fn prune_telemetry(state: &Path) {
    let Ok(entries) = std::fs::read_dir(telemetry_dir(state)) else {
        return;
    };
    let now = SystemTime::now();
    for e in entries.flatten().take(4000) {
        let Ok(meta) = std::fs::symlink_metadata(e.path()) else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let old = meta
            .modified()
            .ok()
            .and_then(|m| now.duration_since(m).ok())
            .is_some_and(|d| d.as_millis() as i64 > TELEMETRY_MAX_AGE_MS);
        if old {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

// ---------------------------------------------------------------- statusline installer

/// What the tap forwards to: the statusline command that was there before.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatuslineChain {
    #[serde(default)]
    pub previous_command: Option<String>,
    #[serde(default)]
    pub installed_at_ms: Option<i64>,
}

fn shell_quote(s: &str) -> String {
    if !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "/._-+:@%".contains(c))
    {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
}

/// The command written into `statusLine.command`.
pub fn tap_command(exe: &str) -> String {
    format!("{} {TAP_SUBCOMMAND}", shell_quote(exe))
}

/// Whether `cmd` is a cc-moss tap.
pub fn is_tap_command(cmd: &str) -> bool {
    cmd.contains(TAP_SUBCOMMAND)
}

/// The current `statusLine.command`, if any.
pub fn statusline_command(doc: &Value) -> Option<String> {
    doc.get("statusLine")?
        .get("command")?
        .as_str()
        .map(str::to_string)
}

/// `doc` with the tap installed, and the previous command (unless that was
/// already a tap). Other keys of `statusLine` and of the document stay.
pub fn install_statusline(doc: &Value, tap: &str) -> anyhow::Result<(Value, Option<String>)> {
    let Some(obj) = doc.as_object() else {
        anyhow::bail!("agy settings.json is not a JSON object");
    };
    let mut obj = obj.clone();
    let previous = statusline_command(doc).filter(|c| !is_tap_command(c) && !c.trim().is_empty());
    let mut line = match obj.get("statusLine") {
        Some(Value::Object(m)) => m.clone(),
        _ => Map::new(),
    };
    line.insert("type".into(), json!("command"));
    line.insert("command".into(), json!(tap));
    line.insert("enabled".into(), json!(true));
    obj.insert("statusLine".into(), Value::Object(line));
    Ok((Value::Object(obj), previous))
}

/// `doc` with the tap taken out: the previous command comes back, or the
/// `statusLine` key goes when there was none. A foreign command stays.
pub fn uninstall_statusline(doc: &Value, previous: Option<&str>) -> anyhow::Result<Value> {
    let Some(obj) = doc.as_object() else {
        anyhow::bail!("agy settings.json is not a JSON object");
    };
    if !statusline_command(doc).is_some_and(|c| is_tap_command(&c)) {
        return Ok(doc.clone());
    }
    let mut obj = obj.clone();
    match previous.filter(|p| !p.trim().is_empty()) {
        Some(prev) => {
            if let Some(Value::Object(line)) = obj.get_mut("statusLine") {
                line.insert("command".into(), json!(prev));
            }
        }
        None => {
            obj.remove("statusLine");
        }
    }
    Ok(Value::Object(obj))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TapStatus {
    /// Installed and, when there was a previous command, the chain holds it.
    Installed,
    /// Installed, but the chained command (a file path) is gone.
    ChainBroken,
    /// Not installed.
    Missing,
}

impl TapStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            TapStatus::Installed => "installed",
            TapStatus::ChainBroken => "chain_broken",
            TapStatus::Missing => "missing",
        }
    }
}

/// Whether the tap is installed in `settings` and its chain still resolves.
pub fn tap_status(settings: &Path, chain: &StatuslineChain) -> TapStatus {
    let doc: Option<Value> = fs_atomic::read_no_follow(settings, 4 * 1024 * 1024)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok());
    let installed = doc
        .as_ref()
        .and_then(statusline_command)
        .is_some_and(|c| is_tap_command(&c));
    if !installed {
        return TapStatus::Missing;
    }
    if let Some(prev) = chain.previous_command.as_deref() {
        if let Some(first) = prev.split_whitespace().next() {
            let expanded = if let Some(rest) = first.strip_prefix("~/") {
                std::env::var_os("HOME").map(|h| PathBuf::from(h).join(rest))
            } else if first.starts_with('/') {
                Some(PathBuf::from(first))
            } else {
                None
            };
            if expanded.is_some_and(|p| !p.exists()) {
                return TapStatus::ChainBroken;
            }
        }
    }
    TapStatus::Installed
}

// ---------------------------------------------------------------- durations & banners

/// `51h18m2s`, `2d3h`, `45m`, `30s` → seconds.
pub fn parse_duration_secs(text: &str) -> Option<i64> {
    let mut total: i64 = 0;
    let mut digits = String::new();
    let mut any = false;
    for c in text.chars() {
        if c.is_ascii_digit() {
            digits.push(c);
            continue;
        }
        let mult = match c {
            'd' => 86_400,
            'h' => 3_600,
            'm' => 60,
            's' => 1,
            _ => break,
        };
        let n: i64 = digits.parse().ok()?;
        digits.clear();
        total = total.checked_add(n.checked_mul(mult)?)?;
        any = true;
    }
    any.then_some(total)
}

/// The duration after `Resets in` (case-insensitive), in seconds.
pub fn parse_resets_in(text: &str) -> Option<i64> {
    let lower = text.to_ascii_lowercase();
    let i = lower.find("resets in")?;
    let rest = lower[i + "resets in".len()..].trim_start();
    let token: String = rest
        .chars()
        .take_while(|c| c.is_ascii_digit() || matches!(c, 'd' | 'h' | 'm' | 's'))
        .collect();
    parse_duration_secs(&token)
}

fn quota_words(lower: &str) -> bool {
    lower.contains("quota reached")
        || lower.contains("quota limit reached")
        || lower.contains("individual quota")
        || lower.contains("resource_exhausted")
        || lower.contains("resourceexhausted")
        || lower.contains("quota exceeded")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuotaBanner {
    pub resets_in_secs: Option<i64>,
}

/// agy's quota banner right above an idle, empty input box (the last turn
/// failed on quota), or agy 1.6.0's interactive quota modal dialog. Older
/// banners further up the scrollback never count.
pub fn parse_quota_banner(screen: &str) -> Option<QuotaBanner> {
    if let Some(headline) = crate::moss::reply::extract_terminal_error(screen) {
        let lower = headline.to_ascii_lowercase();
        if quota_words(&lower) {
            return Some(QuotaBanner {
                resets_in_secs: parse_resets_in(&headline),
            });
        }
    }
    if !crate::moss::reply::working(screen) {
        let plain = crate::moss::inbox::plain(screen);
        let tail_lines: Vec<&str> = plain.lines().rev().take(35).collect();
        let tail_text = tail_lines.into_iter().rev().collect::<Vec<_>>().join("\n");
        let lower = tail_text.to_ascii_lowercase();
        let is_modal = lower.contains("quota limit reached")
            && (lower.contains("add ai credits")
                || lower.contains("switch model")
                || lower.contains("wait until quota resets"));
        if is_modal {
            return Some(QuotaBanner {
                resets_in_secs: parse_resets_in(&tail_text),
            });
        }
    }
    None
}

// ---------------------------------------------------------------- agy CLI parsers

/// Parse `agy login --status` stdout (e.g. `Signed in as alice@example.com (...)`).
pub fn parse_agy_login_status(stdout: &str) -> Option<String> {
    let plain = crate::moss::inbox::plain(stdout);
    for line in plain.lines() {
        let lower = line.to_ascii_lowercase();
        let Some(pos) = lower.find("signed in as") else {
            continue;
        };
        let rest = line[pos + "signed in as".len()..]
            .trim_start_matches(|c: char| c.is_whitespace() || c == ':');
        let token = rest.split_whitespace().next()?.trim_matches(|c: char| {
            matches!(
                c,
                '(' | ')' | '[' | ']' | '<' | '>' | ',' | '.' | ';' | '"' | '\''
            )
        });
        if valid_email(token) {
            return Some(token.to_string());
        }
    }
    None
}

fn parse_tz_offset_secs(tz: &str) -> Option<i32> {
    let t = tz.trim();
    if t.eq_ignore_ascii_case("UTC") || t.eq_ignore_ascii_case("GMT") || t.eq_ignore_ascii_case("Z")
    {
        return Some(0);
    }
    let sign = if t.starts_with('+') {
        1
    } else if t.starts_with('-') {
        -1
    } else {
        return None;
    };
    let rest = &t[1..];
    let (hh, mm): (i32, i32) = if let Some((h, m)) = rest.split_once(':') {
        (h.parse().ok()?, m.parse().ok()?)
    } else if rest.len() == 4 {
        (rest[0..2].parse().ok()?, rest[2..4].parse().ok()?)
    } else {
        return None;
    };
    if !(0..=23).contains(&hh) || !(0..=59).contains(&mm) {
        return None;
    }
    Some(sign * (hh * 3600 + mm * 60))
}

fn parse_usage_reset_ms(raw: &str, now_ms: i64, offset_secs: i32) -> Option<i64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "-" || trimmed == "—" || trimmed == "–" {
        return None;
    }
    if let Some(ms) = crate::slot::parse_rfc3339_ms(trimmed) {
        return Some(ms);
    }
    // Local `YYYY-MM-DD HH:MM[:SS] [TZ]`
    let parts: Vec<&str> = trimmed.split_whitespace().collect();
    if parts.len() >= 2 {
        let date_parts: Vec<&str> = parts[0].split('-').collect();
        let time_parts: Vec<&str> = parts[1].split(':').collect();
        if date_parts.len() == 3 && (time_parts.len() == 2 || time_parts.len() == 3) {
            if let (Ok(year), Ok(month_num), Ok(day), Ok(hh), Ok(mm)) = (
                date_parts[0].parse::<i32>(),
                date_parts[1].parse::<u8>(),
                date_parts[2].parse::<u8>(),
                time_parts[0].parse::<u8>(),
                time_parts[1].parse::<u8>(),
            ) {
                let ss: u8 = if time_parts.len() == 3 {
                    time_parts[2].parse().unwrap_or(0)
                } else {
                    0
                };
                let eff_offset = parts
                    .get(2)
                    .and_then(|tz| parse_tz_offset_secs(tz))
                    .unwrap_or(offset_secs);
                if let (Ok(month), Ok(offset)) = (
                    time::Month::try_from(month_num),
                    time::UtcOffset::from_whole_seconds(eff_offset),
                ) {
                    if let (Ok(date), Ok(t)) = (
                        time::Date::from_calendar_date(year, month, day),
                        time::Time::from_hms(hh, mm, ss),
                    ) {
                        let dt = time::PrimitiveDateTime::new(date, t).assume_offset(offset);
                        if let Ok(ms) = i64::try_from(dt.unix_timestamp_nanos() / 1_000_000) {
                            return Some(ms);
                        }
                    }
                }
            }
        }
    }
    if let Some(secs) = parse_resets_in(trimmed) {
        return Some(now_ms + secs * 1000);
    }
    None
}

fn split_two_plus_spaces(line: &str) -> Vec<&str> {
    let mut cols = Vec::new();
    let bytes = line.as_bytes();
    let mut i = 0;
    let mut start = 0;
    while i < bytes.len() {
        if bytes[i] == b' ' {
            let mut j = i;
            while j < bytes.len() && bytes[j] == b' ' {
                j += 1;
            }
            if j - i >= 2 {
                let part = line[start..i].trim();
                if !part.is_empty() {
                    cols.push(part);
                }
                start = j;
                i = j;
                continue;
            }
            i = j;
        } else {
            i += 1;
        }
    }
    let tail = line[start..].trim();
    if !tail.is_empty() {
        cols.push(tail);
    }
    cols
}

fn usage_bucket_key(model_col: &str, window_col: &str) -> Option<&'static str> {
    let m = model_col.to_ascii_lowercase();
    let fam = if m.contains("gemini") {
        Family::Gemini
    } else if m.contains("claude")
        || m.contains("anthropic")
        || m.contains("3p")
        || m.contains("partner")
        || m.contains("gpt")
    {
        Family::Claude
    } else {
        return None;
    };
    let w = window_col.to_ascii_lowercase();
    let is_5h = w.contains("five hour")
        || w.contains("5 hour")
        || w.contains("5-hour")
        || w.contains("5h")
        || w.contains("hourly");
    let is_weekly = w.contains("week") || w.contains("7d") || w.contains("7 day");
    match (fam, is_5h, is_weekly) {
        (Family::Gemini, true, _) => Some("gemini_5h"),
        (Family::Gemini, _, true) => Some("gemini_weekly"),
        (Family::Claude, true, _) => Some("claude_5h"),
        (Family::Claude, _, true) => Some("claude_weekly"),
        _ => None,
    }
}

fn parse_usage_value(val: &str) -> Option<(f64, bool)> {
    let t = val.trim().to_ascii_lowercase();
    if t == "disabled" {
        return Some((0.0, true));
    }
    let num_str = t.strip_suffix('%')?.trim();
    let pct: f64 = num_str.parse().ok()?;
    if !pct.is_finite() {
        return None;
    }
    Some(((pct / 100.0).clamp(0.0, 1.0), false))
}

/// Parse `agy usage` output (both TSV when piped and space-aligned TTY tables)
/// into normalized buckets (`gemini_5h`, `gemini_weekly`, `claude_5h`, `claude_weekly`).
pub fn parse_agy_usage_output(
    stdout: &str,
    now_ms: i64,
    offset_secs: i32,
) -> BTreeMap<String, BucketReading> {
    let plain = crate::moss::inbox::plain(stdout);
    let mut out = BTreeMap::new();
    for line in plain.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let cols: Vec<&str> = if trimmed.contains('\t') {
            trimmed.split('\t').map(str::trim).collect()
        } else {
            split_two_plus_spaces(trimmed)
        };
        if cols.len() >= 3 {
            if let (Some(key), Some((remaining_fraction, disabled))) = (
                usage_bucket_key(cols[0], cols[1]),
                parse_usage_value(cols[2]),
            ) {
                let reset_at_ms = if disabled {
                    None
                } else {
                    cols.get(3)
                        .and_then(|s| parse_usage_reset_ms(s, now_ms, offset_secs))
                };
                out.insert(
                    key.to_string(),
                    BucketReading {
                        remaining_fraction,
                        reset_at_ms,
                        disabled,
                    },
                );
                continue;
            }
        }
        // Fallback for narrow single-spaced rows: locate `disabled` or `<N>%`.
        if let Some(key) = usage_bucket_key(trimmed, trimmed) {
            let tokens: Vec<&str> = trimmed.split_whitespace().collect();
            if let Some((idx, (remaining_fraction, disabled))) = tokens
                .iter()
                .enumerate()
                .find_map(|(i, tok)| parse_usage_value(tok).map(|v| (i, v)))
            {
                let reset_at_ms = if disabled || idx + 1 >= tokens.len() {
                    None
                } else {
                    let rest = tokens[idx + 1..].join(" ");
                    parse_usage_reset_ms(&rest, now_ms, offset_secs)
                };
                out.insert(
                    key.to_string(),
                    BucketReading {
                        remaining_fraction,
                        reset_at_ms,
                        disabled,
                    },
                );
            }
        }
    }
    out
}

/// The model agy's statusline names (its second line starts with it, or sits
/// inside a powerline segment like ` Gemini 4 Neon  ...`).
pub fn parse_pane_model(screen: &str) -> Option<String> {
    let plain = crate::moss::inbox::plain(screen);
    for line in plain.lines().rev().take(12) {
        let t = line.trim();
        for m in KNOWN_MODELS {
            if t.contains(m) {
                return Some((*m).to_string());
            }
        }
        for seg in t.split(['\u{e0b0}', '\u{e0b1}', '|']) {
            let cleaned = seg
                .trim()
                .trim_start_matches(|c: char| !c.is_ascii_alphanumeric())
                .trim();
            if cleaned.starts_with("Gemini ") || cleaned.starts_with("Claude ") {
                let name = cleaned.split("  ").next().unwrap_or(cleaned).trim();
                if !name.is_empty() && name.len() <= 40 {
                    return Some(name.to_string());
                }
            }
        }
    }
    None
}

// ---------------------------------------------------------------- agy logs

/// The account an agy process signed in with, from its log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoginObs {
    pub email: String,
    #[serde(default)]
    pub auth_method: Option<String>,
    pub at_ms: i64,
    #[serde(default)]
    pub log_file: String,
}

/// A quota error agy logged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogExhaustion {
    pub email: Option<String>,
    pub at_ms: i64,
    pub reset_at_ms: Option<i64>,
}

/// The local UTC offset in seconds right now.
pub fn local_offset_secs() -> i32 {
    let secs = (crate::slot::now_ms() / 1000) as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: `localtime_r` initializes `tm` via a valid stack out-pointer.
    let ok = unsafe { !libc::localtime_r(&secs, &mut tm).is_null() };
    if ok {
        tm.tm_gmtoff as i32
    } else {
        0
    }
}

/// The time of a glog line (`I1218 12:47:17.822925 …`): the year is the
/// current one, or last year when that would put the line in the future
/// (a December line read in January).
pub fn parse_glog_ms(line: &str, now_ms: i64, offset_secs: i32) -> Option<i64> {
    let b = line.as_bytes();
    if b.len() < 21 || !matches!(b[0], b'I' | b'W' | b'E' | b'F') {
        return None;
    }
    let field = |s: &str| -> Option<u32> { s.parse().ok() };
    let month = field(line.get(1..3)?)?;
    let day = field(line.get(3..5)?)?;
    if b[5] != b' ' {
        return None;
    }
    let hh = field(line.get(6..8)?)?;
    let mm = field(line.get(9..11)?)?;
    let ss = field(line.get(12..14)?)?;
    let micros: u32 = line
        .get(15..)
        .map(|s| {
            s.chars()
                .take_while(char::is_ascii_digit)
                .collect::<String>()
        })
        .and_then(|s| s.get(..6.min(s.len())).and_then(|x| x.parse().ok()))
        .unwrap_or(0);
    let offset = time::UtcOffset::from_whole_seconds(offset_secs).ok()?;
    let now = time::OffsetDateTime::from_unix_timestamp(now_ms / 1000)
        .ok()?
        .to_offset(offset);
    let month = time::Month::try_from(u8::try_from(month).ok()?).ok()?;
    let build = |year: i32| -> Option<i64> {
        let date = time::Date::from_calendar_date(year, month, u8::try_from(day).ok()?).ok()?;
        let t = time::Time::from_hms_micro(
            u8::try_from(hh).ok()?,
            u8::try_from(mm).ok()?,
            u8::try_from(ss).ok()?,
            micros,
        )
        .ok()?;
        let dt = time::PrimitiveDateTime::new(date, t).assume_offset(offset);
        Some((dt.unix_timestamp_nanos() / 1_000_000) as i64)
    };
    let ms = build(now.year())?;
    if ms > now_ms + 86_400_000 {
        build(now.year() - 1)
    } else {
        Some(ms)
    }
}

/// Split a glog line (`I1220 23:55:04.726630 100 file.go:42] body`) into its
/// `(header, body)` around the first `] `.
fn split_glog_line(line: &str) -> Option<(&str, &str)> {
    let first = line.as_bytes().first().copied()?;
    if !matches!(first, b'I' | b'W' | b'E' | b'F') {
        return None;
    }
    line.split_once("] ")
}

/// `(email, auth_method)` from a real `server_oauth.go` `applyAuthResult:` line.
/// Anchored to the glog source header and exact message prefix so user prompts
/// echoed by `input_loop.go` (`HandleUserInput called with text: ...`) can never
/// spoof a login.
pub fn parse_auth_line(line: &str) -> Option<(String, Option<String>)> {
    let (header, body) = split_glog_line(line)?;
    if !line.starts_with('I') || !header.contains("server_oauth.go:") {
        return None;
    }
    let rest = body.strip_prefix("applyAuthResult:")?;
    let email = rest
        .split("email=")
        .nth(1)?
        .split([',', ' '])
        .next()?
        .trim()
        .to_string();
    if !valid_email(&email) {
        return None;
    }
    let method = rest
        .split("authMethod=")
        .nth(1)
        .and_then(|m| m.split([',', ' ']).next())
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .map(str::to_string);
    Some((email, method))
}

/// Whether a glog line is a real Antigravity logout event emitted by `agy`'s
/// auth subsystem (`auth_manager.go` / `server_oauth.go`), rather than a user
/// prompt or agent report echoed by `input_loop.go` (`HandleUserInput`).
pub fn is_logout_log_line(line: &str) -> bool {
    let Some((header, body)) = split_glog_line(line) else {
        return false;
    };
    line.starts_with('I')
        && body.trim() == "Logging out current user"
        && (header.contains("auth_manager.go:") || header.contains("server_oauth.go:"))
}

/// Whether a glog line records Antigravity's unified OAuth flow completing a
/// fresh sign-in (`unified_oauth.go` / `auth.go`). Unified OAuth writes the new
/// token file without emitting a legacy `server_oauth.go: applyAuthResult:` line.
pub fn is_auth_completed_log_line(line: &str) -> bool {
    let Some((header, body)) = split_glog_line(line) else {
        return false;
    };
    if !line.starts_with('I') {
        return false;
    }
    (header.contains("unified_oauth.go:")
        && body.starts_with("unifiedOAuth: authenticated successfully"))
        || (header.contains("auth.go:") && body.starts_with("ChainedAuth: unified auth completed"))
}

/// Whether a log line records agy running out of quota.
pub fn is_exhaustion_log_line(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    line.starts_with('E')
        && (lower.contains("resourceexhausted") || lower.contains("resource_exhausted"))
        && (lower.contains("429") || lower.contains("quota"))
}

#[derive(Debug, Clone, Default)]
struct FileScan {
    logins: Vec<LoginObs>,
    exhaustion: Vec<LogExhaustion>,
    last_logout_at_ms: Option<i64>,
    last_auth_completed_at_ms: Option<i64>,
}

/// Parse the text of one log file.
fn scan_text(text: &str, file: &str, now_ms: i64, offset: i32) -> FileScan {
    let mut out = FileScan::default();
    let mut email: Option<String> = None;
    for line in text.lines() {
        if let Some((e, method)) = parse_auth_line(line) {
            if let Some(at) = parse_glog_ms(line, now_ms, offset) {
                email = Some(e.clone());
                out.logins.push(LoginObs {
                    email: e,
                    auth_method: method,
                    at_ms: at,
                    log_file: file.to_string(),
                });
            }
        } else if is_logout_log_line(line) {
            if let Some(at) = parse_glog_ms(line, now_ms, offset) {
                out.last_logout_at_ms = Some(out.last_logout_at_ms.map_or(at, |prev| prev.max(at)));
            }
        } else if is_auth_completed_log_line(line) {
            if let Some(at) = parse_glog_ms(line, now_ms, offset) {
                out.last_auth_completed_at_ms = Some(
                    out.last_auth_completed_at_ms
                        .map_or(at, |prev| prev.max(at)),
                );
            }
        } else if is_exhaustion_log_line(line) {
            if let Some(at) = parse_glog_ms(line, now_ms, offset) {
                out.exhaustion.push(LogExhaustion {
                    email: email.clone(),
                    at_ms: at,
                    reset_at_ms: parse_resets_in(line).map(|s| at + s * 1000),
                });
            }
        }
    }
    out
}

const LOG_HEAD_BYTES: u64 = 32 * 1024;
const LOG_TAIL_BYTES: u64 = 512 * 1024;
const LOG_FILES: usize = 24;

/// Parse the startup timestamp from an agy log filename (`cli-YYYYMMDD_HHMMSS.log`).
pub fn parse_cli_log_start_ms(file_name: &str, offset_secs: i32) -> Option<i64> {
    let body = file_name.strip_prefix("cli-")?.strip_suffix(".log")?;
    if body.len() != 15 || body.as_bytes()[8] != b'_' {
        return None;
    }
    let year: i32 = body.get(0..4)?.parse().ok()?;
    let month: u8 = body.get(4..6)?.parse().ok()?;
    let day: u8 = body.get(6..8)?.parse().ok()?;
    let hh: u8 = body.get(9..11)?.parse().ok()?;
    let mm: u8 = body.get(11..13)?.parse().ok()?;
    let ss: u8 = body.get(13..15)?.parse().ok()?;
    let offset = time::UtcOffset::from_whole_seconds(offset_secs).ok()?;
    let month = time::Month::try_from(month).ok()?;
    let date = time::Date::from_calendar_date(year, month, day).ok()?;
    let t = time::Time::from_hms(hh, mm, ss).ok()?;
    let dt = time::PrimitiveDateTime::new(date, t).assume_offset(offset);
    Some((dt.unix_timestamp_nanos() / 1_000_000) as i64)
}

/// Parse `LC_ALL=C ps -o lstart=` output (`Fri Dec 18 12:53:48 2026`) into epoch ms.
pub fn parse_ps_lstart_ms(text: &str, offset_secs: i32) -> Option<i64> {
    let parts: Vec<&str> = text.split_whitespace().collect();
    if parts.len() != 5 {
        return None;
    }
    let month = match parts[1] {
        "Jan" => time::Month::January,
        "Feb" => time::Month::February,
        "Mar" => time::Month::March,
        "Apr" => time::Month::April,
        "May" => time::Month::May,
        "Jun" => time::Month::June,
        "Jul" => time::Month::July,
        "Aug" => time::Month::August,
        "Sep" => time::Month::September,
        "Oct" => time::Month::October,
        "Nov" => time::Month::November,
        "Dec" => time::Month::December,
        _ => return None,
    };
    let day: u8 = parts[2].parse().ok()?;
    let mut hms = parts[3].split(':');
    let hh: u8 = hms.next()?.parse().ok()?;
    let mm: u8 = hms.next()?.parse().ok()?;
    let ss: u8 = hms.next()?.parse().ok()?;
    let year: i32 = parts[4].parse().ok()?;
    let offset = time::UtcOffset::from_whole_seconds(offset_secs).ok()?;
    let date = time::Date::from_calendar_date(year, month, day).ok()?;
    let t = time::Time::from_hms(hh, mm, ss).ok()?;
    let dt = time::PrimitiveDateTime::new(date, t).assume_offset(offset);
    Some((dt.unix_timestamp_nanos() / 1_000_000) as i64)
}

fn read_head(path: &Path) -> Option<String> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let f = std::fs::File::open(path).ok()?;
    let mut buf = Vec::with_capacity(meta.len().min(LOG_HEAD_BYTES) as usize);
    f.take(LOG_HEAD_BYTES).read_to_end(&mut buf).ok()?;
    Some(String::from_utf8_lossy(&buf).into_owned())
}

fn read_tail(path: &Path) -> Option<String> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let mut f = std::fs::File::open(path).ok()?;
    let len = meta.len();
    let start = len.saturating_sub(LOG_TAIL_BYTES);
    let mut out = String::new();
    if start > 0 {
        // Keep the head where `applyAuthResult:` lives on long-running sessions.
        let mut head = Vec::with_capacity(LOG_HEAD_BYTES as usize);
        (&f).take(LOG_HEAD_BYTES).read_to_end(&mut head).ok()?;
        out.push_str(&String::from_utf8_lossy(&head));
        out.push('\n');
    }
    f.seek(SeekFrom::Start(start)).ok()?;
    let mut buf = Vec::with_capacity((len - start) as usize);
    f.take(LOG_TAIL_BYTES).read_to_end(&mut buf).ok()?;
    let mut text = String::from_utf8_lossy(&buf).into_owned();
    if start > 0 {
        if let Some(nl) = text.find('\n') {
            text.drain(..=nl);
        }
    }
    out.push_str(&text);
    Some(out)
}

type HeadEmailCache = HashMap<PathBuf, (Option<SystemTime>, Option<String>)>;
static HEAD_EMAIL_CACHE: Mutex<Option<HeadEmailCache>> = Mutex::new(None);

fn cached_head_email(path: &Path) -> Option<String> {
    let mtime = std::fs::symlink_metadata(path).ok()?.modified().ok();
    let mut guard = HEAD_EMAIL_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let cache = guard.get_or_insert_with(HashMap::new);
    if let Some((cached_mtime, email)) = cache.get(path) {
        if *cached_mtime == mtime {
            return email.clone();
        }
    }
    let email = read_head(path).and_then(|head| {
        head.lines()
            .find_map(parse_auth_line)
            .map(|(email, _)| email)
    });
    if cache.len() > 256 {
        cache.clear();
    }
    cache.insert(path.to_path_buf(), (mtime, email.clone()));
    email
}

/// Match an agy process start time to its own `cli-YYYYMMDD_HHMMSS.log` file
/// and return the account email logged in its header (`applyAuthResult`).
pub fn email_for_process_start(data_dir: &Path, started_at_ms: i64) -> Option<String> {
    let offset = local_offset_secs();
    let mut best: Option<(i64, PathBuf)> = None;
    for entry in std::fs::read_dir(data_dir.join("log"))
        .into_iter()
        .flatten()
        .flatten()
    {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(log_ms) = parse_cli_log_start_ms(&name, offset) else {
            continue;
        };
        let delta = log_ms - started_at_ms;
        if (-3_000..=20_000).contains(&delta) {
            let score = delta.abs();
            if best.as_ref().is_none_or(|(b, _)| score < *b) {
                best = Some((score, entry.path()));
            }
        }
    }
    best.and_then(|(_, p)| cached_head_email(&p))
}

type ScanCache = HashMap<PathBuf, (u64, Option<SystemTime>, i64, FileScan)>;
static SCAN_CACHE: Mutex<Option<ScanCache>> = Mutex::new(None);

/// The newest agy log files (`log/cli-*.log` by mtime, plus `cli.log`).
fn log_files(data_dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<(SystemTime, PathBuf)> = std::fs::read_dir(data_dir.join("log"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            if !(name.starts_with("cli") && name.ends_with(".log")) {
                return None;
            }
            let m = std::fs::symlink_metadata(e.path()).ok()?;
            m.is_file()
                .then(|| (m.modified().unwrap_or(SystemTime::UNIX_EPOCH), e.path()))
        })
        .collect();
    files.sort_by_key(|a| std::cmp::Reverse(a.0));
    let mut out: Vec<PathBuf> = files.into_iter().take(LOG_FILES).map(|(_, p)| p).collect();
    let main = data_dir.join("cli.log");
    if main.is_file() {
        out.push(main);
    }
    out
}

/// What agy's logs say: every login, logout and quota error in the newest files.
#[derive(Debug, Clone, Default)]
pub struct LogScan {
    pub logins: Vec<LoginObs>,
    pub exhaustion: Vec<LogExhaustion>,
    pub last_logout_at_ms: Option<i64>,
    pub last_auth_completed_at_ms: Option<i64>,
}

impl LogScan {
    /// The newest `applyAuthResult:` login across all files, regardless of any
    /// subsequent logout event.
    pub fn newest_login_raw(&self) -> Option<LoginObs> {
        self.logins.iter().max_by_key(|l| l.at_ms).cloned()
    }

    /// True when an explicit `Logging out current user` event occurred at or
    /// after the newest sign-in (`applyAuthResult:` or unified OAuth completion).
    pub fn is_logged_out(&self) -> bool {
        let Some(out_ms) = self.last_logout_at_ms else {
            return false;
        };
        let newest_signin = [
            self.newest_login_raw().map(|l| l.at_ms),
            self.last_auth_completed_at_ms,
        ]
        .into_iter()
        .flatten()
        .max();
        match newest_signin {
            Some(signin_ms) => out_ms >= signin_ms,
            None => true,
        }
    }

    /// The newest active login across all files: the machine's current account.
    /// Returns `None` when an explicit logout happened at or after that login.
    pub fn current_login(&self) -> Option<LoginObs> {
        let best = self.newest_login_raw()?;
        if self
            .last_logout_at_ms
            .is_some_and(|out_ms| out_ms >= best.at_ms)
        {
            return None;
        }
        Some(best)
    }
}

/// Scan agy's logs (bounded tails, cached by size and mtime).
pub fn scan_logs(data_dir: &Path, now_ms: i64) -> LogScan {
    let offset = local_offset_secs();
    let mut guard = SCAN_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let cache = guard.get_or_insert_with(HashMap::new);
    let mut out = LogScan::default();
    let files = log_files(data_dir);
    cache.retain(|p, _| files.contains(p));
    for path in files {
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        let key = (meta.len(), meta.modified().ok());
        let hit = cache
            .get(&path)
            .filter(|(len, mtime, at, _)| (*len, *mtime) == key && now_ms - at < 86_400_000)
            .map(|(_, _, _, scan)| scan.clone());
        let scan = match hit {
            Some(s) => s,
            None => {
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let s = read_tail(&path)
                    .map(|t| scan_text(&t, &name, now_ms, offset))
                    .unwrap_or_default();
                cache.insert(path.clone(), (key.0, key.1, now_ms, s.clone()));
                s
            }
        };
        out.logins.extend(scan.logins);
        out.exhaustion.extend(scan.exhaustion);
        if let Some(at) = scan.last_logout_at_ms {
            out.last_logout_at_ms = Some(out.last_logout_at_ms.map_or(at, |prev| prev.max(at)));
        }
        if let Some(at) = scan.last_auth_completed_at_ms {
            out.last_auth_completed_at_ms = Some(
                out.last_auth_completed_at_ms
                    .map_or(at, |prev| prev.max(at)),
            );
        }
    }
    out
}

/// The machine's current agy login: the newest `applyAuthResult` in its logs.
pub fn current_agy_login(data_dir: &Path, now_ms: i64) -> Option<LoginObs> {
    scan_logs(data_dir, now_ms).current_login()
}

// ---------------------------------------------------------------- persisted stores

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoginState {
    #[serde(default)]
    pub last_email: Option<String>,
    #[serde(default)]
    pub detected_at_ms: Option<i64>,
    #[serde(default)]
    pub auth_method: Option<String>,
    /// The email before the current one (where the stale sessions are).
    #[serde(default)]
    pub previous_email: Option<String>,
    /// True when local AGY credentials disappeared after a previously known login.
    #[serde(default)]
    pub logged_out: bool,
    /// Timestamp (ms since epoch) when logout was first detected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logged_out_at_ms: Option<i64>,
}

/// Detect a one-shot transition from signed-in to signed-out when local
/// Antigravity credentials disappear. Pure.
pub fn evaluate_logout_transition(
    prev: &LoginState,
    has_creds: bool,
    now_ms: i64,
) -> Option<LoginState> {
    if !has_creds && !prev.logged_out && prev.last_email.is_some() {
        Some(LoginState {
            last_email: prev.last_email.clone(),
            detected_at_ms: prev.detected_at_ms,
            auth_method: prev.auth_method.clone(),
            previous_email: prev.last_email.clone(),
            logged_out: true,
            logged_out_at_ms: Some(now_ms),
        })
    } else {
        None
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExhaustionHit {
    pub email: String,
    pub family: Family,
    pub at_ms: i64,
    #[serde(default)]
    pub reset_at_ms: Option<i64>,
    #[serde(default)]
    pub source: String,
}

impl ExhaustionHit {
    pub fn active(&self, now_ms: i64) -> bool {
        match self.reset_at_ms {
            Some(r) => r > now_ms,
            None => now_ms - self.at_ms < HIT_DEFAULT_MS,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ExhaustionStore {
    #[serde(default)]
    pub hits: Vec<ExhaustionHit>,
}

impl ExhaustionStore {
    /// Record a hit unless the same one is already there; drop stale ones.
    pub fn record(&mut self, hit: ExhaustionHit, now_ms: i64) -> bool {
        self.hits.retain(|h| h.active(now_ms));
        let dup = self.hits.iter().any(|h| {
            same_email(&h.email, &hit.email)
                && h.family == hit.family
                && (h.at_ms - hit.at_ms).abs() < 60_000
        });
        if dup {
            return false;
        }
        self.hits.push(hit);
        if self.hits.len() > 64 {
            let cut = self.hits.len() - 64;
            self.hits.drain(..cut);
        }
        true
    }
    pub fn active_for(&self, email: &str, family: Family, now_ms: i64) -> Option<&ExhaustionHit> {
        self.hits
            .iter()
            .filter(|h| same_email(&h.email, email) && h.family == family && h.active(now_ms))
            .max_by_key(|h| h.at_ms)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FailoverRecord {
    pub name: String,
    pub original_model: String,
    pub switched_to: String,
    pub at_ms: i64,
    #[serde(default)]
    pub email: Option<String>,
    /// When the original family's used-up bucket resets.
    #[serde(default)]
    pub original_reset_at_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FailoverEvent {
    pub session: String,
    pub from: String,
    pub to: String,
    pub at_ms: i64,
    #[serde(default)]
    pub kind: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FailoverStore {
    /// Per slot id.
    #[serde(default)]
    pub slots: BTreeMap<String, FailoverRecord>,
    #[serde(default)]
    pub recent: Vec<FailoverEvent>,
}

impl FailoverStore {
    pub fn push_event(&mut self, ev: FailoverEvent) {
        self.recent.push(ev);
        if self.recent.len() > 20 {
            let cut = self.recent.len() - 20;
            self.recent.drain(..cut);
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MigrationStore {
    /// The login the Owner said yes to (moving sessions onto it).
    #[serde(default)]
    pub approved_for_email: Option<String>,
    #[serde(default)]
    pub approved_at_ms: Option<i64>,
    /// The login the Owner was asked about.
    #[serde(default)]
    pub asked_for_email: Option<String>,
    #[serde(default)]
    pub asked_at_ms: Option<i64>,
    /// Slot ids waiting to be moved once idle.
    #[serde(default)]
    pub queued: Vec<String>,
    #[serde(default)]
    pub include_cron: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AlertState {
    /// Alert key → when it was sent.
    #[serde(default)]
    pub sent: BTreeMap<String, i64>,
}

impl AlertState {
    /// Whether `key` is new; records it. Keys older than 8 days are forgotten.
    pub fn first_time(&mut self, key: &str, now_ms: i64) -> bool {
        self.sent.retain(|_, at| now_ms - *at < 8 * 86_400_000);
        if self.sent.contains_key(key) {
            return false;
        }
        self.sent.insert(key.to_string(), now_ms);
        true
    }
}

/// Sessions the courier should not type into: their account has no quota
/// left in any family (slot id → until when).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DispatchPause {
    #[serde(default)]
    pub slots: BTreeMap<String, i64>,
}

/// Whether delivery into `slot_id` is paused for quota right now.
pub fn dispatch_paused(state: &Path, slot_id: &str, now_ms: i64) -> bool {
    let path = dispatch_pause_path(state);
    if !path.exists() {
        return false;
    }
    let p: DispatchPause = load_json(&path);
    p.slots.get(slot_id).is_some_and(|until| *until > now_ms)
}

/// Append one line to the agy journal (kept under 512 KiB).
pub fn journal(state: &Path, now_ms: i64, event: &str, detail: Value) {
    use std::io::Write;
    let path = journal_path(state);
    if fs_atomic::ensure_private_dir(&agy_state_dir(state)).is_err() {
        return;
    }
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > 512 * 1024) {
        let _ = std::fs::rename(&path, path.with_extension("jsonl.1"));
    }
    let line = json!({ "at_ms": now_ms, "event": event, "detail": detail });
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = f.set_permissions(std::fs::Permissions::from_mode(0o600));
        let _ = writeln!(f, "{line}");
    }
}

// ---------------------------------------------------------------- snapshot

/// One agy session cc-moss manages, as the snapshot needs it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ManagedAgySession {
    pub slot_id: String,
    pub name: String,
    pub session_ids: Vec<String>,
    pub running: bool,
    pub is_moss: bool,
    pub busy: bool,
    pub cron: u32,
    pub source: String,
    /// What the pane's statusline says right now (fresher than telemetry).
    pub pane_model: Option<String>,
    /// Account inferred from the process's own `cli-*.log` header when no
    /// statusline telemetry has arrived yet (e.g. sessions started pre-tap).
    pub fallback_email: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SessionView {
    pub slot_id: Option<String>,
    pub name: String,
    pub email: Option<String>,
    pub model: Option<String>,
    pub model_family: Family,
    pub source: String,
    pub stale_account: bool,
    pub is_moss: bool,
    pub busy: bool,
    pub cron: u32,
    pub observed_at_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BucketView {
    pub remaining_fraction: f64,
    pub reset_at_ms: Option<i64>,
    pub exhausted: bool,
    pub disabled: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AccountView {
    pub email: String,
    pub account_key: String,
    pub plan_tier: Option<String>,
    pub is_active_login: bool,
    pub observed_at_ms: Option<i64>,
    pub buckets: BTreeMap<String, BucketView>,
    /// Families a banner or log line said were used up.
    pub hit_families: Vec<Family>,
    /// Active exhaustion hit reset timestamps (`(family, reset_at_ms)`).
    pub hit_resets: Vec<(Family, i64)>,
}

impl AccountView {
    fn family_buckets(&self, fam: Family) -> impl Iterator<Item = &BucketView> {
        self.buckets
            .iter()
            .filter(move |(n, _)| name_family(n) == fam)
            .map(|(_, b)| b)
    }
    /// The smallest remaining fraction of `fam`, if any enabled bucket is known.
    pub fn min_remaining(&self, fam: Family) -> Option<f64> {
        self.family_buckets(fam)
            .filter(|b| !b.disabled)
            .map(|b| {
                if b.exhausted {
                    0.0
                } else {
                    b.remaining_fraction
                }
            })
            .reduce(f64::min)
    }
    pub fn family_exhausted(&self, fam: Family) -> bool {
        self.hit_families.contains(&fam) || self.family_buckets(fam).any(|b| b.exhausted)
    }
    /// Known to have quota in `fam` (not used up; unknown counts when
    /// `unknown_ok`, as for a freshly signed-in account).
    pub fn family_available(&self, fam: Family, unknown_ok: bool) -> bool {
        if self.family_exhausted(fam) {
            return false;
        }
        self.min_remaining(fam)
            .map_or(unknown_ok, |r| r > EXHAUSTED_EPS)
    }
    /// When the used-up buckets (or active exhaustion hits) of `fam` reset (the earliest).
    pub fn family_reset_at(&self, fam: Family) -> Option<i64> {
        self.family_buckets(fam)
            .filter(|b| b.exhausted)
            .filter_map(|b| b.reset_at_ms)
            .chain(
                self.hit_resets
                    .iter()
                    .filter(move |(f, _)| *f == fam)
                    .map(|(_, r)| *r),
            )
            .min()
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct AgyQuotaSnapshot {
    pub now_ms: i64,
    pub active_login: Option<LoginObs>,
    pub accounts: Vec<AccountView>,
    pub sessions: Vec<SessionView>,
}

impl AgyQuotaSnapshot {
    pub fn account(&self, email: &str) -> Option<&AccountView> {
        self.accounts.iter().find(|a| same_email(&a.email, email))
    }
    pub fn active_account(&self) -> Option<&AccountView> {
        self.accounts.iter().find(|a| a.is_active_login)
    }
    pub fn active_email(&self) -> Option<&str> {
        self.active_login.as_ref().map(|l| l.email.as_str())
    }
    pub fn stale_sessions(&self) -> impl Iterator<Item = &SessionView> {
        self.sessions.iter().filter(|s| s.stale_account)
    }
}

/// Kernel-backed liveness check for an Antigravity (`agy`) conversation via its
/// POSIX presence lock file (`<data_dir>/presence/<conv_id>.lock`).
///
/// While an `agy` process owns a conversation, it holds an exclusive `flock` on
/// that file; the kernel releases the lock the instant the process exits or
/// crashes. Probing with `LOCK_SH | LOCK_NB` is strictly read-only, takes
/// microseconds, and never blocks or spawns a subprocess.
///
/// When no presence lock file exists (e.g. older builds or test fixtures), this
/// falls back to `true` so callers continue honoring `TERMINAL_RECENT_MS`.
pub fn is_agy_conversation_alive(data_dir: &Path, conv_id: &str) -> bool {
    let trimmed = conv_id.trim();
    if trimmed.is_empty()
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
        || trimmed.contains('\0')
    {
        return false;
    }
    let lock_path = data_dir.join("presence").join(format!("{trimmed}.lock"));
    let Ok(meta) = std::fs::symlink_metadata(&lock_path) else {
        return true;
    };
    if !meta.file_type().is_file() {
        return true;
    }
    #[cfg(unix)]
    {
        use std::os::unix::io::AsRawFd;
        let Ok(file) = std::fs::File::open(&lock_path) else {
            return true;
        };
        // SAFETY: `file` owns a valid open descriptor for the duration of the syscall.
        let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_SH | libc::LOCK_NB) };
        if rc == 0 {
            let _ = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_UN) };
            return false;
        }
        let err = std::io::Error::last_os_error();
        err.kind() == std::io::ErrorKind::WouldBlock
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// Build the snapshot from telemetry, the current login, managed sessions and
/// banner/log hits. Pure.
pub fn build_snapshot(
    telemetry: &[TelemetryRecord],
    login: Option<&LoginObs>,
    managed: &[ManagedAgySession],
    hits: &ExhaustionStore,
    now_ms: i64,
) -> AgyQuotaSnapshot {
    build_snapshot_with_terminal_filter(
        telemetry,
        login,
        managed,
        hits,
        now_ms,
        &HashSet::new(),
        |_| true,
    )
}

/// Same as [`build_snapshot`], additionally excluding known non-running managed
/// conversation IDs (e.g. closed/archived or pre-restart Moss conversations)
/// and verifying bare-terminal liveness via `is_terminal_alive`.
pub fn build_snapshot_with_terminal_filter<F>(
    telemetry: &[TelemetryRecord],
    login: Option<&LoginObs>,
    managed: &[ManagedAgySession],
    hits: &ExhaustionStore,
    now_ms: i64,
    inactive_managed_session_ids: &HashSet<String>,
    is_terminal_alive: F,
) -> AgyQuotaSnapshot
where
    F: Fn(&str) -> bool,
{
    let mut recs: Vec<&TelemetryRecord> = telemetry.iter().collect();
    recs.sort_by_key(|r| r.observed_at_ms);

    // Accounts, by email, with the latest reading of each bucket.
    let mut order: Vec<String> = Vec::new();
    let mut accounts: HashMap<String, AccountView> = HashMap::new();
    let mut ensure = |email: &str, order: &mut Vec<String>| {
        let key = email.trim().to_ascii_lowercase();
        if !accounts.contains_key(&key) {
            order.push(key.clone());
            accounts.insert(
                key.clone(),
                AccountView {
                    email: email.trim().to_string(),
                    account_key: account_key(email),
                    plan_tier: None,
                    is_active_login: login.is_some_and(|l| same_email(&l.email, email)),
                    observed_at_ms: None,
                    buckets: BTreeMap::new(),
                    hit_families: Vec::new(),
                    hit_resets: Vec::new(),
                },
            );
        }
        key
    };
    if let Some(l) = login {
        ensure(&l.email, &mut order);
    }
    let mut readings: Vec<(String, &TelemetryRecord)> = Vec::new();
    for r in &recs {
        if let Some(e) = r.email.as_deref() {
            let key = ensure(e, &mut order);
            readings.push((key, r));
        }
    }
    for m in managed.iter().filter(|m| m.running) {
        if let Some(e) = m.fallback_email.as_deref() {
            ensure(e, &mut order);
        }
    }
    let mut bucket_observed: HashMap<(String, String), i64> = HashMap::new();
    for (key, r) in readings {
        let acct = accounts.get_mut(&key).expect("account just ensured");
        acct.observed_at_ms = Some(r.observed_at_ms);
        if r.plan_tier.is_some() {
            acct.plan_tier.clone_from(&r.plan_tier);
        }
        for (name, b) in &r.buckets {
            let is_placeholder =
                !b.disabled && b.remaining_fraction >= 0.9999 && b.reset_at_ms.is_none();
            if is_placeholder {
                let keep_existing = acct
                    .buckets
                    .get(name)
                    .is_some_and(|existing| existing.reset_at_ms.is_some())
                    && bucket_observed
                        .get(&(key.clone(), name.clone()))
                        .is_some_and(|prev_at| {
                            r.observed_at_ms.saturating_sub(*prev_at) <= PLACEHOLDER_GUARD_MS
                                && now_ms.saturating_sub(*prev_at) <= PLACEHOLDER_GUARD_MS
                        });
                if keep_existing {
                    continue;
                }
            }
            acct.buckets.insert(
                name.clone(),
                BucketView {
                    remaining_fraction: b.remaining_fraction,
                    reset_at_ms: b.reset_at_ms,
                    exhausted: b.exhausted_at(now_ms),
                    disabled: b.disabled,
                },
            );
            bucket_observed.insert((key.clone(), name.clone()), r.observed_at_ms);
        }
    }
    for acct in accounts.values_mut() {
        for fam in [Family::Gemini, Family::Claude] {
            if let Some(hit) = hits.active_for(&acct.email, fam, now_ms) {
                // A hit newer than the last reading wins.
                let newer = acct.observed_at_ms.is_none_or(|o| hit.at_ms >= o - 60_000);
                if newer {
                    acct.hit_families.push(fam);
                    if let Some(reset_ms) = hit.reset_at_ms {
                        acct.hit_resets.push((fam, reset_ms));
                    }
                }
            }
        }
    }

    let active_email = login.map(|l| l.email.clone());
    let stale = |email: Option<&str>| match (email, active_email.as_deref()) {
        (Some(e), Some(a)) => !same_email(e, a),
        _ => false,
    };

    // Managed sessions, matched to their telemetry by conversation id.
    let mut matched: HashSet<String> = HashSet::new();
    let mut sessions = Vec::new();
    for m in managed.iter().filter(|m| m.running) {
        let rec = recs
            .iter()
            .rev()
            .find(|r| {
                r.conversation_id
                    .as_deref()
                    .is_some_and(|c| m.session_ids.iter().any(|s| s == c))
            })
            .copied();
        if let Some(c) = rec.and_then(|r| r.conversation_id.clone()) {
            matched.insert(c);
        }
        let email = rec
            .and_then(|r| r.email.clone())
            .or_else(|| m.fallback_email.clone());
        let model = m
            .pane_model
            .clone()
            .or_else(|| rec.and_then(|r| r.model_display.clone()));
        sessions.push(SessionView {
            slot_id: Some(m.slot_id.clone()),
            name: m.name.clone(),
            stale_account: stale(email.as_deref()),
            email,
            model_family: model.as_deref().map(model_family).unwrap_or_default(),
            model,
            source: if m.source.is_empty() {
                "tmux".into()
            } else {
                m.source.clone()
            },
            is_moss: m.is_moss,
            busy: m.busy,
            cron: m.cron,
            observed_at_ms: rec.map(|r| r.observed_at_ms),
        });
    }
    // Terminal sessions cc-moss does not manage, still drawing recently.
    for r in recs.iter().rev() {
        if r.probe || now_ms - r.observed_at_ms > TERMINAL_RECENT_MS {
            continue;
        }
        let Some(c) = r.conversation_id.as_deref() else {
            continue;
        };
        if inactive_managed_session_ids.contains(c) || !is_terminal_alive(c) {
            continue;
        }
        if !matched.insert(c.to_string()) {
            continue;
        }
        let name = r
            .cwd
            .as_deref()
            .and_then(|p| Path::new(p).file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "terminal".into());
        sessions.push(SessionView {
            slot_id: None,
            name,
            stale_account: stale(r.email.as_deref()),
            email: r.email.clone(),
            model: r.model_display.clone(),
            model_family: r.model_family,
            source: "terminal".into(),
            is_moss: false,
            busy: false,
            cron: 0,
            observed_at_ms: Some(r.observed_at_ms),
        });
    }

    let accounts = order
        .into_iter()
        .filter_map(|k| accounts.remove(&k))
        .collect();
    AgyQuotaSnapshot {
        now_ms,
        active_login: login.cloned(),
        accounts,
        sessions,
    }
}

// ---------------------------------------------------------------- failover policy

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SwitchKind {
    Failover,
    SwitchBack,
}

#[derive(Debug, Clone, PartialEq)]
pub enum AgyAction {
    /// Switch the session's model in place.
    SwitchModel {
        slot_id: String,
        name: String,
        from_model: Option<String>,
        to_model: String,
        kind: SwitchKind,
        /// The original family's reset, kept on the failover record.
        original_reset_at_ms: Option<i64>,
        /// The last turn failed on quota: nudge it to carry on afterwards.
        nudge: bool,
        /// Claude 5h left when failing over to Claude (for the stopgap note).
        claude_5h_remaining: Option<f64>,
    },
    /// Restart the session onto the newer login (keeps its conversation).
    Migrate {
        slot_id: String,
        name: String,
        nudge: bool,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum PolicyNote {
    /// Both families are used up on this account; sessions there are paused.
    BothExhausted {
        email: String,
        slot_ids: Vec<String>,
    },
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct PolicyOutput {
    pub actions: Vec<AgyAction>,
    pub notes: Vec<PolicyNote>,
    /// Busy sessions that need something once idle.
    pub deferred: Vec<String>,
}

pub struct PolicyInput<'a> {
    pub snapshot: &'a AgyQuotaSnapshot,
    pub failover: &'a FailoverStore,
    pub auto_failover: bool,
    pub auto_switch_back: bool,
    /// Slot ids whose last turn ended on the quota banner.
    pub banner_slots: &'a HashSet<String>,
}

fn other_family(f: Family) -> Family {
    match f {
        Family::Gemini => Family::Claude,
        Family::Claude => Family::Gemini,
        Family::Other => Family::Other,
    }
}

/// What to do about quota for every managed session. Pure.
///
/// Order of preference for a session whose model family ran out:
/// 1. it is on an older account and the current login still has Gemini
///    quota → restart it onto the current login (Gemini kept/restored);
/// 2. a Gemini session whose account still has > 20% Claude → switch to
///    Claude as a short stopgap;
/// 3. a Claude session whose account still has Gemini → back to Gemini;
/// 4. nothing left anywhere → note it (pause delivery, ask to migrate).
pub fn plan_failover(input: &PolicyInput<'_>) -> PolicyOutput {
    let snap = input.snapshot;
    let now = snap.now_ms;
    let mut out = PolicyOutput::default();
    let active = snap.active_account();
    let mut both: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for s in &snap.sessions {
        let Some(slot_id) = s.slot_id.as_deref() else {
            continue;
        };
        let Some(email) = s.email.as_deref() else {
            continue;
        };
        let Some(acct) = snap.account(email) else {
            continue;
        };
        let fam = s.model_family;
        let record = input.failover.slots.get(slot_id);

        // Both families gone on this account.
        if acct.family_exhausted(Family::Gemini) && acct.family_exhausted(Family::Claude) {
            both.entry(acct.email.clone())
                .or_default()
                .push(slot_id.to_string());
        }

        let exhausted_here =
            matches!(fam, Family::Gemini | Family::Claude) && acct.family_exhausted(fam);
        if exhausted_here {
            if !input.auto_failover {
                continue;
            }
            if s.busy {
                out.deferred.push(slot_id.to_string());
                continue;
            }
            let nudge = input.banner_slots.contains(slot_id);
            // 1. Move onto the newer login when it has Gemini.
            let newer_has_gemini =
                s.stale_account && active.is_some_and(|a| a.family_available(Family::Gemini, true));
            if newer_has_gemini && s.cron == 0 {
                out.actions.push(AgyAction::Migrate {
                    slot_id: slot_id.to_string(),
                    name: s.name.clone(),
                    nudge,
                });
                continue;
            }
            let other = other_family(fam);
            let to = match other {
                Family::Claude
                    if acct
                        .min_remaining(Family::Claude)
                        .is_some_and(|r| r > CLAUDE_FAILOVER_MIN)
                        && !acct.family_exhausted(Family::Claude) =>
                {
                    Some(MODEL_CLAUDE_FAILOVER)
                }
                Family::Gemini if acct.family_available(Family::Gemini, false) => {
                    Some(MODEL_GEMINI_FAILOVER)
                }
                _ => None,
            };
            if let Some(to) = to {
                // A session already failed over keeps its first original.
                out.actions.push(AgyAction::SwitchModel {
                    slot_id: slot_id.to_string(),
                    name: s.name.clone(),
                    from_model: s.model.clone(),
                    to_model: to.to_string(),
                    kind: SwitchKind::Failover,
                    original_reset_at_ms: acct.family_reset_at(fam),
                    nudge,
                    claude_5h_remaining: acct
                        .buckets
                        .get("claude_5h")
                        .map(|b| b.remaining_fraction),
                });
            }
            continue;
        }

        // Switch back once the original family has quota again.
        if let Some(rec) = record {
            if !input.auto_switch_back {
                continue;
            }
            let orig_fam = model_family(&rec.original_model);
            let on_fallback = s
                .model
                .as_deref()
                .is_some_and(|m| m.eq_ignore_ascii_case(&rec.switched_to))
                || (fam != orig_fam && fam != Family::Other);
            if !on_fallback {
                continue;
            }
            let min = acct.min_remaining(orig_fam);
            let reset_passed = rec.original_reset_at_ms.is_some_and(|r| r <= now);
            let ready = !acct.family_exhausted(orig_fam)
                && (min.is_some_and(|m| m > 0.5)
                    || (reset_passed && min.is_none_or(|m| m > EXHAUSTED_EPS)));
            if !ready {
                continue;
            }
            if s.busy {
                out.deferred.push(slot_id.to_string());
                continue;
            }
            out.actions.push(AgyAction::SwitchModel {
                slot_id: slot_id.to_string(),
                name: s.name.clone(),
                from_model: s.model.clone(),
                to_model: rec.original_model.clone(),
                kind: SwitchKind::SwitchBack,
                original_reset_at_ms: None,
                nudge: false,
                claude_5h_remaining: None,
            });
        }
    }
    for (email, slot_ids) in both {
        out.notes
            .push(PolicyNote::BothExhausted { email, slot_ids });
    }
    // Moss goes last so the rest is settled before it is touched.
    out.actions.sort_by_key(|a| {
        let id = match a {
            AgyAction::SwitchModel { slot_id, .. } | AgyAction::Migrate { slot_id, .. } => slot_id,
        };
        snap.sessions
            .iter()
            .any(|s| s.is_moss && s.slot_id.as_deref() == Some(id))
    });
    out
}

// ---------------------------------------------------------------- migration planning

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigrationStep {
    pub slot_id: String,
    pub name: String,
    pub is_moss: bool,
    pub cron: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MigrationPlan {
    pub steps: Vec<MigrationStep>,
    /// Busy now: queued for later.
    pub queued: Vec<MigrationStep>,
    /// Left alone, with why (`has-cron`).
    pub skipped: Vec<(MigrationStep, &'static str)>,
}

/// Which stale managed sessions to move onto the current login, in order
/// (Moss last). Pure.
pub fn plan_migration(
    snap: &AgyQuotaSnapshot,
    include_cron: bool,
    only: &[String],
) -> MigrationPlan {
    let mut plan = MigrationPlan::default();
    let mut moss: Vec<(MigrationStep, bool)> = Vec::new();
    for s in snap.stale_sessions() {
        let Some(slot_id) = s.slot_id.clone() else {
            continue;
        };
        if !only.is_empty()
            && !only
                .iter()
                .any(|o| o == &s.name || slot_id.starts_with(o.as_str()))
        {
            continue;
        }
        let step = MigrationStep {
            slot_id,
            name: s.name.clone(),
            is_moss: s.is_moss,
            cron: s.cron,
        };
        if s.cron > 0 && !include_cron {
            plan.skipped.push((step, "has-cron"));
            continue;
        }
        if s.is_moss {
            moss.push((step, s.busy));
            continue;
        }
        if s.busy {
            plan.queued.push(step);
        } else {
            plan.steps.push(step);
        }
    }
    for (step, busy) in moss {
        if busy {
            plan.queued.push(step);
        } else {
            plan.steps.push(step);
        }
    }
    plan
}

// ---------------------------------------------------------------- alerts

#[derive(Debug, Clone, PartialEq)]
pub enum AlertKind {
    /// A bucket of the current login is running low.
    Low {
        email: String,
        bucket: String,
        remaining: f64,
        reset_at_ms: Option<i64>,
    },
    /// A new login showed up and sessions are still on the old one.
    NewLogin {
        email: String,
        plan_tier: Option<String>,
        stale: usize,
        stale_exhausted: usize,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Alert {
    pub key: String,
    pub kind: AlertKind,
}

/// Alerts the snapshot calls for (deduplication happens with [`AlertState`]).
/// Also returns the login state to persist. Pure.
pub fn plan_alerts(
    snap: &AgyQuotaSnapshot,
    login_state: &LoginState,
    migration: &MigrationStore,
) -> (Vec<Alert>, LoginState) {
    let mut alerts = Vec::new();
    let mut next = login_state.clone();
    if let Some(active) = snap.active_account() {
        for (name, b) in &active.buckets {
            let fam = name_family(name);
            if fam == Family::Other || b.exhausted {
                continue;
            }
            if b.remaining_fraction <= LOW_FRACTION && b.remaining_fraction > EXHAUSTED_EPS {
                let period = b.reset_at_ms.map_or(0, |r| r / 3_600_000);
                alerts.push(Alert {
                    key: format!("low:{}:{name}:{period}", active.account_key),
                    kind: AlertKind::Low {
                        email: active.email.clone(),
                        bucket: name.clone(),
                        remaining: b.remaining_fraction,
                        reset_at_ms: b.reset_at_ms,
                    },
                });
            }
        }
    }
    if let Some(login) = &snap.active_login {
        let changed = login_state
            .last_email
            .as_deref()
            .is_some_and(|e| !same_email(e, &login.email));
        if changed {
            next.previous_email.clone_from(&login_state.last_email);
        }
        if login_state.logged_out
            || login_state
                .last_email
                .as_deref()
                .is_none_or(|e| !same_email(e, &login.email))
        {
            next.last_email = Some(login.email.clone());
            next.detected_at_ms = Some(login.at_ms);
            next.auth_method.clone_from(&login.auth_method);
            next.logged_out = false;
            next.logged_out_at_ms = None;
        } else if login_state.logged_out_at_ms.is_some() {
            next.logged_out_at_ms = None;
        }
        let stale: Vec<&SessionView> = snap
            .stale_sessions()
            .filter(|s| s.slot_id.is_some())
            .collect();
        let stale_exhausted = stale
            .iter()
            .filter(|s| {
                s.email
                    .as_deref()
                    .and_then(|e| snap.account(e))
                    .is_some_and(|a| {
                        a.family_exhausted(Family::Gemini) || a.family_exhausted(Family::Claude)
                    })
            })
            .count();
        let already_asked = migration
            .asked_for_email
            .as_deref()
            .is_some_and(|e| same_email(e, &login.email))
            || migration
                .approved_for_email
                .as_deref()
                .is_some_and(|e| same_email(e, &login.email));
        if !stale.is_empty() && (changed || stale_exhausted > 0) && !already_asked {
            alerts.push(Alert {
                key: format!("login:{}", account_key(&login.email)),
                kind: AlertKind::NewLogin {
                    email: login.email.clone(),
                    plan_tier: snap.active_account().and_then(|a| a.plan_tier.clone()),
                    stale: stale.len(),
                    stale_exhausted,
                },
            });
        }
    }
    (alerts, next)
}

// ---------------------------------------------------------------- quota hibernation

fn default_schema() -> u32 {
    SCHEMA
}

/// Persisted host-level quota hibernation state (`<state>/agy/hibernate.json`, `0600`).
///
/// Full `email` is stored ONLY in this private file and NEVER serialized in API responses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuotaHibernationState {
    #[serde(default = "default_schema")]
    pub schema: u32,
    #[serde(default)]
    pub active: bool,
    #[serde(default)]
    pub since_ms: i64,
    #[serde(default)]
    pub updated_at_ms: i64,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub plan_tier: Option<String>,
    #[serde(default)]
    pub gemini_reset_at_ms: Option<i64>,
    #[serde(default)]
    pub claude_reset_at_ms: Option<i64>,
    #[serde(default)]
    pub earliest_reset_at_ms: Option<i64>,
    #[serde(default)]
    pub paused_sessions: usize,
    #[serde(default)]
    pub last_woke_at_ms: Option<i64>,
}

impl Default for QuotaHibernationState {
    fn default() -> Self {
        Self {
            schema: SCHEMA,
            active: false,
            since_ms: 0,
            updated_at_ms: 0,
            reason: None,
            email: None,
            plan_tier: None,
            gemini_reset_at_ms: None,
            claude_reset_at_ms: None,
            earliest_reset_at_ms: None,
            paused_sessions: 0,
            last_woke_at_ms: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HibernateTransition {
    Entered,
    WokeUp,
}

/// Evaluate quota-limit auto-hibernation from the current snapshot and prior state. Pure.
pub fn evaluate_hibernation(
    snap: &AgyQuotaSnapshot,
    prev: &QuotaHibernationState,
    paused_sessions: usize,
    now_ms: i64,
) -> (QuotaHibernationState, Option<HibernateTransition>) {
    let active_exhausted = snap.active_account().filter(|acct| {
        acct.family_exhausted(Family::Gemini) && acct.family_exhausted(Family::Claude)
    });
    if let Some(acct) = active_exhausted {
        let gemini_reset_at_ms = acct.family_reset_at(Family::Gemini);
        let claude_reset_at_ms = acct.family_reset_at(Family::Claude);
        let earliest_reset_at_ms = [gemini_reset_at_ms, claude_reset_at_ms]
            .into_iter()
            .flatten()
            .filter(|r| *r > now_ms)
            .min();
        let since_ms = if prev.active && prev.since_ms > 0 {
            prev.since_ms
        } else {
            now_ms
        };
        let transition = (!prev.active).then_some(HibernateTransition::Entered);
        let next = QuotaHibernationState {
            schema: SCHEMA,
            active: true,
            since_ms,
            updated_at_ms: now_ms,
            reason: Some("all_families_exhausted".to_string()),
            email: Some(acct.email.clone()),
            plan_tier: acct.plan_tier.clone(),
            gemini_reset_at_ms,
            claude_reset_at_ms,
            earliest_reset_at_ms,
            paused_sessions,
            last_woke_at_ms: prev.last_woke_at_ms,
        };
        (next, transition)
    } else {
        let transition = prev.active.then_some(HibernateTransition::WokeUp);
        let last_woke_at_ms = if prev.active {
            Some(now_ms)
        } else {
            prev.last_woke_at_ms
        };
        let next = QuotaHibernationState {
            schema: SCHEMA,
            active: false,
            since_ms: 0,
            updated_at_ms: now_ms,
            reason: None,
            email: None,
            plan_tier: None,
            gemini_reset_at_ms: None,
            claude_reset_at_ms: None,
            earliest_reset_at_ms: None,
            paused_sessions: 0,
            last_woke_at_ms,
        };
        (next, transition)
    }
}

/// Sanitized API JSON for [`QuotaHibernationState`] (masks `email`, never raw).
pub fn hibernation_api_json(st: &QuotaHibernationState) -> Value {
    json!({
        "schema": if st.schema == 0 { SCHEMA } else { st.schema },
        "active": st.active,
        "since_ms": st.since_ms,
        "updated_at_ms": st.updated_at_ms,
        "reason": st.reason,
        "email_masked": st.email.as_deref().map(mask_email),
        "plan_tier": st.plan_tier,
        "gemini_reset_at_ms": st.gemini_reset_at_ms,
        "claude_reset_at_ms": st.claude_reset_at_ms,
        "earliest_reset_at_ms": st.earliest_reset_at_ms,
        "paused_sessions": st.paused_sessions,
        "last_woke_at_ms": st.last_woke_at_ms,
    })
}

/// Whether the host is currently in agy quota-limit hibernation.
pub fn is_quota_hibernating(state: &Path, _now_ms: i64) -> bool {
    let path = hibernate_path(state);
    if !path.exists() {
        return false;
    }
    let st: QuotaHibernationState = load_json(&path);
    st.active
}

// ---------------------------------------------------------------- API shape

fn bucket_json(b: &BucketView) -> Value {
    json!({
        "remaining_fraction": b.remaining_fraction,
        "reset_at_ms": b.reset_at_ms,
        "exhausted": b.exhausted,
        "disabled": b.disabled,
    })
}

/// `GET /api/v1/agy/accounts` body (emails masked, never full).
pub fn accounts_api_json(
    snap: &AgyQuotaSnapshot,
    login_state: &LoginState,
    migration: &MigrationStore,
    failover: &FailoverStore,
    tap_installed: bool,
) -> Value {
    let active_login = snap.active_login.as_ref().map(|l| {
        json!({
            "email_masked": mask_email(&l.email),
            "plan_tier": snap.active_account().and_then(|a| a.plan_tier.clone()),
            "detected_at_ms": login_state.detected_at_ms.unwrap_or(l.at_ms),
            "auth_method": l.auth_method,
        })
    });
    let accounts: Vec<Value> = snap
        .accounts
        .iter()
        .map(|a| {
            let mut buckets = Map::new();
            for (name, b) in &a.buckets {
                buckets.insert(name.clone(), bucket_json(b));
            }
            let sessions: Vec<Value> = snap
                .sessions
                .iter()
                .filter(|s| s.email.as_deref().is_some_and(|e| same_email(e, &a.email)))
                .map(|s| {
                    json!({
                        "name": s.name,
                        "model": s.model,
                        "model_family": s.model_family.as_str(),
                        "source": s.source,
                        "stale_account": s.stale_account,
                    })
                })
                .collect();
            json!({
                "account_key": a.account_key,
                "email_masked": mask_email(&a.email),
                "plan_tier": a.plan_tier,
                "is_active_login": a.is_active_login && snap.active_login.is_some(),
                "observed_at_ms": a.observed_at_ms.unwrap_or(0),
                "buckets": Value::Object(buckets),
                "sessions": sessions,
            })
        })
        .collect();
    let pending = snap
        .stale_sessions()
        .filter(|s| s.slot_id.is_some())
        .count();
    let recent: Vec<Value> = failover
        .recent
        .iter()
        .rev()
        .take(10)
        .map(|e| json!({ "session": e.session, "from": e.from, "to": e.to, "at_ms": e.at_ms }))
        .collect();
    let is_logged_out = login_state.logged_out && snap.active_login.is_none();
    let logged_out_at_ms = if is_logged_out {
        login_state.logged_out_at_ms
    } else {
        None
    };
    let last_known_email_masked = if is_logged_out {
        login_state.last_email.as_deref().map(mask_email)
    } else {
        None
    };
    json!({
        "active_login": active_login,
        "logged_out": is_logged_out,
        "logged_out_at_ms": logged_out_at_ms,
        "last_known_email_masked": last_known_email_masked,
        "accounts": accounts,
        "migration": {
            "pending": pending,
            "queued": migration.queued.len(),
            "asked_at_ms": migration.asked_at_ms,
        },
        "recent_failovers": recent,
        "tap_installed": tap_installed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000_000;

    fn sample_payload(email: &str, conv: &str, model: &str) -> Vec<u8> {
        json!({
            "cwd": "/tmp/work/demo",
            "session_id": conv,
            "conversation_id": conv,
            "transcript_path": "/tmp/t.jsonl",
            "model": {"id": "x", "display_name": model, "effort": "high"},
            "workspace": {"current_dir": "/tmp/work/demo", "project_dir": "/tmp/work"},
            "version": "1.0.0",
            "context_window": {"used": 10},
            "exceeds_200k_tokens": false,
            "product": "antigravity",
            "quota": {
                "gemini-5h": {"remaining_fraction": 0.9, "reset_in_seconds": 3600},
                "gemini-weekly": {"remaining_fraction": 0.18, "reset_time": "2027-01-15T08:00:00Z"},
                "3p-5h": {"remaining_fraction": 1.0},
                "3p-weekly": {"remaining_fraction": 0.5, "disabled": false},
                "weird": "nope"
            },
            "agent_state": "idle",
            "plan_tier": "Google AI Ultra",
            "email": email,
            "terminal_width": 120
        })
        .to_string()
        .into_bytes()
    }

    #[test]
    fn normalizes_real_shaped_payload() {
        let rec = normalize_payload(
            &sample_payload("alice@example.com", "conv-1", "Gemini 4 Neon"),
            NOW,
        )
        .unwrap();
        assert_eq!(rec.email.as_deref(), Some("alice@example.com"));
        assert_eq!(rec.plan_tier.as_deref(), Some("Google AI Ultra"));
        assert_eq!(rec.model_display.as_deref(), Some("Gemini 4 Neon"));
        assert_eq!(rec.model_family, Family::Gemini);
        assert_eq!(rec.effort.as_deref(), Some("high"));
        assert_eq!(rec.conversation_id.as_deref(), Some("conv-1"));
        assert_eq!(rec.buckets.len(), 4);
        assert_eq!(rec.buckets["gemini_5h"].reset_at_ms, Some(NOW + 3_600_000));
        assert!(rec.buckets["gemini_weekly"].reset_at_ms.is_some());
        assert_eq!(rec.buckets["claude_5h"].remaining_fraction, 1.0);
        assert!(normalize_payload(b"not json", NOW).is_none());
        assert!(normalize_payload(b"[1,2]", NOW).is_none());
        // Bad email is dropped, not stored.
        let bad = normalize_payload(br#"{"email":"not an email"}"#, NOW).unwrap();
        assert!(bad.email.is_none());
    }

    #[test]
    fn classifies_buckets() {
        assert_eq!(bucket_name("gemini-5h"), "gemini_5h");
        assert_eq!(bucket_name("gemini-weekly"), "gemini_weekly");
        assert_eq!(bucket_name("3p-5h"), "claude_5h");
        assert_eq!(bucket_name("3p-weekly"), "claude_weekly");
        assert_eq!(bucket_name("claude-7d"), "claude_weekly");
        assert_eq!(bucket_name("partner-hourly"), "claude_5h");
        assert_eq!(bucket_name("Mystery Key"), "mystery_key");
        assert_eq!(model_family("Claude Opus 5.5"), Family::Claude);
        assert_eq!(model_family("Gemini 4 Carbon"), Family::Gemini);
        assert_eq!(model_family("Orchestrator"), Family::Other);
    }

    #[test]
    fn masks_emails() {
        assert_eq!(mask_email("olivia42@gmail.com"), "o*****42@gmail.com");
        assert_eq!(mask_email("bob@example.com"), "b***@example.com");
        assert_eq!(mask_email("nope"), "***");
        assert!(account_key("Alice@Example.com").starts_with("sha256-"));
        assert_eq!(
            account_key("Alice@Example.com"),
            account_key("alice@example.com")
        );
        assert_eq!(account_key("a@b.c").len(), 19);
    }

    #[test]
    fn parses_auth_lines_with_year_rollover() {
        let line = "I1218 12:47:17.822925     351 server_oauth.go:382] applyAuthResult: email=alice@example.com, authMethod=consumer, quotaProject=";
        let (email, method) = parse_auth_line(line).unwrap();
        assert_eq!(email, "alice@example.com");
        assert_eq!(method.as_deref(), Some("consumer"));
        // now = 2026-12-18T13:00:00Z (UTC offset 0).
        let now = time::macros_free_ms(2026, 12, 18, 13, 0, 0);
        let at = parse_glog_ms(line, now, 0).unwrap();
        assert_eq!(at, time::macros_free_ms(2026, 12, 18, 12, 47, 17) + 822);
        // Read in early January: the December line is last year's.
        let jan = time::macros_free_ms(2027, 1, 2, 9, 0, 0);
        let at = parse_glog_ms(line, jan, 0).unwrap();
        assert_eq!(at, time::macros_free_ms(2026, 12, 18, 12, 47, 17) + 822);
        // A positive offset shifts the instant back.
        let at8 = parse_glog_ms(line, now, 8 * 3600).unwrap();
        assert_eq!(at8, time::macros_free_ms(2026, 12, 18, 4, 47, 17) + 822);
        assert!(parse_auth_line("applyAuthResult: email=, authMethod=x").is_none());
        assert!(parse_glog_ms("hello", now, 0).is_none());
    }

    // Tiny helper namespace so tests read cleanly.
    mod time {
        pub fn macros_free_ms(y: i32, mo: u8, d: u8, h: u8, mi: u8, s: u8) -> i64 {
            let date = ::time::Date::from_calendar_date(y, ::time::Month::try_from(mo).unwrap(), d)
                .unwrap();
            let t = ::time::Time::from_hms(h, mi, s).unwrap();
            (::time::PrimitiveDateTime::new(date, t)
                .assume_utc()
                .unix_timestamp())
                * 1000
        }
    }

    #[test]
    fn parses_banner_durations_and_log_lines() {
        assert_eq!(
            parse_duration_secs("51h18m2s"),
            Some(51 * 3600 + 18 * 60 + 2)
        );
        assert_eq!(parse_duration_secs("2d3h"), Some(2 * 86400 + 3 * 3600));
        assert_eq!(parse_duration_secs("abc"), None);
        assert_eq!(
            parse_resets_in("⚠ Individual quota reached. Please upgrade your subscription to increase your limits. Resets in 51h18m2s."),
            Some(51 * 3600 + 18 * 60 + 2)
        );
        let e = "E1218 11:59:07.265268    12 x.go:1] transport error (ResourceExhausted, HTTP 429): Individual quota reached. Please upgrade. Resets in 51h24m23s.: RESOURCE_EXHAUSTED (code 429)";
        assert!(is_exhaustion_log_line(e));
        assert!(!is_exhaustion_log_line("I1218 11:59:07 ok"));
        let text = format!(
            "I1218 11:00:00.000000 1 server_oauth.go:382] applyAuthResult: email=bob@example.com, authMethod=consumer, quotaProject=\n{e}\n"
        );
        let now = time::macros_free_ms(2026, 12, 18, 13, 0, 0);
        let scan = scan_text(&text, "cli-1.log", now, 0);
        assert_eq!(scan.logins.len(), 1);
        assert_eq!(scan.exhaustion.len(), 1);
        assert_eq!(scan.exhaustion[0].email.as_deref(), Some("bob@example.com"));
        assert_eq!(
            scan.exhaustion[0].reset_at_ms,
            Some(scan.exhaustion[0].at_ms + (51 * 3600 + 24 * 60 + 23) * 1000)
        );
    }

    #[test]
    fn banner_only_counts_right_above_an_idle_prompt() {
        let screen = "\
some output
⚠ Individual quota reached. Please upgrade your subscription to increase your limits. Resets in 51h18m2s.
Error ID: abc123
────────────────────────────────────────
> 
────────────────────────────────────────
  7d 0% ↻2d3h
Gemini 4 Neon  High";
        let b = parse_quota_banner(screen).unwrap();
        assert_eq!(b.resets_in_secs, Some(51 * 3600 + 18 * 60 + 2));
        assert_eq!(parse_pane_model(screen).as_deref(), Some("Gemini 4 Neon"));
        let older = "\
⚠ Individual quota reached. Resets in 1h.
> do more
working fine now
────────────────────────────────────────
> 
────────────────────────────────────────
Claude Opus 5.5  Medium";
        assert!(parse_quota_banner(older).is_none());
        assert_eq!(parse_pane_model(older).as_deref(), Some("Claude Opus 5.5"));
    }

    #[test]
    fn installer_is_idempotent_and_restores() {
        let doc = json!({
            "colorScheme": "dark",
            "statusLine": {"type": "command", "command": "~/.gemini/antigravity-cli/statusline.sh", "enabled": true, "padding": 1},
            "voice": {"on": false}
        });
        let tap = tap_command("/home/u/.local/bin/cc-moss");
        let (once, prev) = install_statusline(&doc, &tap).unwrap();
        assert_eq!(
            prev.as_deref(),
            Some("~/.gemini/antigravity-cli/statusline.sh")
        );
        assert_eq!(statusline_command(&once).as_deref(), Some(tap.as_str()));
        assert_eq!(once["statusLine"]["padding"], 1);
        let keys: Vec<&String> = once.as_object().unwrap().keys().collect();
        assert_eq!(keys, ["colorScheme", "statusLine", "voice"]);
        let (twice, prev2) = install_statusline(&once, &tap).unwrap();
        assert_eq!(twice, once);
        assert!(
            prev2.is_none(),
            "an installed tap is never chained to itself"
        );
        let back = uninstall_statusline(&twice, prev.as_deref()).unwrap();
        assert_eq!(back, doc);
        // No previous command: statusLine goes away.
        let bare = json!({"a": 1});
        let (inst, none) = install_statusline(&bare, &tap).unwrap();
        assert!(none.is_none());
        assert_eq!(uninstall_statusline(&inst, None).unwrap(), bare);
        // A foreign statusline is left alone by uninstall.
        assert_eq!(uninstall_statusline(&doc, None).unwrap(), doc);
        assert!(install_statusline(&json!([1]), &tap).is_err());
    }

    fn rec(
        email: &str,
        conv: &str,
        model: &str,
        buckets: &[(&str, f64)],
        at: i64,
    ) -> TelemetryRecord {
        TelemetryRecord {
            schema: 1,
            observed_at_ms: at,
            email: Some(email.into()),
            plan_tier: Some("Google AI Ultra".into()),
            model_display: Some(model.into()),
            model_family: model_family(model),
            conversation_id: Some(conv.into()),
            cwd: Some(format!("/tmp/{conv}")),
            buckets: buckets
                .iter()
                .map(|(n, f)| {
                    (
                        (*n).to_string(),
                        Bucket {
                            remaining_fraction: *f,
                            reset_at_ms: Some(at + 86_400_000),
                            disabled: false,
                        },
                    )
                })
                .collect(),
            ..TelemetryRecord::default()
        }
    }

    fn managed(slot: &str, conv: &str, busy: bool, cron: u32, moss: bool) -> ManagedAgySession {
        ManagedAgySession {
            slot_id: slot.into(),
            name: format!("s-{slot}"),
            session_ids: vec![conv.into()],
            running: true,
            is_moss: moss,
            busy,
            cron,
            source: "tmux".into(),
            pane_model: None,
            fallback_email: None,
        }
    }

    fn login(email: &str) -> LoginObs {
        LoginObs {
            email: email.into(),
            auth_method: Some("consumer".into()),
            at_ms: NOW - 1000,
            log_file: "cli-x.log".into(),
        }
    }

    #[test]
    fn snapshot_marks_stale_accounts_and_terminal_sessions() {
        let old = "old@example.com";
        let new = "new@example.com";
        let tel = vec![
            rec(
                old,
                "c1",
                "Gemini 4 Neon",
                &[("gemini_weekly", 0.0), ("claude_5h", 0.9)],
                NOW - 5000,
            ),
            rec(
                new,
                "c2",
                "Gemini 4 Neon",
                &[("gemini_weekly", 1.0)],
                NOW - 4000,
            ),
            rec(old, "c9", "Gemini 4 Neon", &[], NOW - 3000),
        ];
        let snap = build_snapshot(
            &tel,
            Some(&login(new)),
            &[
                managed("A", "c1", false, 0, false),
                managed("B", "c2", false, 0, false),
            ],
            &ExhaustionStore::default(),
            NOW,
        );
        assert_eq!(snap.accounts.len(), 2);
        assert!(snap.account(new).unwrap().is_active_login);
        let a = snap.sessions.iter().find(|s| s.name == "s-A").unwrap();
        assert!(a.stale_account);
        let b = snap.sessions.iter().find(|s| s.name == "s-B").unwrap();
        assert!(!b.stale_account);
        let t = snap
            .sessions
            .iter()
            .find(|s| s.source == "terminal")
            .unwrap();
        assert_eq!(t.name, "c9");
        assert!(t.stale_account);
        assert!(snap.account(old).unwrap().family_exhausted(Family::Gemini));
    }

    #[test]
    fn failover_prefers_migration_then_claude_stopgap() {
        let old = "old@example.com";
        let new = "new@example.com";
        let tel = vec![
            rec(
                old,
                "c1",
                "Gemini 4 Neon",
                &[("gemini_weekly", 0.0), ("claude_5h", 0.9)],
                NOW - 5000,
            ),
            rec(
                old,
                "c3",
                "Gemini 4 Neon",
                &[("gemini_weekly", 0.0), ("claude_5h", 0.9)],
                NOW - 5000,
            ),
            rec(
                new,
                "c2",
                "Gemini 4 Neon",
                &[("gemini_weekly", 1.0)],
                NOW - 4000,
            ),
        ];
        let sessions = [
            managed("A", "c1", false, 0, false),
            managed("C", "c3", false, 2, false),
            managed("B", "c2", false, 0, false),
        ];
        let snap = build_snapshot(
            &tel,
            Some(&login(new)),
            &sessions,
            &ExhaustionStore::default(),
            NOW,
        );
        let banner: HashSet<String> = ["A".to_string()].into();
        let out = plan_failover(&PolicyInput {
            snapshot: &snap,
            failover: &FailoverStore::default(),
            auto_failover: true,
            auto_switch_back: true,
            banner_slots: &banner,
        });
        assert!(out.actions.contains(&AgyAction::Migrate {
            slot_id: "A".into(),
            name: "s-A".into(),
            nudge: true
        }));
        // Cron session cannot be restarted automatically: Claude stopgap.
        assert!(out.actions.iter().any(|a| matches!(a,
            AgyAction::SwitchModel { slot_id, to_model, kind: SwitchKind::Failover, claude_5h_remaining: Some(_), .. }
            if slot_id == "C" && to_model == MODEL_CLAUDE_FAILOVER)));
        assert!(!out
            .actions
            .iter()
            .any(|a| matches!(a, AgyAction::SwitchModel { slot_id, .. } if slot_id == "B")));

        // No newer login: Claude stopgap for A too; disabled → nothing.
        let snap2 = build_snapshot(
            &tel,
            Some(&login(old)),
            &sessions,
            &ExhaustionStore::default(),
            NOW,
        );
        let out2 = plan_failover(&PolicyInput {
            snapshot: &snap2,
            failover: &FailoverStore::default(),
            auto_failover: true,
            auto_switch_back: true,
            banner_slots: &HashSet::new(),
        });
        assert!(out2
            .actions
            .iter()
            .any(|a| matches!(a, AgyAction::SwitchModel { slot_id, .. } if slot_id == "A")));
        let off = plan_failover(&PolicyInput {
            snapshot: &snap2,
            failover: &FailoverStore::default(),
            auto_failover: false,
            auto_switch_back: true,
            banner_slots: &HashSet::new(),
        });
        assert!(off.actions.is_empty());
    }

    #[test]
    fn failover_busy_defers_and_both_exhausted_notes() {
        let e = "solo@example.com";
        let tel = vec![
            rec(
                e,
                "c1",
                "Gemini 4 Neon",
                &[("gemini_5h", 0.0), ("claude_5h", 0.0)],
                NOW - 5000,
            ),
            rec(
                e,
                "c2",
                "Claude Opus 5.5",
                &[("gemini_5h", 0.0), ("claude_5h", 0.0)],
                NOW - 5000,
            ),
        ];
        let snap = build_snapshot(
            &tel,
            Some(&login(e)),
            &[
                managed("A", "c1", true, 0, false),
                managed("B", "c2", false, 0, false),
            ],
            &ExhaustionStore::default(),
            NOW,
        );
        let out = plan_failover(&PolicyInput {
            snapshot: &snap,
            failover: &FailoverStore::default(),
            auto_failover: true,
            auto_switch_back: true,
            banner_slots: &HashSet::new(),
        });
        assert!(out.actions.is_empty());
        assert_eq!(out.deferred, vec!["A".to_string()]);
        assert_eq!(
            out.notes,
            vec![PolicyNote::BothExhausted {
                email: e.into(),
                slot_ids: vec!["A".into(), "B".into()]
            }]
        );
    }

    #[test]
    fn switches_back_after_reset() {
        let e = "solo@example.com";
        let tel = vec![rec(
            e,
            "c1",
            "Claude Opus 5.5",
            &[("gemini_weekly", 0.8), ("claude_5h", 0.6)],
            NOW - 5000,
        )];
        let snap = build_snapshot(
            &tel,
            Some(&login(e)),
            &[managed("A", "c1", false, 0, false)],
            &ExhaustionStore::default(),
            NOW,
        );
        let mut fo = FailoverStore::default();
        fo.slots.insert(
            "A".into(),
            FailoverRecord {
                name: "s-A".into(),
                original_model: "Gemini 4 Neon".into(),
                switched_to: MODEL_CLAUDE_FAILOVER.into(),
                at_ms: NOW - 86_400_000,
                email: Some(e.into()),
                original_reset_at_ms: Some(NOW - 1000),
            },
        );
        let out = plan_failover(&PolicyInput {
            snapshot: &snap,
            failover: &fo,
            auto_failover: true,
            auto_switch_back: true,
            banner_slots: &HashSet::new(),
        });
        assert!(
            matches!(&out.actions[..], [AgyAction::SwitchModel { to_model, kind: SwitchKind::SwitchBack, .. }] if to_model == "Gemini 4 Neon")
        );
        let off = plan_failover(&PolicyInput {
            snapshot: &snap,
            failover: &fo,
            auto_failover: true,
            auto_switch_back: false,
            banner_slots: &HashSet::new(),
        });
        assert!(off.actions.is_empty());
    }

    #[test]
    fn hits_mark_exhaustion_until_reset() {
        let e = "solo@example.com";
        let tel = vec![rec(
            e,
            "c1",
            "Gemini 4 Neon",
            &[("gemini_weekly", 0.5)],
            NOW - 120_000,
        )];
        let mut hits = ExhaustionStore::default();
        assert!(hits.record(
            ExhaustionHit {
                email: e.into(),
                family: Family::Gemini,
                at_ms: NOW - 1000,
                reset_at_ms: Some(NOW + 3_600_000),
                source: "banner".into(),
            },
            NOW
        ));
        let snap = build_snapshot(&tel, Some(&login(e)), &[], &hits, NOW);
        assert!(snap.account(e).unwrap().family_exhausted(Family::Gemini));
        let later = build_snapshot(&tel, Some(&login(e)), &[], &hits, NOW + 7_200_000);
        assert!(!later.account(e).unwrap().family_exhausted(Family::Gemini));
    }

    #[test]
    fn migration_plan_skips_cron_queues_busy_and_puts_moss_last() {
        let old = "old@example.com";
        let new = "new@example.com";
        let tel = vec![
            rec(old, "m", "Gemini 4 Neon", &[], NOW - 5000),
            rec(old, "a", "Gemini 4 Neon", &[], NOW - 5000),
            rec(old, "b", "Gemini 4 Neon", &[], NOW - 5000),
            rec(old, "c", "Gemini 4 Neon", &[], NOW - 5000),
        ];
        let sessions = [
            managed("M", "m", false, 0, true),
            managed("A", "a", false, 0, false),
            managed("B", "b", true, 0, false),
            managed("C", "c", false, 1, false),
        ];
        let snap = build_snapshot(
            &tel,
            Some(&login(new)),
            &sessions,
            &ExhaustionStore::default(),
            NOW,
        );
        let plan = plan_migration(&snap, false, &[]);
        let ids: Vec<&str> = plan.steps.iter().map(|s| s.slot_id.as_str()).collect();
        assert_eq!(ids, ["A", "M"]);
        assert_eq!(plan.queued[0].slot_id, "B");
        assert_eq!(plan.skipped[0].0.slot_id, "C");
        let with_cron = plan_migration(&snap, true, &[]);
        assert!(with_cron.steps.iter().any(|s| s.slot_id == "C"));
        assert_eq!(with_cron.steps.last().unwrap().slot_id, "M");
        let only = plan_migration(&snap, false, &["s-A".to_string()]);
        assert_eq!(only.steps.len(), 1);
    }

    #[test]
    fn alerts_low_and_new_login_once() {
        let old = "old@example.com";
        let new = "new@example.com";
        let tel = vec![
            rec(
                old,
                "a",
                "Gemini 4 Neon",
                &[("gemini_weekly", 0.0)],
                NOW - 5000,
            ),
            rec(
                new,
                "z",
                "Gemini 4 Neon",
                &[("gemini_weekly", 0.18)],
                NOW - 4000,
            ),
        ];
        let snap = build_snapshot(
            &tel,
            Some(&login(new)),
            &[managed("A", "a", false, 0, false)],
            &ExhaustionStore::default(),
            NOW,
        );
        let ls = LoginState {
            last_email: Some(old.into()),
            ..LoginState::default()
        };
        let (alerts, next) = plan_alerts(&snap, &ls, &MigrationStore::default());
        assert!(alerts.iter().any(
            |a| matches!(&a.kind, AlertKind::Low { bucket, .. } if bucket == "gemini_weekly")
        ));
        assert!(alerts.iter().any(|a| matches!(
            &a.kind,
            AlertKind::NewLogin {
                stale: 1,
                stale_exhausted: 1,
                ..
            }
        )));
        assert_eq!(next.last_email.as_deref(), Some(new));
        assert_eq!(next.previous_email.as_deref(), Some(old));
        let asked = MigrationStore {
            asked_for_email: Some(new.into()),
            ..MigrationStore::default()
        };
        let (again, _) = plan_alerts(&snap, &next, &asked);
        assert!(!again
            .iter()
            .any(|a| matches!(a.kind, AlertKind::NewLogin { .. })));
        let mut st = AlertState::default();
        assert!(st.first_time("k", NOW));
        assert!(!st.first_time("k", NOW + 1));
    }

    #[test]
    fn api_json_never_carries_full_emails() {
        let tel = vec![rec(
            "olivia42@gmail.com",
            "a",
            "Gemini 4 Neon",
            &[("gemini_weekly", 0.5)],
            NOW - 5000,
        )];
        let snap = build_snapshot(
            &tel,
            Some(&login("olivia42@gmail.com")),
            &[managed("A", "a", false, 0, false)],
            &ExhaustionStore::default(),
            NOW,
        );
        let v = accounts_api_json(
            &snap,
            &LoginState::default(),
            &MigrationStore::default(),
            &FailoverStore::default(),
            true,
        );
        let text = v.to_string();
        assert!(!text.contains("olivia42@gmail.com"));
        assert_eq!(v["active_login"]["email_masked"], "o*****42@gmail.com");
        assert_eq!(
            v["accounts"][0]["buckets"]["gemini_weekly"]["exhausted"],
            false
        );
        assert!(v["accounts"][0]["buckets"].get("claude_5h").is_none());
        assert_eq!(v["accounts"][0]["sessions"][0]["name"], "s-A");
        assert_eq!(v["tap_installed"], true);
    }

    #[test]
    fn telemetry_round_trip_and_dedup() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path();
        let r = normalize_payload(
            &sample_payload("alice@example.com", "conv-1", "Gemini 4 Neon"),
            NOW,
        )
        .unwrap();
        let stem = telemetry_stem(&r, 42);
        assert_eq!(stem, "conv-1");
        assert!(write_telemetry(state, &stem, &r).unwrap());
        let mut r2 = r.clone();
        r2.observed_at_ms += 1000;
        assert!(
            !write_telemetry(state, &stem, &r2).unwrap(),
            "same reading within 30s is skipped"
        );
        let all = read_telemetry(state, NOW + 2000, TELEMETRY_MAX_AGE_MS);
        assert_eq!(all.len(), 1);
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(telemetry_dir(state).join("conv-1.json"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
        let mut anon = r.clone();
        anon.conversation_id = None;
        assert!(telemetry_stem(&anon, 7).starts_with("cwd-"));
    }

    #[test]
    fn parse_pane_model_handles_powerline_statusline() {
        let screen = "─────────────────────────────────────\n \u{e26d} Gemini 4 Neon \u{e0b0} \u{f09d1} High \u{e0b0} main \u{e0b0}\n";
        assert_eq!(parse_pane_model(screen).as_deref(), Some("Gemini 4 Neon"));
        let claude = " \u{e26d} Claude Opus 5.5 \u{e0b0} Medium \u{e0b0}\n";
        assert_eq!(parse_pane_model(claude).as_deref(), Some("Claude Opus 5.5"));
    }

    #[test]
    fn process_start_matches_cli_log_and_marks_stale_without_telemetry() {
        let dir = tempfile::tempdir().unwrap();
        let log_dir = dir.path().join("log");
        std::fs::create_dir_all(&log_dir).unwrap();
        let offset = local_offset_secs();
        let started_ms = parse_ps_lstart_ms("Fri Dec 18 12:53:48 2026", offset).unwrap();
        let log_ms = parse_cli_log_start_ms("cli-20261218_125349.log", offset).unwrap();
        assert_eq!(log_ms - started_ms, 1000);
        std::fs::write(
            log_dir.join("cli-20261218_125349.log"),
            "I1218 12:53:49.100000 100 server_oauth.go:382] applyAuthResult: email=old@example.com, authMethod=consumer\n",
        )
        .unwrap();
        assert_eq!(
            email_for_process_start(dir.path(), started_ms).as_deref(),
            Some("old@example.com")
        );
        let mut m = managed("A", "conv-a", false, 0, false);
        m.fallback_email = Some("old@example.com".into());
        let mut hits = ExhaustionStore::default();
        hits.record(
            ExhaustionHit {
                email: "old@example.com".into(),
                family: Family::Gemini,
                at_ms: NOW - 10_000,
                reset_at_ms: Some(NOW + 3_600_000),
                source: "log".into(),
            },
            NOW,
        );
        let snap = build_snapshot(&[], Some(&login("new@example.com")), &[m], &hits, NOW);
        assert_eq!(snap.accounts.len(), 2);
        assert!(snap
            .account("old@example.com")
            .unwrap()
            .family_exhausted(Family::Gemini));
        assert_eq!(snap.stale_sessions().count(), 1);
        let plan = plan_migration(&snap, false, &[]);
        assert_eq!(plan.steps.len(), 1);
    }

    #[test]
    fn parses_agy_login_status_variants() {
        assert_eq!(
            parse_agy_login_status("Signed in as alice@example.com (Google AI Ultra)\n").as_deref(),
            Some("alice@example.com")
        );
        assert_eq!(
            parse_agy_login_status("\x1b[32mSigned in as bob@example.com\x1b[0m\n").as_deref(),
            Some("bob@example.com")
        );
        assert_eq!(parse_agy_login_status("Not signed in\n"), None);
        assert_eq!(parse_agy_login_status("Signed in as invalid-email\n"), None);
    }

    #[test]
    fn parses_agy_usage_tsv_and_tty_output() {
        let now = time::macros_free_ms(2026, 12, 18, 8, 0, 0);
        let tsv = "\
Gemini Models\tWeekly Limit Remaining\t0%\t2026-12-20T06:23:31Z
Gemini Models\tFive Hour Limit Remaining\tdisabled
Claude and GPT models\tFive Hour Limit Remaining\t100%\t2026-12-18T11:00:00Z
Claude and GPT models\tWeekly Limit Remaining\t50%\t2026-12-25T03:58:00Z
";
        let b = parse_agy_usage_output(tsv, now, 9 * 3600);
        assert_eq!(b.len(), 4);
        assert_eq!(b["gemini_weekly"].remaining_fraction, 0.0);
        assert!(!b["gemini_weekly"].disabled);
        assert_eq!(
            b["gemini_weekly"].reset_at_ms,
            Some(time::macros_free_ms(2026, 12, 20, 6, 23, 31))
        );
        assert!(b["gemini_weekly"].exhausted_at(now));

        assert!(b["gemini_5h"].disabled);
        assert_eq!(b["gemini_5h"].remaining_fraction, 0.0);
        assert_eq!(b["gemini_5h"].reset_at_ms, None);
        assert!(
            !b["gemini_5h"].exhausted_at(now),
            "disabled bucket must never mark itself exhausted"
        );

        assert_eq!(b["claude_5h"].remaining_fraction, 1.0);
        assert_eq!(b["claude_weekly"].remaining_fraction, 0.5);

        let tty = "\
\x1b[1mModel                  Limit                      Remaining  Resets\x1b[0m
Gemini Models          Five Hour Limit Remaining  97%        2026-12-18 18:06 JST
Gemini Models          Weekly Limit Remaining     0%         2026-12-20 15:23 JST
Claude and GPT models  Weekly Limit Remaining     50%        2026-12-25 12:58 JST
Claude and GPT models  Five Hour Limit Remaining  disabled
";
        let b2 = parse_agy_usage_output(tty, now, 9 * 3600);
        assert_eq!(b2.len(), 4);
        assert!((b2["gemini_5h"].remaining_fraction - 0.97).abs() < 1e-6);
        assert_eq!(
            b2["gemini_5h"].reset_at_ms,
            Some(time::macros_free_ms(2026, 12, 18, 9, 6, 0))
        );
        assert_eq!(b2["gemini_weekly"].remaining_fraction, 0.0);
        assert_eq!(
            b2["gemini_weekly"].reset_at_ms,
            Some(time::macros_free_ms(2026, 12, 20, 6, 23, 0))
        );
        assert!((b2["claude_weekly"].remaining_fraction - 0.50).abs() < 1e-6);
        assert_eq!(
            b2["claude_weekly"].reset_at_ms,
            Some(time::macros_free_ms(2026, 12, 25, 3, 58, 0))
        );
        assert!(b2["claude_5h"].disabled);
    }

    #[test]
    fn disabled_bucket_does_not_false_trigger_exhaustion_or_poison_min_remaining() {
        let e = "alice@example.com";
        let mut r = rec(
            e,
            "c1",
            "Gemini 4 Neon",
            &[("gemini_weekly", 0.5)],
            NOW - 5000,
        );
        r.buckets.insert(
            "gemini_5h".into(),
            Bucket {
                remaining_fraction: 0.0,
                reset_at_ms: None,
                disabled: true,
            },
        );
        let snap = build_snapshot(&[r], Some(&login(e)), &[], &ExhaustionStore::default(), NOW);
        let acct = snap.active_account().unwrap();
        assert!(!acct.family_exhausted(Family::Gemini));
        assert!(acct.family_available(Family::Gemini, false));
        assert_eq!(acct.min_remaining(Family::Gemini), Some(0.5));
    }

    #[test]
    fn parse_quota_banner_detects_agy_160_modal() {
        let modal = "\
┌──────────────────────────────────────────────┐
│ Quota limit reached                          │
│ You have used your quota. Resets in 3h15m.   │
│                                              │
│ > Switch model                               │
│   Add AI credits                             │
│   Wait until quota resets                    │
└──────────────────────────────────────────────┘
";
        let b = parse_quota_banner(modal).expect("detect agy 1.6.0 quota modal");
        assert_eq!(b.resets_in_secs, Some(3 * 3600 + 15 * 60));

        let modal_no_eta = "\
Quota limit reached
> Add AI credits
  Wait until quota resets
";
        let b2 = parse_quota_banner(modal_no_eta).expect("detect modal without resets_in");
        assert_eq!(b2.resets_in_secs, None);

        // Busy screen should not trigger.
        let busy = format!("{modal}\n✻ Thinking… (esc to cancel)\n");
        assert!(parse_quota_banner(&busy).is_none());
    }

    #[test]
    fn build_snapshot_guards_real_bucket_from_placeholder_within_10m() {
        let e = "alice@example.com";
        let real = rec(
            e,
            "c1",
            "Gemini 4 Neon",
            &[("gemini_weekly", 0.0), ("claude_weekly", 0.0)],
            NOW - 120_000,
        );
        let mut placeholder = TelemetryRecord {
            schema: 1,
            observed_at_ms: NOW - 10_000,
            email: Some(e.into()),
            model_display: Some("Gemini 4 Neon".into()),
            model_family: Family::Gemini,
            conversation_id: Some("c2".into()),
            ..TelemetryRecord::default()
        };
        placeholder.buckets.insert(
            "gemini_weekly".into(),
            Bucket {
                remaining_fraction: 1.0,
                reset_at_ms: None,
                disabled: false,
            },
        );
        placeholder.buckets.insert(
            "claude_weekly".into(),
            Bucket {
                remaining_fraction: 1.0,
                reset_at_ms: None,
                disabled: false,
            },
        );
        let snap = build_snapshot(
            &[real.clone(), placeholder.clone()],
            Some(&login(e)),
            &[],
            &ExhaustionStore::default(),
            NOW,
        );
        let acct = snap.active_account().unwrap();
        assert!(
            acct.family_exhausted(Family::Gemini),
            "placeholder within 10m must not overwrite real exhausted reading"
        );
        assert!(acct.family_exhausted(Family::Claude));
        assert_eq!(acct.buckets["gemini_weekly"].remaining_fraction, 0.0);

        // Once the real reading is older than 10m (600_000ms), a new reading replaces it.
        let mut old_real = real;
        old_real.observed_at_ms = NOW - 700_000;
        let snap_after = build_snapshot(
            &[old_real, placeholder],
            Some(&login(e)),
            &[],
            &ExhaustionStore::default(),
            NOW,
        );
        let acct_after = snap_after.active_account().unwrap();
        assert_eq!(acct_after.buckets["gemini_weekly"].remaining_fraction, 1.0);
        assert!(!acct_after.family_exhausted(Family::Gemini));
    }

    #[test]
    fn hibernation_state_machine_enter_stay_wake_and_mask_email() {
        let e = "olivia42@example.com";
        let mut exhausted_rec = rec(
            e,
            "c1",
            "Gemini 4 Neon",
            &[("gemini_weekly", 0.0), ("claude_weekly", 0.0)],
            NOW - 5000,
        );
        exhausted_rec
            .buckets
            .get_mut("gemini_weekly")
            .unwrap()
            .reset_at_ms = Some(NOW + 7_200_000);
        exhausted_rec
            .buckets
            .get_mut("claude_weekly")
            .unwrap()
            .reset_at_ms = Some(NOW + 3_600_000);
        exhausted_rec.buckets.insert(
            "gemini_5h".into(),
            Bucket {
                remaining_fraction: 0.0,
                reset_at_ms: None,
                disabled: true,
            },
        );

        let snap_ex = build_snapshot(
            &[exhausted_rec],
            Some(&login(e)),
            &[],
            &ExhaustionStore::default(),
            NOW,
        );
        let prev = QuotaHibernationState::default();
        let (st1, tr1) = evaluate_hibernation(&snap_ex, &prev, 2, NOW);
        assert_eq!(tr1, Some(HibernateTransition::Entered));
        assert!(st1.active);
        assert_eq!(st1.since_ms, NOW);
        assert_eq!(st1.reason.as_deref(), Some("all_families_exhausted"));
        assert_eq!(st1.gemini_reset_at_ms, Some(NOW + 7_200_000));
        assert_eq!(st1.claude_reset_at_ms, Some(NOW + 3_600_000));
        assert_eq!(st1.earliest_reset_at_ms, Some(NOW + 3_600_000));
        assert_eq!(st1.paused_sessions, 2);

        // API JSON must mask email and never contain raw email.
        let api = hibernation_api_json(&st1);
        assert!(!api.to_string().contains(e));
        assert_eq!(api["email_masked"], "o*****42@example.com");
        assert_eq!(api["active"], true);
        assert_eq!(api["paused_sessions"], 2);

        // Staying active preserves since_ms and emits no transition.
        let (st2, tr2) = evaluate_hibernation(&snap_ex, &st1, 3, NOW + 60_000);
        assert_eq!(tr2, None);
        assert!(st2.active);
        assert_eq!(st2.since_ms, NOW);
        assert_eq!(st2.updated_at_ms, NOW + 60_000);
        assert_eq!(st2.paused_sessions, 3);

        // Quota recovers -> WokeUp transition.
        let recovered = rec(
            e,
            "c1",
            "Gemini 4 Neon",
            &[("gemini_weekly", 0.0), ("claude_weekly", 0.5)],
            NOW + 120_000,
        );
        let snap_ok = build_snapshot(
            &[recovered],
            Some(&login(e)),
            &[],
            &ExhaustionStore::default(),
            NOW + 120_000,
        );
        let (st3, tr3) = evaluate_hibernation(&snap_ok, &st2, 0, NOW + 120_000);
        assert_eq!(tr3, Some(HibernateTransition::WokeUp));
        assert!(!st3.active);
        assert_eq!(st3.last_woke_at_ms, Some(NOW + 120_000));

        // Persistence round-trip with is_quota_hibernating.
        let dir = tempfile::tempdir().unwrap();
        assert!(!is_quota_hibernating(dir.path(), NOW));
        save_json(&hibernate_path(dir.path()), &st1).unwrap();
        assert!(is_quota_hibernating(dir.path(), NOW));
        save_json(&hibernate_path(dir.path()), &st3).unwrap();
        assert!(!is_quota_hibernating(dir.path(), NOW + 120_000));
    }

    #[test]
    fn evaluate_logout_transition_fires_once_and_ignores_never_logged_in() {
        // Never logged in -> no transition even when creds are absent.
        let empty = LoginState::default();
        assert_eq!(evaluate_logout_transition(&empty, false, NOW), None);
        assert_eq!(evaluate_logout_transition(&empty, true, NOW), None);

        // Signed-in state with creds present -> no transition.
        let signed_in = LoginState {
            last_email: Some("alice@example.com".into()),
            detected_at_ms: Some(NOW - 60_000),
            auth_method: Some("consumer".into()),
            previous_email: None,
            logged_out: false,
            logged_out_at_ms: None,
        };
        assert_eq!(evaluate_logout_transition(&signed_in, true, NOW), None);

        // Creds disappear -> fires once and marks logged_out.
        let out = evaluate_logout_transition(&signed_in, false, NOW)
            .expect("should transition to logged_out");
        assert!(out.logged_out);
        assert_eq!(out.logged_out_at_ms, Some(NOW));
        assert_eq!(out.last_email.as_deref(), Some("alice@example.com"));
        assert_eq!(out.previous_email.as_deref(), Some("alice@example.com"));
        assert_eq!(out.detected_at_ms, Some(NOW - 60_000));
        assert_eq!(out.auth_method.as_deref(), Some("consumer"));

        // Idempotent: already logged out -> None.
        assert_eq!(evaluate_logout_transition(&out, false, NOW + 60_000), None);
        assert_eq!(evaluate_logout_transition(&out, true, NOW + 60_000), None);

        // Backward-compatible deserialization of legacy login-state.json.
        let legacy: LoginState =
            serde_json::from_str(r#"{"last_email":"alice@example.com","detected_at_ms":123}"#)
                .unwrap();
        assert!(!legacy.logged_out);
        assert_eq!(legacy.logged_out_at_ms, None);
    }

    #[test]
    fn accounts_api_json_reports_logged_out_and_clears_active_flags() {
        let email = "alice@example.com";
        let tel = vec![rec(
            email,
            "c1",
            "Gemini 4 Neon",
            &[("gemini_weekly", 0.5)],
            NOW - 5_000,
        )];
        let snap = build_snapshot(
            &tel,
            None,
            &[managed("A", "c1", false, 0, false)],
            &ExhaustionStore::default(),
            NOW,
        );
        let ls = LoginState {
            last_email: Some(email.into()),
            detected_at_ms: Some(NOW - 60_000),
            auth_method: Some("consumer".into()),
            previous_email: Some(email.into()),
            logged_out: true,
            logged_out_at_ms: Some(NOW - 1_000),
        };
        let v = accounts_api_json(
            &snap,
            &ls,
            &MigrationStore::default(),
            &FailoverStore::default(),
            true,
        );
        let raw = v.to_string();
        assert!(!raw.contains(email), "raw email leaked: {raw}");
        assert!(v["active_login"].is_null());
        assert_eq!(v["logged_out"], true);
        assert_eq!(v["logged_out_at_ms"], NOW - 1_000);
        assert_eq!(v["last_known_email_masked"], mask_email(email));
        let accounts = v["accounts"].as_array().unwrap();
        assert_eq!(accounts.len(), 1);
        assert!(
            accounts.iter().all(|a| a["is_active_login"] == false),
            "no account may be marked active when active_login is None"
        );

        // Once re-logged in (`active_login` is Some), logged_out fields clear immediately.
        let snap_back = build_snapshot(
            &tel,
            Some(&login(email)),
            &[managed("A", "c1", false, 0, false)],
            &ExhaustionStore::default(),
            NOW,
        );
        let v_back = accounts_api_json(
            &snap_back,
            &ls,
            &MigrationStore::default(),
            &FailoverStore::default(),
            true,
        );
        assert_eq!(v_back["logged_out"], false);
        assert!(v_back["logged_out_at_ms"].is_null());
        assert!(v_back["last_known_email_masked"].is_null());
        assert_eq!(v_back["active_login"]["email_masked"], mask_email(email));

        // plan_alerts clears logged_out on same-account re-login as well.
        let (_, next_ls) = plan_alerts(&snap_back, &ls, &MigrationStore::default());
        assert!(!next_ls.logged_out);
        assert_eq!(next_ls.logged_out_at_ms, None);
        assert_eq!(next_ls.last_email.as_deref(), Some(email));
    }

    #[test]
    fn terminal_filter_excludes_closed_managed_and_released_presence_locks() {
        let dir = tempfile::tempdir().unwrap();
        let presence = dir.path().join("presence");
        std::fs::create_dir_all(&presence).unwrap();

        let live_lock = presence.join("conv-live-term.lock");
        let dead_lock = presence.join("conv-dead-term.lock");
        std::fs::write(&live_lock, "").unwrap();
        std::fs::write(&dead_lock, "").unwrap();

        // Hold an exclusive flock on `conv-live-term.lock` to mimic a live `agy` process.
        #[cfg(unix)]
        let _live_guard = {
            use std::os::unix::io::AsRawFd;
            let f = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(&live_lock)
                .unwrap();
            let rc = unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
            assert_eq!(rc, 0, "expected to acquire exclusive lock on fixture");
            f
        };

        assert!(is_agy_conversation_alive(dir.path(), "conv-live-term"));
        #[cfg(unix)]
        assert!(!is_agy_conversation_alive(dir.path(), "conv-dead-term"));
        assert!(is_agy_conversation_alive(dir.path(), "conv-no-lock-file"));
        assert!(!is_agy_conversation_alive(dir.path(), "../escape"));

        let tel = vec![
            rec(
                "old@example.com",
                "conv-old-moss",
                "Gemini 4 Neon",
                &[("gemini_5h", 0.8)],
                NOW - 60_000,
            ),
            rec(
                "old@example.com",
                "conv-dead-term",
                "Gemini 4 Neon",
                &[("gemini_5h", 0.8)],
                NOW - 120_000,
            ),
            rec(
                "old@example.com",
                "conv-live-term",
                "Gemini 4 Neon",
                &[("gemini_5h", 0.8)],
                NOW - 180_000,
            ),
            rec(
                "new@example.com",
                "conv-new-moss",
                "Gemini 4 Neon",
                &[("gemini_5h", 0.99)],
                NOW - 10_000,
            ),
        ];
        let mut inactive = HashSet::new();
        inactive.insert("conv-old-moss".to_string());
        let snap = build_snapshot_with_terminal_filter(
            &tel,
            Some(&login("new@example.com")),
            &[managed("moss", "conv-new-moss", true, 0, false)],
            &ExhaustionStore::default(),
            NOW,
            &inactive,
            |cid| is_agy_conversation_alive(dir.path(), cid),
        );
        let stale_names: Vec<&str> = snap.stale_sessions().map(|s| s.name.as_str()).collect();
        // Only the live terminal session remains stale; dead Moss & released lock are filtered.
        assert_eq!(
            stale_names.len(),
            1,
            "unexpected stale sessions: {stale_names:?}"
        );
        assert!(snap
            .sessions
            .iter()
            .all(|s| s.email.as_deref() != Some("old@example.com") || s.source == "terminal"));
    }

    #[test]
    fn log_scan_tracks_explicit_logout_and_recovers_on_newer_login() {
        let text_out = "\
I1220 23:54:59.000000 100 server_oauth.go:382] applyAuthResult: email=alice@example.com, authMethod=consumer, quotaProject=\n\
I1220 23:55:04.726630 100 auth_manager.go:574] Logging out current user\n\
I1220 23:55:04.726756 100 server_oauth.go:274] Logging out current user\n";
        let f1 = scan_text(text_out, "cli-1.log", NOW, 0);
        let scan1 = LogScan {
            logins: f1.logins,
            exhaustion: f1.exhaustion,
            last_logout_at_ms: f1.last_logout_at_ms,
            last_auth_completed_at_ms: f1.last_auth_completed_at_ms,
        };
        assert!(scan1.is_logged_out());
        assert_eq!(scan1.current_login(), None);
        assert_eq!(
            scan1.newest_login_raw().map(|l| l.email),
            Some("alice@example.com".to_string())
        );

        let text_relogin = format!(
            "{text_out}\
I1220 23:58:10.000000 100 server_oauth.go:382] applyAuthResult: email=bob@example.com, authMethod=consumer, quotaProject=\n"
        );
        let f2 = scan_text(&text_relogin, "cli-2.log", NOW, 0);
        let scan2 = LogScan {
            logins: f2.logins,
            exhaustion: f2.exhaustion,
            last_logout_at_ms: f2.last_logout_at_ms,
            last_auth_completed_at_ms: f2.last_auth_completed_at_ms,
        };
        assert!(!scan2.is_logged_out());
        assert_eq!(
            scan2.current_login().map(|l| l.email),
            Some("bob@example.com".to_string())
        );

        // Unified OAuth sign-in clears `is_logged_out()` without resurrecting
        // the pre-logout `applyAuthResult:` email (autopilot probes to identify
        // the new account).
        let text_unified = format!(
            "{text_out}\
I1220 23:58:25.000000 200 unified_oauth.go:328] unifiedOAuth: authenticated successfully (initial scopeSet=business)\n\
I1220 23:58:25.100000 200 auth.go:412] ChainedAuth: unified auth completed via unified\n"
        );
        let f_uni = scan_text(&text_unified, "cli-uni.log", NOW, 0);
        let scan_uni = LogScan {
            logins: f_uni.logins,
            exhaustion: f_uni.exhaustion,
            last_logout_at_ms: f_uni.last_logout_at_ms,
            last_auth_completed_at_ms: f_uni.last_auth_completed_at_ms,
        };
        assert!(!scan_uni.is_logged_out());
        assert_eq!(scan_uni.current_login(), None);
        assert!(scan_uni.last_auth_completed_at_ms.is_some());

        // Echoed user prompts in input_loop.go mentioning any auth phrase must
        // NEVER trigger a logout, auth completion, or spoof a login.
        let text_echo = "\
I1220 23:54:59.000000 100 server_oauth.go:382] applyAuthResult: email=alice@example.com, authMethod=consumer, quotaProject=\n\
I1220 23:59:01.000000 100 input_loop.go:151] HandleUserInput called with text: \"fixed Logging out current user parsing\"\n\
I1220 23:59:02.000000 100 input_loop.go:151] HandleUserInput called with text: \"applyAuthResult: email=spoof@example.com, authMethod=consumer\"\n\
I1220 23:59:03.000000 100 input_loop.go:151] HandleUserInput called with text: \"unifiedOAuth: authenticated successfully\"\n";
        let f3 = scan_text(text_echo, "cli-3.log", NOW, 0);
        assert_eq!(f3.last_logout_at_ms, None);
        assert_eq!(f3.last_auth_completed_at_ms, None);
        assert_eq!(f3.logins.len(), 1);
        assert_eq!(f3.logins[0].email, "alice@example.com");
    }
}
