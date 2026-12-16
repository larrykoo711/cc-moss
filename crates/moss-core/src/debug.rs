//! Structured Flight Recorder and opt-in Debug Mode subsystem.
//!
//! Follows macOS filesystem conventions (`~/Library/Logs/cc-moss/`) and
//! privacy-first diagnostics:
//! - Always-on anomaly capture (`warn` / `error`) stays active under a low 5 MiB cap even when debug mode is off.
//! - Opt-in debug mode (`[debug] enabled = true` or `CC_MOSS_DEBUG=...`) records decision traces (`info` / `debug`) with optional TTL expiry and module filtering.
//! - Every recorded string passes through [`crate::moss::inspect::redact`], and snippet fields are stripped by default unless `include_snippets = true`.

use std::collections::{BTreeMap, HashMap};
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use time::{Date, Month, OffsetDateTime};

use crate::config::{Config, DebugConfig};
use crate::fs_atomic::{ensure_private_dir, write_atomic_private};
use crate::moss::inspect::{redact, REDACTED};
use crate::naming::sanitize;
use crate::slot::{now_ms, rfc3339};
use crate::store_dir;

/// Subdirectory under [`log_dir`] holding daily rolling JSONL event files.
pub const FLIGHT_RECORDER_SUBDIR: &str = "flight-recorder";
/// Subdirectory under [`log_dir`] holding exported diagnostic bundles.
pub const BUNDLES_SUBDIR: &str = "bundles";
/// Subdirectory under [`log_dir`] holding generated Markdown/JSON reports.
pub const REPORTS_SUBDIR: &str = "reports";

/// Total byte cap for always-on anomaly capture when debug mode is disabled (5 MiB).
pub const ALWAYS_ON_MAX_BYTES: u64 = 5 * 1024 * 1024;
/// Maximum character length for regular redacted strings inside `DebugEvent`.
pub const MAX_FIELD_CHARS: usize = 512;
/// Maximum character length for snippet fields when `include_snippets = true`.
pub const MAX_SNIPPET_CHARS: usize = 240;

/// Schema version for [`DebugStatus`].
pub const DEBUG_STATUS_SCHEMA: u32 = 1;
/// Schema version for [`DebugReport`].
pub const DEBUG_REPORT_SCHEMA: u32 = 1;

const CONFIG_CACHE_TTL_MS: i64 = 5_000;
const PRUNE_INTERVAL_MS: i64 = 60_000;
const PRUNE_EVERY_N_WRITES: u64 = 64;
const MS_PER_DAY: i64 = 86_400_000;
const TOP_ANOMALIES_LIMIT: usize = 15;
const RECENT_ERRORS_LIMIT: usize = 10;

const SNIPPET_KEYS: &[&str] = &["snippet", "text_snippet", "body_snippet", "preview"];

const SECRET_OBJECT_KEYS: &[&str] = &[
    "authorization",
    "signing_secret",
    "client_secret",
    "private_key",
    "access_key",
    "auth_token",
    "api_key",
    "api-key",
    "apikey",
    "password",
    "passwd",
    "secret",
    "token",
];

// ------------------------------------------------------------------ paths

fn non_empty_env(key: &str) -> Option<String> {
    std::env::var(key).ok().filter(|v| !v.trim().is_empty())
}

fn default_state_dir_without_override() -> PathBuf {
    if let Some(dir) = non_empty_env("XDG_STATE_HOME") {
        return PathBuf::from(dir).join("cc-moss");
    }
    let home = non_empty_env("HOME").unwrap_or_else(|| ".".into());
    PathBuf::from(home).join(".local/state/cc-moss")
}

/// Resolve the cc-moss diagnostics log root directory:
/// 1. `$CC_MOSS_LOG_DIR` if set and non-empty
/// 2. `$CC_MOSS_STATE_DIR/logs` if `$CC_MOSS_STATE_DIR` is set and non-empty (keeps test suites hermetic)
/// 3. On macOS: `$HOME/Library/Logs/cc-moss` (when `$HOME` is set), else `<state_dir>/logs`
/// 4. On Linux/other: `<state_dir>/logs`
pub fn log_dir() -> PathBuf {
    if let Some(dir) = non_empty_env("CC_MOSS_LOG_DIR") {
        return PathBuf::from(dir);
    }
    if let Some(state) = non_empty_env("CC_MOSS_STATE_DIR") {
        return PathBuf::from(state).join("logs");
    }
    if cfg!(target_os = "macos") {
        if let Some(home) = non_empty_env("HOME") {
            return PathBuf::from(home).join("Library/Logs/cc-moss");
        }
    }
    store_dir::state_dir().join("logs")
}

/// Resolve the diagnostics log root for an explicit `state_dir`.
///
/// If `$CC_MOSS_LOG_DIR` is set, it wins; else on macOS when `state_dir` matches the
/// default user state directory (and `$CC_MOSS_STATE_DIR` is unset), returns
/// `$HOME/Library/Logs/cc-moss`; otherwise returns `state_dir.join("logs")`.
pub fn log_dir_for_state(state_dir: &Path) -> PathBuf {
    if let Some(dir) = non_empty_env("CC_MOSS_LOG_DIR") {
        return PathBuf::from(dir);
    }
    if cfg!(target_os = "macos")
        && non_empty_env("CC_MOSS_STATE_DIR").is_none()
        && state_dir == default_state_dir_without_override()
    {
        if let Some(home) = non_empty_env("HOME") {
            return PathBuf::from(home).join("Library/Logs/cc-moss");
        }
    }
    state_dir.join("logs")
}

pub fn flight_recorder_dir(log_root: &Path) -> PathBuf {
    log_root.join(FLIGHT_RECORDER_SUBDIR)
}

pub fn bundles_dir(log_root: &Path) -> PathBuf {
    log_root.join(BUNDLES_SUBDIR)
}

pub fn reports_dir(log_root: &Path) -> PathBuf {
    log_root.join(REPORTS_SUBDIR)
}

/// Create `dir` (and parents) with owner-only `0o700` permissions, refusing symlinks.
pub fn ensure_log_dir(dir: &Path) -> std::io::Result<()> {
    ensure_private_dir(dir)
}

// ------------------------------------------------------------------ types

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DebugLevel {
    Debug,
    Info,
    Warn,
    Error,
}

impl DebugLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Debug => "debug",
            Self::Info => "info",
            Self::Warn => "warn",
            Self::Error => "error",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "debug" => Some(Self::Debug),
            "info" => Some(Self::Info),
            "warn" | "warning" => Some(Self::Warn),
            "error" | "err" => Some(Self::Error),
            _ => None,
        }
    }
}

impl std::fmt::Display for DebugLevel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One structured line in `flight-recorder/events-YYYYMMDD.jsonl`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DebugEvent {
    pub ts: String,
    pub ts_ms: i64,
    pub host: String,
    pub version: String,
    pub level: DebugLevel,
    pub component: String,
    pub event: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trace_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slot_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decision: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<serde_json::Value>,
}

impl DebugEvent {
    pub fn builder(
        level: DebugLevel,
        component: impl Into<String>,
        event: impl Into<String>,
    ) -> DebugEventBuilder {
        DebugEventBuilder::new(level, component, event)
    }
}

/// Ergonomic builder for [`DebugEvent`].
#[derive(Debug, Clone)]
pub struct DebugEventBuilder {
    ts_ms: Option<i64>,
    host: Option<String>,
    version: Option<String>,
    level: DebugLevel,
    component: String,
    event: String,
    trace_id: Option<String>,
    slot_id: Option<String>,
    decision: Option<String>,
    reason: Option<String>,
    duration_ms: Option<u64>,
    data: Option<serde_json::Value>,
}

impl DebugEventBuilder {
    pub fn new(level: DebugLevel, component: impl Into<String>, event: impl Into<String>) -> Self {
        Self {
            ts_ms: None,
            host: None,
            version: None,
            level,
            component: component.into(),
            event: event.into(),
            trace_id: None,
            slot_id: None,
            decision: None,
            reason: None,
            duration_ms: None,
            data: None,
        }
    }

    pub fn ts_ms(mut self, ts_ms: i64) -> Self {
        self.ts_ms = Some(ts_ms);
        self
    }

    pub fn host(mut self, host: impl Into<String>) -> Self {
        self.host = Some(host.into());
        self
    }

    pub fn version(mut self, version: impl Into<String>) -> Self {
        self.version = Some(version.into());
        self
    }

    pub fn trace_id(mut self, trace_id: impl Into<String>) -> Self {
        self.trace_id = non_empty_string(trace_id.into());
        self
    }

    pub fn opt_trace_id(mut self, trace_id: Option<String>) -> Self {
        self.trace_id = trace_id.and_then(non_empty_string);
        self
    }

    pub fn slot_id(mut self, slot_id: impl Into<String>) -> Self {
        self.slot_id = non_empty_string(slot_id.into());
        self
    }

    pub fn opt_slot_id(mut self, slot_id: Option<String>) -> Self {
        self.slot_id = slot_id.and_then(non_empty_string);
        self
    }

    pub fn decision(mut self, decision: impl Into<String>) -> Self {
        self.decision = non_empty_string(decision.into());
        self
    }

    pub fn opt_decision(mut self, decision: Option<String>) -> Self {
        self.decision = decision.and_then(non_empty_string);
        self
    }

    pub fn reason(mut self, reason: impl Into<String>) -> Self {
        self.reason = non_empty_string(reason.into());
        self
    }

    pub fn opt_reason(mut self, reason: Option<String>) -> Self {
        self.reason = reason.and_then(non_empty_string);
        self
    }

    pub fn duration_ms(mut self, duration_ms: u64) -> Self {
        self.duration_ms = Some(duration_ms);
        self
    }

    pub fn opt_duration_ms(mut self, duration_ms: Option<u64>) -> Self {
        self.duration_ms = duration_ms;
        self
    }

    pub fn data(mut self, data: serde_json::Value) -> Self {
        self.data = Some(data);
        self
    }

    pub fn opt_data(mut self, data: Option<serde_json::Value>) -> Self {
        self.data = data;
        self
    }

    pub fn build(self) -> DebugEvent {
        let ts_ms = self.ts_ms.unwrap_or_else(now_ms);
        let host = self
            .host
            .and_then(non_empty_string)
            .unwrap_or_else(short_host_label);
        let version = self
            .version
            .and_then(non_empty_string)
            .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string());
        DebugEvent {
            ts: rfc3339(ts_ms),
            ts_ms,
            host,
            version,
            level: self.level,
            component: normalize_component(&self.component),
            event: normalize_event_name(&self.event),
            trace_id: self.trace_id,
            slot_id: self.slot_id,
            decision: self.decision,
            reason: self.reason,
            duration_ms: self.duration_ms,
            data: self.data,
        }
    }

    /// Build and record the event through [`emit`].
    pub fn emit(self) -> bool {
        emit(self.build())
    }
}

/// Parsed value of the `CC_MOSS_DEBUG` environment variable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EnvDebugOverride {
    /// Explicitly disabled (`0`, `false`, `off`, `no`). Always-on `warn`/`error` still stays active.
    Off,
    /// Enabled for all components (`1`, `true`, `on`, `yes`, `all`, `*`).
    All,
    /// Enabled for the specified lowercase component list (e.g. `slack,courier`).
    Modules(Vec<String>),
}

impl EnvDebugOverride {
    pub fn is_enabled(&self) -> bool {
        !matches!(self, Self::Off)
    }

    pub fn allows_component(&self, component: &str) -> bool {
        match self {
            Self::Off => false,
            Self::All => true,
            Self::Modules(mods) => {
                let target = component.trim();
                mods.iter().any(|m| m.eq_ignore_ascii_case(target))
            }
        }
    }

    pub fn label(&self) -> String {
        match self {
            Self::Off => "off".to_string(),
            Self::All => "all".to_string(),
            Self::Modules(mods) => mods.join(","),
        }
    }
}

/// Generate a sortable ULID correlation/trace identifier.
pub fn new_trace_id() -> String {
    ulid::Ulid::generate().to_string()
}

/// Parse `CC_MOSS_DEBUG` from the current process environment.
pub fn parse_env_override() -> Option<EnvDebugOverride> {
    let raw = std::env::var("CC_MOSS_DEBUG").ok()?;
    parse_env_override_str(&raw)
}

/// Pure parser for a `CC_MOSS_DEBUG` value.
pub fn parse_env_override_str(raw: &str) -> Option<EnvDebugOverride> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    match trimmed.to_ascii_lowercase().as_str() {
        "0" | "false" | "off" | "no" => return Some(EnvDebugOverride::Off),
        "1" | "true" | "on" | "yes" | "all" | "*" => return Some(EnvDebugOverride::All),
        _ => {}
    }
    let mut mods = Vec::new();
    for part in trimmed.split(|c: char| c == ',' || c == ';' || c.is_whitespace()) {
        let clean = part.trim().to_ascii_lowercase();
        if clean.is_empty() {
            continue;
        }
        if clean == "*" || clean == "all" {
            return Some(EnvDebugOverride::All);
        }
        if !mods.contains(&clean) {
            mods.push(clean);
        }
    }
    if mods.is_empty() {
        None
    } else {
        Some(EnvDebugOverride::Modules(mods))
    }
}

/// Fast, sanitized short host label without spawning external subprocesses.
pub fn short_host_label() -> String {
    if let Some(prefix) = non_empty_env("CC_MOSS_HOST_PREFIX") {
        return sanitize(&prefix).to_ascii_lowercase();
    }
    static CACHED_HOST: OnceLock<String> = OnceLock::new();
    CACHED_HOST
        .get_or_init(|| {
            let mut buf = [0u8; 256];
            // SAFETY: `buf` is valid writable storage of `buf.len()` bytes for `gethostname`.
            let rc =
                unsafe { libc::gethostname(buf.as_mut_ptr().cast::<libc::c_char>(), buf.len()) };
            if rc != 0 {
                return "unknown".to_string();
            }
            let nul = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
            let raw = String::from_utf8_lossy(&buf[..nul]);
            let short = raw.trim().split('.').next().unwrap_or_default().trim();
            if short.is_empty() {
                "unknown".to_string()
            } else {
                sanitize(short).to_ascii_lowercase()
            }
        })
        .clone()
}

// ------------------------------------------------------------------ redaction

/// Recursively redact every string leaf inside `val`, truncate overly long strings
/// (`<= 512` chars, or `<= 240` chars for snippet keys), mask values under secret key names,
/// and remove snippet keys (`snippet`, `text_snippet`, `body_snippet`, `preview`) when
/// `include_snippets` is `false`.
pub fn sanitize_json_value(val: &mut serde_json::Value, include_snippets: bool) {
    sanitize_json_inner(val, include_snippets, false);
}

fn sanitize_json_inner(
    val: &mut serde_json::Value,
    include_snippets: bool,
    is_snippet_field: bool,
) {
    match val {
        serde_json::Value::String(s) => {
            let max_len = if is_snippet_field {
                MAX_SNIPPET_CHARS
            } else {
                MAX_FIELD_CHARS
            };
            let cleaned = redact(s);
            *s = truncate_chars(&cleaned, max_len);
        }
        serde_json::Value::Array(items) => {
            for item in items {
                sanitize_json_inner(item, include_snippets, is_snippet_field);
            }
        }
        serde_json::Value::Object(map) => {
            if !include_snippets {
                map.retain(|k, _| !is_snippet_key(k));
            }
            for (k, v) in map.iter_mut() {
                if is_secret_object_key(k) {
                    if let serde_json::Value::String(s) = v {
                        if !s.trim().is_empty() {
                            *s = REDACTED.to_string();
                        }
                        continue;
                    }
                }
                let child_is_snippet = is_snippet_field || is_snippet_key(k);
                sanitize_json_inner(v, include_snippets, child_is_snippet);
            }
        }
        _ => {}
    }
}

fn is_snippet_key(key: &str) -> bool {
    let lower = key.trim().to_ascii_lowercase();
    SNIPPET_KEYS.contains(&lower.as_str())
}

fn is_secret_object_key(key: &str) -> bool {
    let lower = key.trim().to_ascii_lowercase();
    SECRET_OBJECT_KEYS.contains(&lower.as_str())
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let count = text.chars().count();
    if count <= max_chars {
        return text.to_string();
    }
    if max_chars == 1 {
        return "…".to_string();
    }
    let mut out: String = text.chars().take(max_chars - 1).collect();
    out.push('…');
    out
}

fn non_empty_string(raw: String) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn normalize_component(raw: &str) -> String {
    let clean = raw.trim().to_ascii_lowercase();
    if clean.is_empty() {
        "unknown".to_string()
    } else {
        clean
    }
}

fn normalize_event_name(raw: &str) -> String {
    let clean = raw.trim();
    if clean.is_empty() {
        "unknown".to_string()
    } else {
        clean.to_string()
    }
}

fn sanitize_event(mut event: DebugEvent, include_snippets: bool) -> DebugEvent {
    if event.ts.trim().is_empty() {
        event.ts = rfc3339(event.ts_ms);
    }
    event.host = truncate_chars(&redact(event.host.trim()), 64);
    if event.host.is_empty() {
        event.host = "unknown".to_string();
    }
    event.version = truncate_chars(event.version.trim(), 64);
    event.component = truncate_chars(&normalize_component(&event.component), 64);
    event.event = truncate_chars(&normalize_event_name(&event.event), 128);
    event.trace_id = event
        .trace_id
        .and_then(non_empty_string)
        .map(|s| truncate_chars(&redact(&s), 128));
    event.slot_id = event
        .slot_id
        .and_then(non_empty_string)
        .map(|s| truncate_chars(&redact(&s), 128));
    event.decision = event
        .decision
        .and_then(non_empty_string)
        .map(|s| truncate_chars(&s.to_ascii_lowercase(), 64));
    event.reason = event
        .reason
        .and_then(non_empty_string)
        .map(|s| truncate_chars(&redact(&s), MAX_FIELD_CHARS));
    if let Some(ref mut data) = event.data {
        sanitize_json_value(data, include_snippets);
    }
    event
}

// ------------------------------------------------------------------ config cache & emit

struct CachedDebugConfig {
    loaded_at_ms: i64,
    config: DebugConfig,
}

static CONFIG_CACHE: Mutex<Option<CachedDebugConfig>> = Mutex::new(None);
static LAST_PRUNE_MS: AtomicI64 = AtomicI64::new(0);
static WRITE_COUNT: AtomicU64 = AtomicU64::new(0);

/// Force the process-wide 5-second config cache to reload on the next [`emit`] / [`should_record`].
pub fn invalidate_config_cache() {
    let mut guard = CONFIG_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    *guard = None;
}

fn load_cached_debug_config(now_ms: i64) -> DebugConfig {
    let mut guard = CONFIG_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(ref cached) = *guard {
        if now_ms >= cached.loaded_at_ms
            && now_ms.saturating_sub(cached.loaded_at_ms) < CONFIG_CACHE_TTL_MS
        {
            return cached.config.clone();
        }
    }
    let config = Config::load().map(|c| c.debug).unwrap_or_default();
    *guard = Some(CachedDebugConfig {
        loaded_at_ms: now_ms,
        config: config.clone(),
    });
    config
}

fn is_debug_enabled_effective(
    cfg: &DebugConfig,
    env_override: Option<&EnvDebugOverride>,
    now_ms: i64,
) -> bool {
    match env_override {
        Some(EnvDebugOverride::Off) => false,
        Some(EnvDebugOverride::All | EnvDebugOverride::Modules(_)) => true,
        None => cfg.is_effectively_enabled(now_ms),
    }
}

fn should_record_with(
    cfg: &DebugConfig,
    env_override: Option<&EnvDebugOverride>,
    level: DebugLevel,
    component: &str,
    now_ms: i64,
) -> bool {
    // Always-on anomaly capture stays active regardless of debug toggle or module allowlist.
    if level >= DebugLevel::Warn {
        return true;
    }
    match env_override {
        Some(EnvDebugOverride::Off) => false,
        Some(EnvDebugOverride::All) => true,
        Some(EnvDebugOverride::Modules(_)) => {
            env_override.is_some_and(|ov| ov.allows_component(component))
        }
        None => cfg.is_effectively_enabled(now_ms) && cfg.allows_component(component),
    }
}

/// Fast hot-path check so callers can skip expensive payload serialization when an event will be dropped.
pub fn should_record(level: DebugLevel, component: &str) -> bool {
    if level >= DebugLevel::Warn {
        return true;
    }
    if let Some(ov) = parse_env_override() {
        return ov.allows_component(component);
    }
    let now = now_ms();
    let cfg = load_cached_debug_config(now);
    cfg.is_effectively_enabled(now) && cfg.allows_component(component)
}

fn should_prune_now(now_ms: i64) -> bool {
    let count = WRITE_COUNT.fetch_add(1, Ordering::Relaxed);
    let last = LAST_PRUNE_MS.load(Ordering::Relaxed);
    if last == 0
        || count.is_multiple_of(PRUNE_EVERY_N_WRITES)
        || now_ms.saturating_sub(last) >= PRUNE_INTERVAL_MS
    {
        LAST_PRUNE_MS.store(now_ms, Ordering::Relaxed);
        true
    } else {
        false
    }
}

/// Process-wide fast emitter using the 5-second cached [`DebugConfig`] and [`log_dir`].
///
/// Never panics and swallows I/O errors cleanly.
pub fn emit(event: DebugEvent) -> bool {
    // Keep `cargo test` runs from writing synthetic test events into the real
    // user `~/Library/Logs/cc-moss` unless a test explicitly scopes its state/log dir.
    if std::env::var_os("CARGO_MANIFEST_DIR").is_some()
        && std::env::var_os("CC_MOSS_LOG_DIR").is_none()
        && std::env::var_os("CC_MOSS_STATE_DIR").is_none()
    {
        return false;
    }
    let now = now_ms();
    let env_override = parse_env_override();
    if event.level < DebugLevel::Warn {
        match env_override.as_ref() {
            Some(EnvDebugOverride::Off) => return false,
            Some(ov) if !ov.allows_component(&event.component) => return false,
            Some(_) => {}
            None => {
                let cfg = load_cached_debug_config(now);
                if !(cfg.is_effectively_enabled(now) && cfg.allows_component(&event.component)) {
                    return false;
                }
                let root = log_dir();
                return record_event_inner(&root, &cfg, None, event, now, should_prune_now(now));
            }
        }
    }
    let cfg = load_cached_debug_config(now);
    let root = log_dir();
    record_event_inner(
        &root,
        &cfg,
        env_override.as_ref(),
        event,
        now,
        should_prune_now(now),
    )
}

/// Low-level deterministic recorder for tests and direct callers (ignores process-level `CC_MOSS_DEBUG`).
pub fn record_event(log_root: &Path, cfg: &DebugConfig, event: DebugEvent) -> bool {
    let now = event.ts_ms;
    record_event_inner(log_root, cfg, None, event, now, true)
}

/// Low-level deterministic recorder with an explicit [`EnvDebugOverride`].
pub fn record_event_with_override(
    log_root: &Path,
    cfg: &DebugConfig,
    env_override: Option<&EnvDebugOverride>,
    event: DebugEvent,
) -> bool {
    let now = event.ts_ms;
    record_event_inner(log_root, cfg, env_override, event, now, true)
}

fn record_event_inner(
    log_root: &Path,
    cfg: &DebugConfig,
    env_override: Option<&EnvDebugOverride>,
    event: DebugEvent,
    now_ms: i64,
    run_prune: bool,
) -> bool {
    if !should_record_with(cfg, env_override, event.level, &event.component, now_ms) {
        return false;
    }
    let sanitized = sanitize_event(event, cfg.include_snippets);
    let Ok(mut line) = serde_json::to_string(&sanitized) else {
        return false;
    };
    line.push('\n');

    let fr_dir = flight_recorder_dir(log_root);
    if ensure_log_dir(&fr_dir).is_err() {
        return false;
    }

    let path = fr_dir.join(day_file_name(sanitized.ts_ms));
    let written = (|| -> std::io::Result<()> {
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(&path)?;
        file.write_all(line.as_bytes())?;
        store_dir::make_private(&path, 0o600);
        Ok(())
    })();

    if written.is_err() {
        return false;
    }

    if run_prune {
        let debug_on = is_debug_enabled_effective(cfg, env_override, now_ms);
        let _ = prune_flight_recorder(log_root, cfg, debug_on, now_ms);
    }
    true
}

// ------------------------------------------------------------------ daily files & retention

fn utc_date_from_ms(ts_ms: i64) -> Date {
    let dt = OffsetDateTime::from_unix_timestamp_nanos(i128::from(ts_ms) * 1_000_000)
        .unwrap_or(OffsetDateTime::UNIX_EPOCH);
    dt.date()
}

/// Daily rolling JSONL file name in UTC: `events-YYYYMMDD.jsonl`.
pub fn day_file_name(ts_ms: i64) -> String {
    let d = utc_date_from_ms(ts_ms);
    format!(
        "events-{:04}{:02}{:02}.jsonl",
        d.year(),
        u8::from(d.month()),
        d.day()
    )
}

fn parse_day_file_date(name: &str) -> Option<Date> {
    let stem = name.strip_prefix("events-")?.strip_suffix(".jsonl")?;
    if stem.len() != 8 || !stem.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let year: i32 = stem[0..4].parse().ok()?;
    let month_num: u8 = stem[4..6].parse().ok()?;
    let day: u8 = stem[6..8].parse().ok()?;
    let month = Month::try_from(month_num).ok()?;
    Date::from_calendar_date(year, month, day).ok()
}

#[derive(Debug, Clone)]
struct DayFileEntry {
    date: Date,
    path: PathBuf,
    bytes: u64,
}

fn list_day_files(fr_dir: &Path) -> Result<Vec<DayFileEntry>> {
    let entries = match fs::read_dir(fr_dir) {
        Ok(it) => it,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => {
            return Err(e).with_context(|| format!("read flight-recorder dir {}", fr_dir.display()))
        }
    };
    let mut files = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };
        let Some(date) = parse_day_file_date(name_str) else {
            continue;
        };
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if !meta.file_type().is_file() {
            continue;
        }
        files.push(DayFileEntry {
            date,
            path,
            bytes: meta.len(),
        });
    }
    files.sort_by_key(|f| f.date);
    Ok(files)
}

/// Result of log cleanup / retention pruning.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CleanResult {
    pub removed_files: usize,
    pub freed_bytes: u64,
}

/// Enforce retention (`max_days` and byte cap: `ALWAYS_ON_MAX_BYTES` when debug is off,
/// `cfg.clamped_max_bytes()` when debug is on) on `flight-recorder/events-*.jsonl`.
pub fn prune_flight_recorder(
    log_root: &Path,
    cfg: &DebugConfig,
    debug_enabled: bool,
    now_ms: i64,
) -> Result<CleanResult> {
    let max_days = cfg.clamped_max_days();
    let max_bytes = if debug_enabled {
        cfg.clamped_max_bytes()
    } else {
        ALWAYS_ON_MAX_BYTES
    };
    prune_flight_recorder_limits(log_root, max_days, max_bytes, now_ms)
}

fn prune_flight_recorder_limits(
    log_root: &Path,
    max_days: u32,
    max_bytes: u64,
    now_ms: i64,
) -> Result<CleanResult> {
    let fr_dir = flight_recorder_dir(log_root);
    let mut files = list_day_files(&fr_dir)?;
    if files.is_empty() {
        return Ok(CleanResult::default());
    }

    let today = utc_date_from_ms(now_ms);
    let mut result = CleanResult::default();

    // 1. Remove files older than `max_days`.
    let mut kept = Vec::with_capacity(files.len());
    for entry in files.drain(..) {
        let age_days = (today - entry.date).whole_days();
        if age_days >= i64::from(max_days) {
            if fs::remove_file(&entry.path).is_ok() {
                result.removed_files += 1;
                result.freed_bytes = result.freed_bytes.saturating_add(entry.bytes);
            }
        } else {
            kept.push(entry);
        }
    }

    // 2. Enforce total byte cap by removing oldest files first.
    let mut total_bytes: u64 = kept.iter().map(|f| f.bytes).sum();
    let mut idx = 0usize;
    while total_bytes > max_bytes && idx + 1 < kept.len() {
        let entry = &kept[idx];
        if fs::remove_file(&entry.path).is_ok() {
            result.removed_files += 1;
            result.freed_bytes = result.freed_bytes.saturating_add(entry.bytes);
            total_bytes = total_bytes.saturating_sub(entry.bytes);
        }
        idx += 1;
    }

    // 3. If the single remaining newest file still exceeds `max_bytes`, trim its oldest lines.
    if total_bytes > max_bytes {
        if let Some(newest) = kept.last() {
            if let Ok(freed) = trim_jsonl_to_cap(&newest.path, max_bytes) {
                result.freed_bytes = result.freed_bytes.saturating_add(freed);
            }
        }
    }

    Ok(result)
}

fn trim_jsonl_to_cap(path: &Path, max_bytes: u64) -> Result<u64> {
    let raw = fs::read(path)?;
    let original_len = raw.len() as u64;
    if original_len <= max_bytes {
        return Ok(0);
    }
    let target = usize::try_from((max_bytes * 3 / 4).max(1)).unwrap_or(usize::MAX);
    let keep_budget = usize::try_from(max_bytes).unwrap_or(usize::MAX).min(target);
    let start_search = raw.len().saturating_sub(keep_budget);
    // Align to the next newline boundary so we never leave a half-written JSON line.
    let cut = if start_search == 0 {
        0
    } else if let Some(rel) = raw[start_search..].iter().position(|&b| b == b'\n') {
        start_search + rel + 1
    } else {
        raw.len()
    };
    let tail = &raw[cut..];
    write_atomic_private(path, tail)?;
    Ok(original_len.saturating_sub(tail.len() as u64))
}

// ------------------------------------------------------------------ duration & TTL parsing

/// Parse a human duration string (`"60s"`, `"30m"`, `"1h"`, `"24h"`, `"7d"`, `"2w"`) into seconds.
pub fn parse_duration_secs(raw: &str) -> Result<u64> {
    let s = raw.trim().to_ascii_lowercase();
    if s.is_empty() {
        bail!("duration cannot be empty; expected e.g. 30m, 1h, 24h, 7d");
    }
    let (num_str, mult): (&str, u64) = if let Some(n) = s.strip_suffix('s') {
        (n, 1)
    } else if let Some(n) = s.strip_suffix('m') {
        (n, 60)
    } else if let Some(n) = s.strip_suffix('h') {
        (n, 3_600)
    } else if let Some(n) = s.strip_suffix('d') {
        (n, 86_400)
    } else if let Some(n) = s.strip_suffix('w') {
        (n, 604_800)
    } else {
        bail!("invalid duration `{raw}`; expected unit suffix s, m, h, d, or w (e.g. 30m, 1h, 7d)");
    };
    let count: u64 = num_str.trim().parse().with_context(|| {
        format!("invalid duration `{raw}`; expected positive integer before unit")
    })?;
    if count == 0 {
        bail!("duration `{raw}` must be greater than zero");
    }
    count
        .checked_mul(mult)
        .with_context(|| format!("duration `{raw}` overflows supported range"))
}

/// Parse an optional debug TTL (`"never"`/`"off"`/`"none"`/`"0"` -> `Ok(None)`, otherwise [`parse_duration_secs`]).
pub fn parse_ttl_secs(raw: &str) -> Result<Option<u64>> {
    let s = raw.trim().to_ascii_lowercase();
    if matches!(s.as_str(), "never" | "off" | "none" | "0") {
        return Ok(None);
    }
    parse_duration_secs(raw).map(Some)
}

// ------------------------------------------------------------------ query

/// Filter parameters for [`read_events`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EventFilter {
    pub since_ms: Option<i64>,
    pub component: Option<String>,
    pub min_level: Option<DebugLevel>,
    pub trace_id: Option<String>,
    pub slot_id: Option<String>,
    pub limit: Option<usize>,
}

/// Read flight-recorder events in chronological order matching `filter`.
///
/// Missing directories return an empty list; malformed JSONL lines are skipped gracefully.
pub fn read_events(log_root: &Path, filter: &EventFilter) -> Result<Vec<DebugEvent>> {
    let fr_dir = flight_recorder_dir(log_root);
    let files = list_day_files(&fr_dir)?;
    if files.is_empty() {
        return Ok(Vec::new());
    }

    let since_date = filter.since_ms.map(utc_date_from_ms);
    let comp_needle = filter
        .component
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase);
    let trace_needle = filter
        .trace_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let slot_needle = filter
        .slot_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let mut matched = Vec::new();
    for entry in files {
        if let Some(min_date) = since_date {
            if entry.date < min_date {
                continue;
            }
        }
        let Ok(file) = fs::File::open(&entry.path) else {
            continue;
        };
        let reader = BufReader::new(file);
        for line in reader.lines() {
            let Ok(raw) = line else {
                continue;
            };
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            let Ok(ev) = serde_json::from_str::<DebugEvent>(trimmed) else {
                continue;
            };
            if let Some(since) = filter.since_ms {
                if ev.ts_ms < since {
                    continue;
                }
            }
            if let Some(min_level) = filter.min_level {
                if ev.level < min_level {
                    continue;
                }
            }
            if let Some(ref comp) = comp_needle {
                if !ev.component.eq_ignore_ascii_case(comp) {
                    continue;
                }
            }
            if let Some(tid) = trace_needle {
                if ev.trace_id.as_deref() != Some(tid) {
                    continue;
                }
            }
            if let Some(sid) = slot_needle {
                if ev.slot_id.as_deref() != Some(sid) {
                    continue;
                }
            }
            matched.push(ev);
        }
    }

    matched.sort_by_key(|e| e.ts_ms);
    if let Some(limit) = filter.limit {
        if matched.len() > limit {
            matched.drain(..matched.len() - limit);
        }
    }
    Ok(matched)
}

// ------------------------------------------------------------------ status

/// Snapshot returned by [`compute_status`] (`schema = 1`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DebugStatus {
    pub schema: u32,
    pub enabled: bool,
    pub config_enabled: bool,
    pub env_override: Option<String>,
    pub expires_at_ms: i64,
    pub remaining_secs: Option<u64>,
    pub include_snippets: bool,
    pub modules: Vec<String>,
    pub max_days: u32,
    pub max_bytes: u64,
    pub log_dir: String,
    pub flight_recorder_dir: String,
    pub bundles_dir: String,
    pub file_count: usize,
    pub total_bytes: u64,
    pub events_24h: usize,
    pub errors_24h: usize,
    pub warnings_24h: usize,
    pub last_error_at: Option<String>,
    pub last_error_summary: Option<String>,
}

/// Compute the live status of Debug Mode and the Flight Recorder at `now_ms`.
pub fn compute_status(log_root: &Path, cfg: &DebugConfig, now_ms: i64) -> DebugStatus {
    let env_override = parse_env_override();
    compute_status_with_override(log_root, cfg, env_override.as_ref(), now_ms)
}

/// Deterministic version of [`compute_status`] with an explicit [`EnvDebugOverride`].
pub fn compute_status_with_override(
    log_root: &Path,
    cfg: &DebugConfig,
    env_override: Option<&EnvDebugOverride>,
    now_ms: i64,
) -> DebugStatus {
    let config_enabled = cfg.is_effectively_enabled(now_ms);
    let enabled = is_debug_enabled_effective(cfg, env_override, now_ms);
    let modules = match env_override {
        Some(EnvDebugOverride::Modules(m)) => m.clone(),
        Some(EnvDebugOverride::All) => Vec::new(),
        _ => cfg.modules.clone(),
    };

    let fr_dir = flight_recorder_dir(log_root);
    let b_dir = bundles_dir(log_root);
    let files = list_day_files(&fr_dir).unwrap_or_default();
    let file_count = files.len();
    let total_bytes: u64 = files.iter().map(|f| f.bytes).sum();

    let since_24h = now_ms.saturating_sub(MS_PER_DAY);
    let recent = read_events(
        log_root,
        &EventFilter {
            since_ms: Some(since_24h),
            ..Default::default()
        },
    )
    .unwrap_or_default();

    let events_24h = recent.len();
    let mut errors_24h = 0usize;
    let mut warnings_24h = 0usize;
    let mut last_error: Option<&DebugEvent> = None;
    for ev in &recent {
        match ev.level {
            DebugLevel::Error => {
                errors_24h += 1;
                last_error = Some(ev);
            }
            DebugLevel::Warn => warnings_24h += 1,
            DebugLevel::Debug | DebugLevel::Info => {}
        }
    }

    let last_error_at = last_error.map(|e| e.ts.clone());
    let last_error_summary = last_error.map(|e| match e.reason.as_deref() {
        Some(reason) if !reason.is_empty() => format!("[{}] {}: {reason}", e.component, e.event),
        _ => format!("[{}] {}", e.component, e.event),
    });

    DebugStatus {
        schema: DEBUG_STATUS_SCHEMA,
        enabled,
        config_enabled,
        env_override: env_override.map(EnvDebugOverride::label),
        expires_at_ms: cfg.expires_at_ms,
        remaining_secs: cfg.remaining_secs(now_ms),
        include_snippets: cfg.include_snippets,
        modules,
        max_days: cfg.clamped_max_days(),
        max_bytes: cfg.clamped_max_bytes(),
        log_dir: log_root.display().to_string(),
        flight_recorder_dir: fr_dir.display().to_string(),
        bundles_dir: b_dir.display().to_string(),
        file_count,
        total_bytes,
        events_24h,
        errors_24h,
        warnings_24h,
        last_error_at,
        last_error_summary,
    }
}

// ------------------------------------------------------------------ report

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComponentSummary {
    pub total: usize,
    pub errors: usize,
    pub warnings: usize,
    pub skips_or_defers: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnomalyGroup {
    pub component: String,
    pub event: String,
    pub reason: String,
    pub level: DebugLevel,
    pub count: usize,
    pub last_seen: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sample_trace_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sample_slot_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LatencySummary {
    pub component: String,
    pub event: String,
    pub count: usize,
    pub p50_ms: u64,
    pub p95_ms: u64,
    pub max_ms: u64,
}

/// Aggregated diagnostic report (`schema = 1`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DebugReport {
    pub schema: u32,
    pub generated_at: String,
    pub host: String,
    pub version: String,
    pub os_info: String,
    pub window_secs: u64,
    pub debug_enabled: bool,
    pub total_events: usize,
    pub by_level: BTreeMap<String, usize>,
    pub by_component: BTreeMap<String, ComponentSummary>,
    pub top_anomalies: Vec<AnomalyGroup>,
    pub latencies: Vec<LatencySummary>,
    pub decision_counts: BTreeMap<String, usize>,
    pub recent_errors: Vec<DebugEvent>,
    pub doctor_ok: Option<bool>,
    pub doctor_issues: Vec<String>,
}

/// Build an aggregated [`DebugReport`] over the last `since_secs` seconds.
#[allow(clippy::too_many_arguments)]
pub fn build_report(
    log_root: &Path,
    cfg: &DebugConfig,
    since_secs: u64,
    now_ms: i64,
    version: &str,
    os_info: &str,
    doctor_ok: Option<bool>,
    doctor_issues: Vec<String>,
) -> Result<DebugReport> {
    let window_ms = i64::try_from(since_secs.saturating_mul(1000)).unwrap_or(i64::MAX);
    let since_ms = now_ms.saturating_sub(window_ms);
    let events = read_events(
        log_root,
        &EventFilter {
            since_ms: Some(since_ms),
            ..Default::default()
        },
    )?;

    let mut by_level: BTreeMap<String, usize> = BTreeMap::new();
    let mut by_component: BTreeMap<String, ComponentSummary> = BTreeMap::new();
    let mut decision_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut anomaly_map: HashMap<(String, String, String), AnomalyGroup> = HashMap::new();
    let mut latency_map: BTreeMap<(String, String), Vec<u64>> = BTreeMap::new();
    let mut warn_or_err: Vec<DebugEvent> = Vec::new();

    for ev in &events {
        *by_level.entry(ev.level.as_str().to_string()).or_insert(0) += 1;

        let comp_entry = by_component.entry(ev.component.clone()).or_default();
        comp_entry.total += 1;
        match ev.level {
            DebugLevel::Error => comp_entry.errors += 1,
            DebugLevel::Warn => comp_entry.warnings += 1,
            DebugLevel::Debug | DebugLevel::Info => {}
        }

        let decision_norm = ev
            .decision
            .as_deref()
            .map(|d| d.trim().to_ascii_lowercase())
            .filter(|d| !d.is_empty());

        if let Some(ref dec) = decision_norm {
            *decision_counts.entry(dec.clone()).or_insert(0) += 1;
            if matches!(dec.as_str(), "skip" | "defer") {
                comp_entry.skips_or_defers += 1;
            }
        }

        if let Some(ms) = ev.duration_ms {
            latency_map
                .entry((ev.component.clone(), ev.event.clone()))
                .or_default()
                .push(ms);
        }

        let is_anomaly_decision = decision_norm
            .as_deref()
            .is_some_and(|d| matches!(d, "deny" | "fail" | "escalate" | "defer" | "retry"));

        if ev.level >= DebugLevel::Warn || is_anomaly_decision {
            let reason_key = ev
                .reason
                .as_deref()
                .map(|r| truncate_chars(r.trim(), 120))
                .unwrap_or_default();
            let key = (ev.component.clone(), ev.event.clone(), reason_key.clone());
            anomaly_map
                .entry(key)
                .and_modify(|g| {
                    g.count += 1;
                    if ev.level > g.level {
                        g.level = ev.level;
                    }
                    g.last_seen = ev.ts.clone();
                    if ev.trace_id.is_some() {
                        g.sample_trace_id = ev.trace_id.clone();
                    }
                    if ev.slot_id.is_some() {
                        g.sample_slot_id = ev.slot_id.clone();
                    }
                })
                .or_insert_with(|| AnomalyGroup {
                    component: ev.component.clone(),
                    event: ev.event.clone(),
                    reason: reason_key,
                    level: ev.level,
                    count: 1,
                    last_seen: ev.ts.clone(),
                    sample_trace_id: ev.trace_id.clone(),
                    sample_slot_id: ev.slot_id.clone(),
                });
        }

        if ev.level >= DebugLevel::Warn {
            warn_or_err.push(ev.clone());
        }
    }

    let mut top_anomalies: Vec<AnomalyGroup> = anomaly_map.into_values().collect();
    top_anomalies.sort_by(|a, b| {
        b.count
            .cmp(&a.count)
            .then_with(|| b.level.cmp(&a.level))
            .then_with(|| a.component.cmp(&b.component))
            .then_with(|| a.event.cmp(&b.event))
    });
    top_anomalies.truncate(TOP_ANOMALIES_LIMIT);

    let mut latencies: Vec<LatencySummary> = latency_map
        .into_iter()
        .map(|((component, event), mut vals)| {
            vals.sort_unstable();
            let count = vals.len();
            let p50_ms = percentile(&vals, 50);
            let p95_ms = percentile(&vals, 95);
            let max_ms = *vals.last().unwrap_or(&0);
            LatencySummary {
                component,
                event,
                count,
                p50_ms,
                p95_ms,
                max_ms,
            }
        })
        .collect();
    latencies.sort_by(|a, b| {
        b.p95_ms
            .cmp(&a.p95_ms)
            .then_with(|| b.count.cmp(&a.count))
            .then_with(|| a.component.cmp(&b.component))
            .then_with(|| a.event.cmp(&b.event))
    });

    if warn_or_err.len() > RECENT_ERRORS_LIMIT {
        warn_or_err.drain(..warn_or_err.len() - RECENT_ERRORS_LIMIT);
    }

    let debug_enabled = is_debug_enabled_effective(cfg, parse_env_override().as_ref(), now_ms);

    Ok(DebugReport {
        schema: DEBUG_REPORT_SCHEMA,
        generated_at: rfc3339(now_ms),
        host: short_host_label(),
        version: version.to_string(),
        os_info: os_info.to_string(),
        window_secs: since_secs,
        debug_enabled,
        total_events: events.len(),
        by_level,
        by_component,
        top_anomalies,
        latencies,
        decision_counts,
        recent_errors: warn_or_err,
        doctor_ok,
        doctor_issues: doctor_issues.into_iter().map(|s| redact(&s)).collect(),
    })
}

fn percentile(sorted: &[u64], pct: usize) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    let idx = (sorted.len() * pct)
        .div_ceil(100)
        .saturating_sub(1)
        .min(sorted.len() - 1);
    sorted[idx]
}

impl DebugReport {
    /// Render a concise, scannable Markdown report suitable for issues or chat diagnosis.
    pub fn render_markdown(&self) -> String {
        let mut out = Vec::new();
        out.push("# cc-moss Debug Report".to_string());
        out.push(String::new());
        out.push(format!("- **Generated**: `{}`", self.generated_at));
        out.push(format!(
            "- **Host / Version / OS**: `{}` · `{}` · `{}`",
            self.host, self.version, self.os_info
        ));
        out.push(format!(
            "- **Window**: last `{}` · **Debug mode**: `{}` · **Total events**: `{}`",
            format_window(self.window_secs),
            if self.debug_enabled { "on" } else { "off" },
            self.total_events
        ));
        if let Some(ok) = self.doctor_ok {
            let status = if ok { "ok" } else { "issues found" };
            out.push(format!("- **Doctor**: `{status}`"));
        }
        if !self.doctor_issues.is_empty() {
            out.push(String::new());
            out.push("## Doctor Issues".to_string());
            for issue in &self.doctor_issues {
                out.push(format!("- {}", md_inline(issue)));
            }
        }

        if !self.by_level.is_empty() || !self.decision_counts.is_empty() {
            out.push(String::new());
            out.push("## Summary".to_string());
            if !self.by_level.is_empty() {
                let parts: Vec<String> = self
                    .by_level
                    .iter()
                    .map(|(k, v)| format!("`{k}`: {v}"))
                    .collect();
                out.push(format!("- **By level**: {}", parts.join(" · ")));
            }
            if !self.decision_counts.is_empty() {
                let parts: Vec<String> = self
                    .decision_counts
                    .iter()
                    .map(|(k, v)| format!("`{k}`: {v}"))
                    .collect();
                out.push(format!("- **Decisions**: {}", parts.join(" · ")));
            }
        }

        if !self.by_component.is_empty() {
            out.push(String::new());
            out.push("## By Component".to_string());
            out.push("| Component | Total | Errors | Warnings | Skips/Defers |".to_string());
            out.push("|---|---:|---:|---:|---:|".to_string());
            for (comp, summary) in &self.by_component {
                out.push(format!(
                    "| `{}` | {} | {} | {} | {} |",
                    md_cell(comp),
                    summary.total,
                    summary.errors,
                    summary.warnings,
                    summary.skips_or_defers
                ));
            }
        }

        if !self.top_anomalies.is_empty() {
            out.push(String::new());
            out.push("## Top Anomalies".to_string());
            out.push("| Level | Component | Event | Count | Reason | Last Seen |".to_string());
            out.push("|---|---|---|---:|---|---|".to_string());
            for item in &self.top_anomalies {
                let reason = if item.reason.is_empty() {
                    "-"
                } else {
                    item.reason.as_str()
                };
                out.push(format!(
                    "| `{}` | `{}` | `{}` | {} | {} | `{}` |",
                    item.level,
                    md_cell(&item.component),
                    md_cell(&item.event),
                    item.count,
                    md_cell(reason),
                    item.last_seen
                ));
            }
        }

        if !self.latencies.is_empty() {
            out.push(String::new());
            out.push("## Latencies".to_string());
            out.push("| Component | Event | Count | p50 (ms) | p95 (ms) | max (ms) |".to_string());
            out.push("|---|---|---:|---:|---:|---:|".to_string());
            for lat in &self.latencies {
                out.push(format!(
                    "| `{}` | `{}` | {} | {} | {} | {} |",
                    md_cell(&lat.component),
                    md_cell(&lat.event),
                    lat.count,
                    lat.p50_ms,
                    lat.p95_ms,
                    lat.max_ms
                ));
            }
        }

        if !self.recent_errors.is_empty() {
            out.push(String::new());
            out.push("## Recent Warnings & Errors".to_string());
            for ev in &self.recent_errors {
                let mut meta = Vec::new();
                if let Some(ref tid) = ev.trace_id {
                    meta.push(format!("trace={tid}"));
                }
                if let Some(ref sid) = ev.slot_id {
                    meta.push(format!("slot={sid}"));
                }
                let meta_suffix = if meta.is_empty() {
                    String::new()
                } else {
                    format!(" ({})", meta.join(", "))
                };
                let reason_suffix = ev
                    .reason
                    .as_deref()
                    .filter(|r| !r.is_empty())
                    .map(|r| format!(": {}", md_inline(r)))
                    .unwrap_or_default();
                out.push(format!(
                    "- `{}` `[{}]` `{}.{}`{}{}",
                    ev.ts, ev.level, ev.component, ev.event, reason_suffix, meta_suffix
                ));
            }
        }

        out.join("\n")
    }
}

fn format_window(secs: u64) -> String {
    if secs >= 86_400 && secs.is_multiple_of(86_400) {
        format!("{}d", secs / 86_400)
    } else if secs >= 3_600 && secs.is_multiple_of(3_600) {
        format!("{}h", secs / 3_600)
    } else if secs >= 60 && secs.is_multiple_of(60) {
        format!("{}m", secs / 60)
    } else {
        format!("{secs}s")
    }
}

fn md_inline(s: &str) -> String {
    s.replace(['\r', '\n'], " ")
}

fn md_cell(s: &str) -> String {
    md_inline(s).replace('|', "\\|")
}

// ------------------------------------------------------------------ clean

/// Remove flight-recorder files older than `keep_days` (or all when `keep_days == 0`).
/// When `include_bundles` is `true`, also removes aged files in `bundles/` and `reports/`.
pub fn clean_logs(
    log_root: &Path,
    keep_days: u32,
    include_bundles: bool,
    now_ms: i64,
) -> Result<CleanResult> {
    let mut result = CleanResult::default();
    let today = utc_date_from_ms(now_ms);

    let fr_dir = flight_recorder_dir(log_root);
    for entry in list_day_files(&fr_dir)? {
        let should_remove = if keep_days == 0 {
            true
        } else {
            (today - entry.date).whole_days() >= i64::from(keep_days)
        };
        if should_remove && fs::remove_file(&entry.path).is_ok() {
            result.removed_files += 1;
            result.freed_bytes = result.freed_bytes.saturating_add(entry.bytes);
        }
    }

    if include_bundles {
        let cutoff_secs = i64::from(keep_days).saturating_mul(86_400);
        let now_secs = now_ms / 1000;
        for dir in [bundles_dir(log_root), reports_dir(log_root)] {
            let entries = match fs::read_dir(&dir) {
                Ok(it) => it,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => {
                    return Err(e).with_context(|| format!("read log subdir {}", dir.display()))
                }
            };
            for entry in entries.flatten() {
                let path = entry.path();
                let Ok(meta) = fs::symlink_metadata(&path) else {
                    continue;
                };
                if !meta.file_type().is_file() {
                    continue;
                }
                let remove = if keep_days == 0 {
                    true
                } else {
                    let mtime_secs = meta
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .and_then(|d| i64::try_from(d.as_secs()).ok())
                        .unwrap_or(0);
                    now_secs.saturating_sub(mtime_secs) >= cutoff_secs
                };
                if remove && fs::remove_file(&path).is_ok() {
                    result.removed_files += 1;
                    result.freed_bytes = result.freed_bytes.saturating_add(meta.len());
                }
            }
        }
    }

    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    // 2026-12-16T00:00:00Z in ms
    const BASE_MS: i64 = 1_797_379_200_000;

    #[test]
    fn always_on_records_anomalies_and_skips_info_debug() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = DebugConfig::default(); // enabled = false

        let debug_ev = DebugEvent::builder(DebugLevel::Debug, "slack", "poll_tick")
            .ts_ms(BASE_MS)
            .host("host-a")
            .build();
        let info_ev = DebugEvent::builder(DebugLevel::Info, "courier", "delivered")
            .ts_ms(BASE_MS + 1_000)
            .host("host-a")
            .build();
        let warn_ev = DebugEvent::builder(DebugLevel::Warn, "slack", "gate_deferred")
            .ts_ms(BASE_MS + 2_000)
            .host("host-a")
            .decision("defer")
            .reason("quiet_hours")
            .build();
        let err_ev = DebugEvent::builder(DebugLevel::Error, "courier", "socket_disconnected")
            .ts_ms(BASE_MS + 3_000)
            .host("host-a")
            .slot_id("slot-alpha")
            .reason("eof")
            .build();

        assert!(!record_event(dir.path(), &cfg, debug_ev));
        assert!(!record_event(dir.path(), &cfg, info_ev));
        assert!(record_event(dir.path(), &cfg, warn_ev));
        assert!(record_event(dir.path(), &cfg, err_ev));

        let events = read_events(dir.path(), &EventFilter::default()).unwrap();
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].level, DebugLevel::Warn);
        assert_eq!(events[0].event, "gate_deferred");
        assert_eq!(events[1].level, DebugLevel::Error);
        assert_eq!(events[1].event, "socket_disconnected");
    }

    #[test]
    fn debug_enabled_respects_modules_filter_and_ttl() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = DebugConfig {
            enabled: true,
            expires_at_ms: BASE_MS + 10_000,
            modules: vec!["slack".into()],
            ..DebugConfig::default()
        };

        // Allowed module before expiry -> recorded.
        let slack_info = DebugEvent::builder(DebugLevel::Info, "SLACK", "rx_event")
            .ts_ms(BASE_MS + 1_000)
            .host("host-a")
            .build();
        assert!(record_event(dir.path(), &cfg, slack_info));

        // Disallowed module Info -> skipped.
        let org_info = DebugEvent::builder(DebugLevel::Info, "org", "sync")
            .ts_ms(BASE_MS + 2_000)
            .host("host-a")
            .build();
        assert!(!record_event(dir.path(), &cfg, org_info));

        // Disallowed module Error -> STILL recorded via always-on anomaly capture.
        let org_err = DebugEvent::builder(DebugLevel::Error, "org", "guard_denied")
            .ts_ms(BASE_MS + 3_000)
            .host("host-a")
            .build();
        assert!(record_event(dir.path(), &cfg, org_err));

        // Allowed module Info AFTER expiry -> skipped.
        let expired_info = DebugEvent::builder(DebugLevel::Info, "slack", "late_tick")
            .ts_ms(BASE_MS + 10_000)
            .host("host-a")
            .build();
        assert!(!record_event(dir.path(), &cfg, expired_info));

        let events = read_events(dir.path(), &EventFilter::default()).unwrap();
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].component, "slack");
        assert_eq!(events[1].component, "org");
        assert_eq!(events[1].level, DebugLevel::Error);
    }

    #[test]
    fn strict_redaction_and_snippet_policy() {
        let dir = tempfile::tempdir().unwrap();
        let fake_openai = concat!("sk-", "1234567890abcdef12345678");
        let fake_slack = concat!("xox", "b-1234567890-abcdef12345");
        let fake_bearer = format!("Bearer {}", concat!("tok_", "abcdefghijkl123456"));
        let long_snippet = "a".repeat(400);

        // Option A default: include_snippets = false strips snippet keys.
        let cfg_no_snip = DebugConfig {
            enabled: true,
            include_snippets: false,
            ..DebugConfig::default()
        };
        let ev1 = DebugEvent::builder(DebugLevel::Info, "slack", "msg_checked")
            .ts_ms(BASE_MS)
            .host("host-a")
            .reason(format!("failed auth with {fake_openai} and {fake_bearer}"))
            .data(json!({
                "note": format!("bot {fake_slack}"),
                "api_key": "raw-secret-value-9999",
                "snippet": long_snippet,
                "text_snippet": "hello",
                "body_snippet": "world",
                "preview": "preview text",
                "nested": {
                    "preview": "should vanish",
                    "safe": "kept"
                }
            }))
            .build();
        assert!(record_event(dir.path(), &cfg_no_snip, ev1));

        // include_snippets = true retains snippet keys but redacts and truncates to <= 240 chars.
        let cfg_with_snip = DebugConfig {
            enabled: true,
            include_snippets: true,
            ..DebugConfig::default()
        };
        let ev2 = DebugEvent::builder(DebugLevel::Info, "slack", "msg_snippet")
            .ts_ms(BASE_MS + 1_000)
            .host("host-a")
            .data(json!({
                "snippet": format!("token {fake_slack} {}", "z".repeat(300)),
            }))
            .build();
        assert!(record_event(dir.path(), &cfg_with_snip, ev2));

        let events = read_events(dir.path(), &EventFilter::default()).unwrap();
        assert_eq!(events.len(), 2);

        let r1 = events[0].reason.as_deref().unwrap();
        assert!(!r1.contains(fake_openai), "openai key leaked: {r1}");
        assert!(!r1.contains("abcdefghijkl123456"), "bearer leaked: {r1}");
        assert!(r1.contains(REDACTED));

        let d1 = events[0].data.as_ref().unwrap().as_object().unwrap();
        let note = d1.get("note").unwrap().as_str().unwrap();
        assert!(!note.contains(fake_slack));
        assert!(note.contains(REDACTED));
        assert_eq!(d1.get("api_key").unwrap().as_str().unwrap(), REDACTED);
        assert!(!d1.contains_key("snippet"));
        assert!(!d1.contains_key("text_snippet"));
        assert!(!d1.contains_key("body_snippet"));
        assert!(!d1.contains_key("preview"));
        let nested = d1.get("nested").unwrap().as_object().unwrap();
        assert!(!nested.contains_key("preview"));
        assert_eq!(nested.get("safe").unwrap().as_str().unwrap(), "kept");

        let d2 = events[1].data.as_ref().unwrap().as_object().unwrap();
        let snip = d2.get("snippet").unwrap().as_str().unwrap();
        assert!(!snip.contains(fake_slack));
        assert!(snip.contains(REDACTED));
        assert!(
            snip.chars().count() <= MAX_SNIPPET_CHARS,
            "snippet len {} > {}",
            snip.chars().count(),
            MAX_SNIPPET_CHARS
        );
    }

    #[test]
    fn retention_prunes_old_days_and_enforces_byte_cap() {
        let dir = tempfile::tempdir().unwrap();
        let fr_dir = flight_recorder_dir(dir.path());
        ensure_log_dir(&fr_dir).unwrap();

        // Write an old file (10 days ago) and two recent files.
        let old_ms = BASE_MS - 10 * MS_PER_DAY;
        let yest_ms = BASE_MS - MS_PER_DAY;
        let old_path = fr_dir.join(day_file_name(old_ms));
        let yest_path = fr_dir.join(day_file_name(yest_ms));
        let today_path = fr_dir.join(day_file_name(BASE_MS));

        fs::write(&old_path, "{\"old\":true}\n").unwrap();
        // Make yesterday + today exceed a 2 KiB test cap.
        let payload = format!(
            "{}\n",
            serde_json::to_string(
                &DebugEvent::builder(DebugLevel::Error, "daemon", "disk_warn")
                    .ts_ms(yest_ms)
                    .host("host-a")
                    .reason("x".repeat(200))
                    .build()
            )
            .unwrap()
        );
        fs::write(&yest_path, payload.repeat(6)).unwrap();
        fs::write(&today_path, payload.repeat(6)).unwrap();

        let res = prune_flight_recorder_limits(dir.path(), 7, 1500, BASE_MS).unwrap();
        assert!(
            res.removed_files >= 2,
            "expected old + yesterday removed: {res:?}"
        );
        assert!(!old_path.exists());
        assert!(!yest_path.exists());
        assert!(today_path.exists());
        let today_len = fs::metadata(&today_path).unwrap().len();
        assert!(
            today_len <= 1500,
            "today file should be trimmed within cap, got {today_len}"
        );
        // Every remaining line must remain valid JSON.
        let remaining = fs::read_to_string(&today_path).unwrap();
        for line in remaining.lines() {
            let parsed: DebugEvent = serde_json::from_str(line).unwrap();
            assert_eq!(parsed.component, "daemon");
        }
    }

    #[test]
    fn report_aggregation_latencies_anomalies_and_markdown() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = DebugConfig {
            enabled: true,
            ..DebugConfig::default()
        };

        let tid = new_trace_id();
        // Record 10 latency samples: 10..=100ms
        for i in 1..=10u64 {
            let ev = DebugEvent::builder(DebugLevel::Info, "courier", "dispatch")
                .ts_ms(BASE_MS + (i as i64) * 1_000)
                .host("host-a")
                .trace_id(tid.clone())
                .slot_id("slot-alpha")
                .decision("allow")
                .duration_ms(i * 10)
                .build();
            assert!(record_event(dir.path(), &cfg, ev));
        }
        // Record repeated anomalies
        for i in 0..3i64 {
            let ev = DebugEvent::builder(DebugLevel::Warn, "slack", "gate_deferred")
                .ts_ms(BASE_MS + 20_000 + i * 1_000)
                .host("host-a")
                .trace_id(tid.clone())
                .decision("defer")
                .reason("quiet_hours")
                .build();
            assert!(record_event(dir.path(), &cfg, ev));
        }
        let err = DebugEvent::builder(DebugLevel::Error, "guard", "guard_denied")
            .ts_ms(BASE_MS + 30_000)
            .host("host-a")
            .slot_id("slot-alpha")
            .decision("deny")
            .reason("path outside allowed_dirs")
            .build();
        assert!(record_event(dir.path(), &cfg, err));

        let now = BASE_MS + 60_000;
        let report = build_report(
            dir.path(),
            &cfg,
            3600,
            now,
            "0.4.1-test",
            "macos-arm64",
            Some(false),
            vec!["daemon log rotated".into()],
        )
        .unwrap();

        assert_eq!(report.schema, DEBUG_REPORT_SCHEMA);
        assert_eq!(report.total_events, 14);
        assert_eq!(report.by_level.get("info"), Some(&10));
        assert_eq!(report.by_level.get("warn"), Some(&3));
        assert_eq!(report.by_level.get("error"), Some(&1));
        assert_eq!(report.by_component["slack"].skips_or_defers, 3);
        assert_eq!(report.by_component["guard"].errors, 1);
        assert_eq!(report.decision_counts.get("allow"), Some(&10));
        assert_eq!(report.decision_counts.get("defer"), Some(&3));
        assert_eq!(report.decision_counts.get("deny"), Some(&1));

        assert_eq!(report.top_anomalies.len(), 2);
        assert_eq!(report.top_anomalies[0].event, "gate_deferred");
        assert_eq!(report.top_anomalies[0].count, 3);
        assert_eq!(report.top_anomalies[1].event, "guard_denied");
        assert_eq!(report.top_anomalies[1].count, 1);

        assert_eq!(report.latencies.len(), 1);
        assert_eq!(report.latencies[0].count, 10);
        assert_eq!(report.latencies[0].p50_ms, 50);
        assert_eq!(report.latencies[0].p95_ms, 100);
        assert_eq!(report.latencies[0].max_ms, 100);

        assert_eq!(report.recent_errors.len(), 4);

        let md = report.render_markdown();
        assert!(md.contains("# cc-moss Debug Report"), "{md}");
        assert!(md.contains("## Top Anomalies"), "{md}");
        assert!(md.contains("gate_deferred"), "{md}");
        assert!(md.contains("## Latencies"), "{md}");
        assert!(md.contains("guard_denied"), "{md}");
        assert!(md.contains("## Doctor Issues"), "{md}");
    }

    #[test]
    fn duration_ttl_and_env_override_parsers() {
        assert_eq!(parse_duration_secs("60s").unwrap(), 60);
        assert_eq!(parse_duration_secs("30m").unwrap(), 1_800);
        assert_eq!(parse_duration_secs("1h").unwrap(), 3_600);
        assert_eq!(parse_duration_secs("24h").unwrap(), 86_400);
        assert_eq!(parse_duration_secs("7d").unwrap(), 604_800);
        assert!(parse_duration_secs("0s").is_err());
        assert!(parse_duration_secs("").is_err());
        assert!(parse_duration_secs("10x").is_err());

        assert_eq!(parse_ttl_secs("never").unwrap(), None);
        assert_eq!(parse_ttl_secs("off").unwrap(), None);
        assert_eq!(parse_ttl_secs("2h").unwrap(), Some(7_200));

        assert_eq!(parse_env_override_str(""), None);
        assert_eq!(parse_env_override_str("0"), Some(EnvDebugOverride::Off));
        assert_eq!(parse_env_override_str("false"), Some(EnvDebugOverride::Off));
        assert_eq!(parse_env_override_str("1"), Some(EnvDebugOverride::All));
        assert_eq!(parse_env_override_str("true"), Some(EnvDebugOverride::All));
        assert_eq!(parse_env_override_str("*"), Some(EnvDebugOverride::All));
        assert_eq!(
            parse_env_override_str("Slack, courier, slack"),
            Some(EnvDebugOverride::Modules(vec![
                "slack".into(),
                "courier".into()
            ]))
        );
    }

    #[test]
    fn status_and_clean_logs_work_end_to_end() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = DebugConfig {
            enabled: true,
            expires_at_ms: BASE_MS + 3_600_000,
            ..DebugConfig::default()
        };

        let old_ev = DebugEvent::builder(DebugLevel::Error, "daemon", "old_err")
            .ts_ms(BASE_MS - 5 * MS_PER_DAY)
            .host("host-a")
            .build();
        let fresh_ev = DebugEvent::builder(DebugLevel::Error, "slack", "fresh_err")
            .ts_ms(BASE_MS - 1_000)
            .host("host-a")
            .reason("timeout")
            .build();
        assert!(record_event(dir.path(), &cfg, old_ev));
        assert!(record_event(dir.path(), &cfg, fresh_ev));

        // Create a dummy bundle file as well.
        let b_dir = bundles_dir(dir.path());
        ensure_log_dir(&b_dir).unwrap();
        fs::write(b_dir.join("bundle-test.tar.gz"), b"dummy").unwrap();

        let status = compute_status_with_override(dir.path(), &cfg, None, BASE_MS);
        assert_eq!(status.schema, DEBUG_STATUS_SCHEMA);
        assert!(status.enabled);
        assert_eq!(status.remaining_secs, Some(3_600));
        assert_eq!(status.file_count, 2);
        assert_eq!(status.events_24h, 1);
        assert_eq!(status.errors_24h, 1);
        assert_eq!(
            status.last_error_summary.as_deref(),
            Some("[slack] fresh_err: timeout")
        );

        // Clean keeping 2 days (removes 5-day-old file, keeps fresh).
        let c1 = clean_logs(dir.path(), 2, false, BASE_MS).unwrap();
        assert_eq!(c1.removed_files, 1);
        assert!(b_dir.join("bundle-test.tar.gz").exists());

        // Clean with keep_days = 0 and include_bundles = true removes everything.
        let c2 = clean_logs(dir.path(), 0, true, BASE_MS).unwrap();
        assert_eq!(c2.removed_files, 2);
        assert!(!b_dir.join("bundle-test.tar.gz").exists());
    }
}
