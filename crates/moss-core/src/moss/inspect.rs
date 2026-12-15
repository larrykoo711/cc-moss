//! Sanitized read-only session diagnosis for `cc-moss moss inspect` and
//! `cc-moss moss act inspect`.
//!
//! Every piece of untrusted text (tmux pane tail, `hook.log` error lines,
//! session notes, event details) passes through [`redact`] so credentials
//! never leak into Moss's context or output.

use serde::Serialize;

use crate::event::TmuxLoc;
use crate::slot::{Notes, Slot};
use crate::status::ResolvedActivity;
use crate::transcript::{ApiFailure, ModelEvidence};

/// Default number of tmux pane lines included in an inspect report.
pub const DEFAULT_LINES: usize = 30;
/// Minimum allowed `--lines` value.
pub const MIN_LINES: usize = 1;
/// Maximum allowed `--lines` value.
pub const MAX_LINES: usize = 80;
/// Maximum number of recent registry events included per session.
pub const RECENT_EVENTS_LIMIT: usize = 10;
/// Maximum number of recent `hook.log` error lines included per report.
pub const RECENT_HOOK_ERRORS_LIMIT: usize = 5;
/// Replacement string for masked credentials.
pub const REDACTED: &str = "[REDACTED]";

/// Clamp requested tmux pane line count to `1..=80`.
pub fn clamp_lines(lines: usize) -> usize {
    lines.clamp(MIN_LINES, MAX_LINES)
}

/// Tmux location summary inside [`InspectReport`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InspectTmux {
    pub socket: String,
    pub session_id: Option<String>,
    pub session_name: Option<String>,
    pub pane_id: String,
}

impl From<&TmuxLoc> for InspectTmux {
    fn from(loc: &TmuxLoc) -> Self {
        Self {
            socket: loc.socket.clone(),
            session_id: loc.session_id.clone(),
            session_name: loc.session_name.clone(),
            pane_id: loc.pane_id.clone(),
        }
    }
}

/// Sanitized session notes inside [`InspectReport`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct InspectNotes {
    pub goal: Option<String>,
    pub state: Option<String>,
    pub note: Option<String>,
}

impl InspectNotes {
    pub fn from_notes(notes: &Notes) -> Self {
        Self {
            goal: notes.goal.as_deref().map(redact),
            state: notes.state.as_deref().map(redact),
            note: notes.note.as_deref().map(redact),
        }
    }
}

/// One recent registry event for the inspected session.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct InspectEvent {
    pub seq: i64,
    pub kind: String,
    pub at: String,
    pub detail: serde_json::Value,
}

/// `cc-moss moss inspect <session> --json` (schema 1).
#[derive(Debug, Clone, Serialize)]
pub struct InspectReport {
    pub schema: u32,
    pub slot_id: String,
    pub session_id: String,
    pub name: Option<String>,
    pub agent: String,
    pub status: String,
    pub effective_status: String,
    pub alive: bool,
    pub busy: bool,
    pub attention: Option<String>,
    pub activity: ResolvedActivity,
    pub cwd: String,
    pub pid: Option<u32>,
    pub tmux: Option<InspectTmux>,
    pub last_active_at: String,
    pub notes: InspectNotes,
    pub archived: bool,
    pub archived_at: Option<String>,
    pub api_failure: Option<ApiFailure>,
    pub model_evidence: Option<ModelEvidence>,
    pub provider_restart: Option<String>,
    pub restart_queued: bool,
    pub recent_events: Vec<InspectEvent>,
    pub tmux_tail: Option<Vec<String>>,
    pub recent_hook_errors: Vec<String>,
}

/// Mask common credential patterns in `text` with `[REDACTED]`.
///
/// Covers:
/// - PEM private key blocks
/// - `Authorization: ...` headers (plain and JSON-quoted)
/// - `scheme://user:password@host` URL passwords
/// - `Bearer <token>` / `Basic <token>` (case-insensitive)
/// - Prefixed API keys & tokens (`sk-ant-...`, `sk-...`, `xoxb-...`,
///   `xapp-...`, `xoxp-...`, `xoxa-...`, `xoxc-...`, `xoxe-...`, `xoxr-...`,
///   `xoxs-...`, `hooks.slack.com/services/...`, `whsec_...`,
///   `ghp_...`, `gho_...`, `ghs_...`, `ghu_...`, `ghr_...`, `github_pat_...`,
///   `glpat-...`, `AKIA[0-9A-Z]{16}`, `ASIA[0-9A-Z]{16}`, `AIza...`,
///   `sk_live_...`, `sk_test_...`, `rk_live_...`, `rk_test_...`, `hf_...`,
///   `npm_...`, `ya29....`, JWT `eyJ...`)
/// - Key/value secret assignments (`api_key=...`, `apikey=...`, `api-key=...`,
///   `token=...`, `secret=...`, `password=...`, `passwd=...`, `access_key=...`,
///   `private_key=...`, `auth_token=...`, `client_secret=...`, `signing_secret=...`)
pub fn redact(text: &str) -> String {
    let s = mask_private_keys(text);
    let s = mask_authorization_headers(&s);
    let s = mask_url_passwords(&s);
    let s = mask_auth_schemes(&s);
    let s = mask_prefixed_tokens(&s);
    mask_secret_kv(&s)
}

/// Recursively redact every string leaf inside a JSON value.
pub fn redact_json(value: &serde_json::Value) -> serde_json::Value {
    match value {
        serde_json::Value::String(s) => serde_json::Value::String(redact(s)),
        serde_json::Value::Array(items) => {
            serde_json::Value::Array(items.iter().map(redact_json).collect())
        }
        serde_json::Value::Object(map) => {
            let redacted = map
                .iter()
                .map(|(k, v)| (k.clone(), redact_json(v)))
                .collect();
            serde_json::Value::Object(redacted)
        }
        other => other.clone(),
    }
}

/// Extract up to `limit` recent error lines from `hook.log`, prioritizing
/// lines referencing `slot` and falling back to recent global hook errors.
/// Every returned line is passed through [`redact`].
pub fn sample_hook_errors(hook_log: &str, slot: &Slot, limit: usize) -> Vec<String> {
    if limit == 0 {
        return Vec::new();
    }
    let name_needle = slot.name.as_deref().filter(|n| n.chars().count() >= 3);
    let mentions_slot = |line: &str| -> bool {
        line.contains(&slot.slot_id)
            || (!slot.session_id.is_empty() && line.contains(&slot.session_id))
            || name_needle.is_some_and(|n| line.contains(n))
    };
    let is_error = |line: &str| -> bool {
        let lower = line.to_ascii_lowercase();
        lower.contains("error") || lower.contains("failed") || lower.contains("panic")
    };

    let mut matched = Vec::new();
    let mut general = Vec::new();
    for raw in hook_log.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if mentions_slot(line) {
            matched.push(line);
        } else if is_error(line) {
            general.push(line);
        }
    }

    let picked: Vec<&str> = if matched.len() >= limit {
        matched[matched.len() - limit..].to_vec()
    } else if !matched.is_empty() {
        // Keep chronological order: fill remaining slots with latest general errors.
        let need = limit - matched.len();
        let general_tail = &general[general.len().saturating_sub(need)..];
        let mut combined = Vec::with_capacity(matched.len() + general_tail.len());
        // Preserve relative order from hook_log.
        for raw in hook_log.lines() {
            let line = raw.trim();
            if line.is_empty() {
                continue;
            }
            if matched.contains(&line) || general_tail.contains(&line) {
                combined.push(line);
            }
        }
        if combined.len() > limit {
            combined.split_off(combined.len() - limit)
        } else {
            combined
        }
    } else {
        general[general.len().saturating_sub(limit)..].to_vec()
    };

    picked.into_iter().map(redact).collect()
}

/// Compact human- and LLM-readable diagnosis text for CLI and `moss act inspect`.
pub fn format_text(report: &InspectReport) -> String {
    let mut out = Vec::new();
    let display = report.name.as_deref().unwrap_or("(unnamed)");
    out.push(format!(
        "session: {display} (slot_id={}, session_id={}, agent={})",
        report.slot_id, report.session_id, report.agent
    ));
    out.push(format!(
        "status: {} (effective={}, alive={}, busy={}, attention={}, archived={})",
        report.status,
        report.effective_status,
        report.alive,
        report.busy,
        report.attention.as_deref().unwrap_or("none"),
        report.archived
    ));
    match report.activity.state.blocked_reason() {
        Some(reason) => out.push(format!(
            "activity: {} (reason={}, source={})",
            report.activity.state.as_str(),
            reason.as_str(),
            report.activity.source.as_str()
        )),
        None => out.push(format!(
            "activity: {} (source={})",
            report.activity.state.as_str(),
            report.activity.source.as_str()
        )),
    }
    out.push(format!("cwd: {}", report.cwd));
    out.push(format!(
        "pid: {}",
        report
            .pid
            .map_or_else(|| "none".to_string(), |p| p.to_string())
    ));
    match &report.tmux {
        Some(t) => out.push(format!(
            "tmux: session={} pane={} socket={}",
            t.session_name
                .as_deref()
                .or(t.session_id.as_deref())
                .unwrap_or("-"),
            t.pane_id,
            t.socket
        )),
        None => out.push("tmux: none".to_string()),
    }
    out.push(format!("last_active_at: {}", report.last_active_at));
    if report.notes.goal.is_some() || report.notes.state.is_some() || report.notes.note.is_some() {
        out.push(format!(
            "notes: goal={} | state={} | note={}",
            report.notes.goal.as_deref().unwrap_or("-"),
            report.notes.state.as_deref().unwrap_or("-"),
            report.notes.note.as_deref().unwrap_or("-")
        ));
    }
    if let Some(f) = &report.api_failure {
        out.push(format!(
            "api_failure: kind={:?} status={} model={}",
            f.kind,
            f.status.map_or_else(|| "-".to_string(), |s| s.to_string()),
            f.model.as_deref().unwrap_or("-")
        ));
    }
    if let Some(m) = &report.model_evidence {
        out.push(format!("model_evidence: model={}", m.model));
    }
    if let Some(reason) = &report.provider_restart {
        out.push(format!(
            "provider_restart: {reason} (queued={})",
            report.restart_queued
        ));
    } else if report.restart_queued {
        out.push("restart_queued: true".to_string());
    }
    if report.recent_events.is_empty() {
        out.push("recent_events: none".to_string());
    } else {
        out.push(format!("recent_events ({}):", report.recent_events.len()));
        for ev in &report.recent_events {
            let detail = if ev.detail == serde_json::json!({}) {
                String::new()
            } else {
                format!(" {}", ev.detail)
            };
            out.push(format!("  - {} {}{}", ev.at, ev.kind, detail));
        }
    }
    match &report.tmux_tail {
        Some(lines) if !lines.is_empty() => {
            out.push(format!("tmux_tail ({} lines):", lines.len()));
            for line in lines {
                out.push(format!("  {line}"));
            }
        }
        Some(_) => out.push("tmux_tail: (empty)".to_string()),
        None => out.push("tmux_tail: unavailable".to_string()),
    }
    if report.recent_hook_errors.is_empty() {
        out.push("recent_hook_errors: none".to_string());
    } else {
        out.push(format!(
            "recent_hook_errors ({}):",
            report.recent_hook_errors.len()
        ));
        for err in &report.recent_hook_errors {
            out.push(format!("  - {err}"));
        }
    }
    out.join("\n")
}

// ---------------------------------------------------------------- redaction

/// Prefixes whose following key material is replaced wholesale with `[REDACTED]`.
/// Ordered longest/most-specific first.
const PREFIXED_SECRETS: &[(&str, usize)] = &[
    ("sk-ant-", 8),
    ("sk_live_", 12),
    ("sk_test_", 12),
    ("rk_live_", 12),
    ("rk_test_", 12),
    ("github_pat_", 16),
    ("sk-", 12),
    ("xoxb-", 8),
    ("xapp-", 8),
    ("xoxp-", 8),
    ("xoxa-", 8),
    ("xoxc-", 8),
    ("xoxe-", 8),
    ("xoxr-", 8),
    ("xoxs-", 8),
    ("whsec_", 8),
    ("ghp_", 16),
    ("gho_", 16),
    ("ghs_", 16),
    ("ghu_", 16),
    ("ghr_", 16),
    ("glpat-", 16),
    ("AIza", 20),
    ("hf_", 20),
    ("npm_", 20),
    ("ya29.", 20),
    ("eyJ", 30),
];

/// Secret key names for `key=value` / `"key": "value"` matching (lowercase).
const SECRET_KV_NAMES: &[&str] = &[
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
    "ticket",
    "token",
];

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn is_token_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/' | '+' | '=')
}

fn is_kv_value_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric()
        || matches!(
            b,
            b'-' | b'_'
                | b'.'
                | b'/'
                | b'+'
                | b'='
                | b'~'
                | b'!'
                | b'@'
                | b'#'
                | b'%'
                | b'^'
                | b'*'
                | b':'
        )
}

fn ends_kv_value(b: Option<u8>) -> bool {
    b.is_none_or(|b| {
        b.is_ascii_whitespace()
            || matches!(
                b,
                b'"' | b'\'' | b',' | b';' | b'&' | b')' | b'}' | b']' | b'>'
            )
    })
}

/// Mask PEM private key bodies (`-----BEGIN ... PRIVATE KEY----- ... -----END`).
fn mask_private_keys(text: &str) -> String {
    const HEADER_MAX: usize = 80;
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(begin) = rest.find("-----BEGIN ") {
        let after = begin + "-----BEGIN ".len();
        let window = &rest.as_bytes()[after..rest.len().min(after + HEADER_MAX)];
        let Some(close) = window.windows(5).position(|w| w == b"-----") else {
            out.push_str(&rest[..after]);
            rest = &rest[after..];
            continue;
        };
        let head_end = after + close + 5;
        if !rest[after..head_end].contains("PRIVATE KEY") {
            out.push_str(&rest[..head_end]);
            rest = &rest[head_end..];
            continue;
        }
        let Some(end) = rest[head_end..].find("-----END").map(|e| head_end + e) else {
            out.push_str(&rest[..head_end]);
            out.push_str(REDACTED);
            return out;
        };
        out.push_str(&rest[..head_end]);
        out.push_str(REDACTED);
        out.push_str(&rest[end..end + "-----END".len()]);
        rest = &rest[end + "-----END".len()..];
    }
    out.push_str(rest);
    out
}

/// Mask `Authorization: <rest>` headers (plain HTTP headers or JSON fields).
fn mask_authorization_headers(text: &str) -> String {
    let lower = text.to_ascii_lowercase();
    let bytes = text.as_bytes();
    let low = lower.as_bytes();
    let needle = b"authorization";
    let mut out = String::with_capacity(text.len());
    let (mut i, mut kept) = (0, 0);
    while i + needle.len() <= bytes.len() {
        let at_boundary = i == 0 || !is_ident_byte(bytes[i - 1]);
        if !at_boundary || &low[i..i + needle.len()] != needle {
            i += 1;
            continue;
        }
        let mut j = i + needle.len();
        if j < bytes.len() && is_ident_byte(bytes[j]) {
            i += 1;
            continue;
        }
        let quoted_key = j < bytes.len() && matches!(bytes[j], b'"' | b'\'');
        if quoted_key {
            j += 1;
        }
        while j < bytes.len() && bytes[j] == b' ' {
            j += 1;
        }
        if j >= bytes.len() || bytes[j] != b':' {
            i += 1;
            continue;
        }
        j += 1;
        while j < bytes.len() && bytes[j] == b' ' {
            j += 1;
        }
        let val_quote = if j < bytes.len() && matches!(bytes[j], b'"' | b'\'') {
            let q = bytes[j];
            j += 1;
            Some(q)
        } else {
            None
        };
        let val_start = j;
        if text[val_start..].starts_with(REDACTED) {
            i = val_start + REDACTED.len();
            continue;
        }
        let val_end = match val_quote {
            Some(q) => (val_start..bytes.len())
                .find(|&k| bytes[k] == q || bytes[k] == b'\n' || bytes[k] == b'\r')
                .unwrap_or(bytes.len()),
            None => (val_start..bytes.len())
                .find(|&k| matches!(bytes[k], b'\n' | b'\r' | b',' | b';' | b'}' | b']'))
                .unwrap_or(bytes.len()),
        };
        let raw_val = text[val_start..val_end].trim();
        if !raw_val.is_empty() && raw_val != REDACTED {
            out.push_str(&text[kept..val_start]);
            out.push_str(REDACTED);
            kept = val_end;
        }
        i = val_end.max(i + 1);
    }
    out.push_str(&text[kept..]);
    out
}

/// Mask `scheme://user:password@host`.
fn mask_url_passwords(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("://") {
        let (head, tail) = rest.split_at(at + 3);
        out.push_str(head);
        let user_end = tail
            .bytes()
            .position(|b| {
                !(b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'+' | b'%'))
            })
            .unwrap_or(tail.len());
        let pass = (user_end > 0 && tail.as_bytes().get(user_end) == Some(&b':'))
            .then(|| {
                let from = user_end + 1;
                let len = tail[from..]
                    .bytes()
                    .position(|b| b == b'@' || b == b'/' || b.is_ascii_whitespace())?;
                (len > 0 && tail.as_bytes().get(from + len) == Some(&b'@'))
                    .then_some((from, from + len))
            })
            .flatten();
        match pass {
            Some((from, to)) => {
                out.push_str(&tail[..from]);
                out.push_str(REDACTED);
                rest = &tail[to..];
            }
            None => rest = tail,
        }
    }
    out.push_str(rest);
    out
}

/// Mask `Bearer <token>` and `Basic <token>` (case-insensitive).
fn mask_auth_schemes(text: &str) -> String {
    let lower = text.to_ascii_lowercase();
    let bytes = text.as_bytes();
    let low = lower.as_bytes();
    let schemes: &[(&[u8], usize)] = &[(b"bearer", 6), (b"basic", 12)];
    let mut out = String::with_capacity(text.len());
    let (mut i, mut kept) = (0, 0);
    while i < bytes.len() {
        let at_boundary = i == 0 || !is_ident_byte(bytes[i - 1]);
        let found = at_boundary.then(|| {
            schemes
                .iter()
                .find(|(s, _)| low[i..].starts_with(s))
                .copied()
        });
        let Some(Some((scheme, min_len))) = found else {
            i += 1;
            continue;
        };
        let mut j = i + scheme.len();
        if j >= bytes.len() || bytes[j] != b' ' {
            i += 1;
            continue;
        }
        while j < bytes.len() && bytes[j] == b' ' {
            j += 1;
        }
        if text[j..].starts_with(REDACTED) {
            i = j + REDACTED.len();
            continue;
        }
        let end = text[j..]
            .char_indices()
            .find(|(_, c)| !is_token_char(*c))
            .map_or(bytes.len(), |(off, _)| j + off);
        if end - j >= min_len {
            out.push_str(&text[kept..j]);
            out.push_str(REDACTED);
            kept = end;
            i = end;
        } else {
            i = j.max(i + 1);
        }
    }
    out.push_str(&text[kept..]);
    out
}

/// Mask well-known secret token prefixes (`sk-ant-...`, `sk-...`, `xoxb-...`,
/// `AKIA[0-9A-Z]{16}`, `ghp_...`, etc.) wholesale with `[REDACTED]`.
fn mask_prefixed_tokens(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    let mut prev: Option<char> = None;
    while let Some(c) = rest.chars().next() {
        let at_boundary = prev.is_none_or(|p| !(p.is_ascii_alphanumeric() || p == '_'));
        let hit = at_boundary
            .then(|| {
                match_aws_key(rest)
                    .or_else(|| match_slack_webhook(rest))
                    .or_else(|| match_prefixed(rest))
            })
            .flatten();
        match hit {
            Some(total_len) => {
                out.push_str(REDACTED);
                prev = Some(']');
                rest = &rest[total_len..];
            }
            None => {
                out.push(c);
                prev = Some(c);
                rest = &rest[c.len_utf8()..];
            }
        }
    }
    out
}

/// Match `AKIA[0-9A-Z]{16}` or `ASIA[0-9A-Z]{16}` at the start of `rest`.
fn match_aws_key(rest: &str) -> Option<usize> {
    let tail = rest
        .strip_prefix("AKIA")
        .or_else(|| rest.strip_prefix("ASIA"))?;
    let bytes = tail.as_bytes();
    if bytes.len() < 16 {
        return None;
    }
    if !bytes[..16]
        .iter()
        .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
    {
        return None;
    }
    // Must not be followed immediately by another alphanumeric/underscore identifier char.
    if bytes.get(16).is_some_and(|b| is_ident_byte(*b)) {
        return None;
    }
    Some(4 + 16)
}

/// Match `hooks.slack.com/services/<webhook-secret-path>` (case-insensitive prefix).
fn match_slack_webhook(rest: &str) -> Option<usize> {
    const PREFIX: &str = "hooks.slack.com/services/";
    if rest.len() < PREFIX.len() || !rest.is_char_boundary(PREFIX.len()) {
        return None;
    }
    if !rest[..PREFIX.len()].eq_ignore_ascii_case(PREFIX) {
        return None;
    }
    let tail = &rest[PREFIX.len()..];
    let len: usize = tail
        .chars()
        .take_while(|c| is_token_char(*c))
        .map(char::len_utf8)
        .sum();
    (tail[..len].chars().count() >= 8).then_some(PREFIX.len() + len)
}

fn match_prefixed(rest: &str) -> Option<usize> {
    PREFIXED_SECRETS.iter().find_map(|(prefix, min)| {
        let tail = rest.strip_prefix(prefix)?;
        let len: usize = tail
            .chars()
            .take_while(|c| is_token_char(*c))
            .map(char::len_utf8)
            .sum();
        (tail[..len].chars().count() >= *min).then_some(prefix.len() + len)
    })
}

/// Mask `api_key=...`, `token=...`, `secret=...`, `password=...` (and JSON forms).
fn mask_secret_kv(text: &str) -> String {
    let lower = text.to_ascii_lowercase();
    let bytes = text.as_bytes();
    let low = lower.as_bytes();
    let mut out = String::with_capacity(text.len());
    let (mut i, mut kept) = (0, 0);
    while i < bytes.len() {
        let Some(name) = SECRET_KV_NAMES
            .iter()
            .find(|n| low[i..].starts_with(n.as_bytes()))
        else {
            i += 1;
            continue;
        };
        let mut j = i + name.len();
        if j < bytes.len()
            && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_' || bytes[j] == b'-')
        {
            i += 1;
            continue;
        }
        if j < bytes.len() && matches!(bytes[j], b'"' | b'\'') {
            j += 1;
        }
        while j < bytes.len() && bytes[j] == b' ' {
            j += 1;
        }
        if j >= bytes.len() || !matches!(bytes[j], b'=' | b':') {
            i += 1;
            continue;
        }
        j += 1;
        while j < bytes.len() && matches!(bytes[j], b' ' | b'"' | b'\'') {
            j += 1;
        }
        if text[j..].starts_with(REDACTED) {
            i = j + REDACTED.len();
            continue;
        }
        // Skip shell variable references (`$TOKEN`, `${SECRET}`) and trivial literals.
        if bytes.get(j) == Some(&b'$') {
            i = j + 1;
            continue;
        }
        let end = (j..bytes.len())
            .find(|&k| !is_kv_value_byte(bytes[k]))
            .unwrap_or(bytes.len());
        let val = &text[j..end];
        let trivial = matches!(
            val.to_ascii_lowercase().as_str(),
            "true" | "false" | "null" | "none" | "empty" | "unset"
        );
        if end - j >= 4 && !trivial && ends_kv_value(bytes.get(end).copied()) {
            out.push_str(&text[kept..j]);
            out.push_str(REDACTED);
            kept = end;
        }
        i = end.max(i + 1);
    }
    out.push_str(&text[kept..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_all_common_credential_patterns() {
        let cases = [
            (
                concat!("key sk-", "ant-api03-1234567890abcdef done"),
                "key [REDACTED] done",
            ),
            (
                concat!("using sk-", "test-1234567890abcdef123456 now"),
                "using [REDACTED] now",
            ),
            (
                concat!("slack xox", "b-1234567890-abcdef12345"),
                "slack [REDACTED]",
            ),
            (
                concat!("app xap", "p-1-A012345-987654321-abcdef"),
                "app [REDACTED]",
            ),
            (
                concat!("user xox", "p-9988776655-abcdef12"),
                "user [REDACTED]",
            ),
            (
                concat!("client xox", "c-1234567890-abcdef12345"),
                "client [REDACTED]",
            ),
            (
                concat!("stripe webhook wh", "sec_1234567890abcdef1234567890 ok"),
                "stripe webhook [REDACTED] ok",
            ),
            (
                concat!(
                    "post https://hooks.slack.com/",
                    "services/T00000000/B00000000/secret1234567890 done"
                ),
                "post https://[REDACTED] done",
            ),
            (
                concat!(
                    "post HTTPS://HOOKS.SLACK.COM/",
                    "SERVICES/T00000000/B00000000/secret1234567890 done"
                ),
                "post HTTPS://[REDACTED] done",
            ),
            (
                concat!("gh gh", "p_1234567890abcdefghij123456"),
                "gh [REDACTED]",
            ),
            (
                concat!("oauth gh", "o_123456", "7890abcde", "fghij123456"),
                "oauth [REDACTED]",
            ),
            (
                concat!("pat github_", "pat_11ABCDEF0123456789abcdef"),
                "pat [REDACTED]",
            ),
            (
                concat!("aws AK", "IAIOSFODNN7EXAMPLE ok"),
                "aws [REDACTED] ok",
            ),
            (
                "header Bearer tok_abcdef1234567890",
                "header Bearer [REDACTED]",
            ),
            (
                "Authorization: Bearer tok_abcdef1234567890\nHost: example.com",
                "Authorization: [REDACTED]\nHost: example.com",
            ),
            (
                r#"{"Authorization": "Basic dXNlcjpwYXNz", "Accept": "application/json"}"#,
                r#"{"Authorization": "[REDACTED]", "Accept": "application/json"}"#,
            ),
            (
                concat!("api_key=", "my_sec", "ret_key_", "1234"),
                "api_key=[REDACTED]",
            ),
            (
                concat!("ANTHROPIC_API_KEY=sk-", "ant-api03-1234567890abcdef"),
                "ANTHROPIC_API_KEY=[REDACTED]",
            ),
            (concat!("token=", "abc123", "456789"), "token=[REDACTED]"),
            ("secret=topsecretvalue", "secret=[REDACTED]"),
            ("password=hunter2password", "password=[REDACTED]"),
            (
                "postgres://alice:s3cr3tpass@db.local:5432/app",
                "postgres://alice:[REDACTED]@db.local:5432/app",
            ),
            (
                "wss://example.com/?ticket=secret123",
                "wss://example.com/?ticket=[REDACTED]",
            ),
            (
                "wss://wss-primary.slack.com/link/?ticket=secret123&app_id=A01234567",
                "wss://wss-primary.slack.com/link/?ticket=[REDACTED]&app_id=A01234567",
            ),
        ];
        for (input, want) in cases {
            assert_eq!(redact(input), want, "input: {input}");
            // Idempotent
            assert_eq!(redact(want), want, "idempotent: {want}");
        }
    }

    #[test]
    fn redact_preserves_normal_diagnostics_and_shell_vars() {
        for benign in [
            "Compiling cc-moss v0.3.14 (/work/project)",
            "token=null password=false secret=$MY_SECRET",
            "disk-usage: 42% free on /work",
            "status: running (effective=running, busy=false)",
        ] {
            assert_eq!(redact(benign), benign);
        }
    }

    #[test]
    fn redact_masks_pem_private_key_blocks() {
        let pem = concat!(
            "-----",
            "BEGIN RSA PRIVATE KEY-----\nMIIEpAIBAAKCAQEAsecretbody\n-----END RSA PRIVATE KEY-----"
        );
        let got = redact(pem);
        assert!(got.contains("[REDACTED]"), "{got}");
        assert!(!got.contains("secretbody"), "{got}");
    }

    #[test]
    fn sample_hook_errors_redacts_and_caps_lines() {
        let slot = Slot {
            slot_id: "01JSLOT0000000000000000001".into(),
            agent: "claude".into(),
            session_id: "sess-1111-2222".into(),
            session_ids: vec![],
            name: Some("api".into()),
            cwd: "/work".into(),
            pid: None,
            pid_start: None,
            tmux: None,
            status: crate::slot::Status::Running,
            end_reason: None,
            notes: Notes::default(),
            launch_args: vec![],
            transcript_path: None,
            busy: false,
            attention: None,
            last_prompt: None,
            restore_started_at_ms: None,
            role: None,
            created_at_ms: 0,
            last_active_at_ms: 0,
            ended_at_ms: None,
            archived_at_ms: None,
            archived_by: None,
            provider_started: None,
            provider_seen_keys: None,
            osc_state: None,
            osc_updated_at_ms: None,
            backend: crate::host::BackendKind::Tmux,
            host_handle: None,
            context_usage: None,
            stop_notify_muted: false,
        };
        let log = concat!(
            "\
2026-12-01T10:00:00Z session-start ok\n\
2026-12-01T10:00:01Z pre-tool-use error: auth failed Bearer tok_secret_999999\n\
2026-12-01T10:00:02Z stop error: sess-1111-2222 failed with sk-",
            "test-1234567890abcdef123456\n"
        );
        let sampled = sample_hook_errors(log, &slot, 5);
        assert_eq!(sampled.len(), 2, "{sampled:?}");
        assert!(sampled.iter().all(|l| !l.contains("tok_secret_999999")));
        assert!(sampled
            .iter()
            .all(|l| !l.contains(concat!("sk-", "test-1234567890abcdef123456"))));
        assert!(sampled.iter().all(|l| l.contains(REDACTED)));
    }

    #[test]
    fn clamp_lines_enforces_bounds() {
        assert_eq!(clamp_lines(0), MIN_LINES);
        assert_eq!(clamp_lines(30), 30);
        assert_eq!(clamp_lines(500), MAX_LINES);
    }
}
