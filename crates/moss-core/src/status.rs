//! Protocol-first activity status layer (`Hook > OSC 7501 > Heuristic`).
//!
//! Provides a unified [`ActivityState`], strict zero-dependency OSC 7501
//! sequence parsing with dual-layer control/BiDi rejection, a pure side-effect-free
//! precedence resolver, and a transcript heuristic adapter reusing
//! [`crate::transcript::latest_activity`] and [`crate::transcript::turn_open`].
//!
//! Intentionally decoupled from `crate::moss::progress::TurnPhase` (Moss/Slack
//! in-turn progress indicators).

use std::collections::HashSet;
use std::fmt;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::event::AttentionReason;
use crate::slot::{Slot, Status};
use crate::transcript::TranscriptActivity;

/// Maximum accepted byte length of an OSC 7501 escape sequence or raw payload.
pub const MAX_OSC7501_BYTES: usize = 1024;
/// Maximum accepted decoded byte length of an OSC 7501 `detail` / `message` field.
pub const MAX_OSC7501_DETAIL_BYTES: usize = 256;
/// Maximum number of `key=value` pairs allowed inside a single OSC 7501 payload.
pub const MAX_OSC7501_PAIRS: usize = 16;
/// Age threshold after which a `Hook::Working` signal is considered stale and
/// yields to newer OSC 7501 or heuristic evidence (120 seconds).
pub const STALE_HOOK_WORKING_MS: i64 = 120_000;
/// Maximum age for an OSC 7501 signal to remain fresh (300 seconds).
pub const OSC7501_MAX_AGE_MS: i64 = 300_000;
/// Maximum allowed forward clock skew for an OSC 7501 timestamp ahead of `now_ms` (30 seconds).
pub const OSC7501_MAX_FUTURE_SKEW_MS: i64 = 30_000;

/// Maximum encoded base64 length for `MAX_OSC7501_DETAIL_BYTES` (`ceil(256/3)*4`).
const MAX_OSC7501_B64_BYTES: usize = MAX_OSC7501_DETAIL_BYTES.div_ceil(3) * 4;
const MAX_OSC7501_KEY_BYTES: usize = 32;
const MAX_OSC7501_PROGRAM_BYTES: usize = 64;

/// Unified session activity state across CLI, Leader Agent, and terminal backends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivityState {
    Idle,
    Working,
    Blocked(AttentionReason),
    Done,
    Failed,
}

impl ActivityState {
    /// Wire-level state string (`"idle" | "working" | "blocked" | "done" | "failed"`).
    pub fn as_str(self) -> &'static str {
        match self {
            ActivityState::Idle => "idle",
            ActivityState::Working => "working",
            ActivityState::Blocked(_) => "blocked",
            ActivityState::Done => "done",
            ActivityState::Failed => "failed",
        }
    }

    /// The blocking reason when `self` is [`ActivityState::Blocked`].
    pub fn blocked_reason(self) -> Option<AttentionReason> {
        match self {
            ActivityState::Blocked(reason) => Some(reason),
            _ => None,
        }
    }

    /// Canonical SQLite `slots.osc_state` token:
    /// `"idle" | "working" | "blocked:permission" | "blocked:question" | "blocked:input" | "done" | "failed"`.
    pub fn as_db_str(self) -> &'static str {
        match self {
            ActivityState::Idle => "idle",
            ActivityState::Working => "working",
            ActivityState::Blocked(AttentionReason::Permission) => "blocked:permission",
            ActivityState::Blocked(AttentionReason::Question) => "blocked:question",
            ActivityState::Blocked(AttentionReason::Input) => "blocked:input",
            ActivityState::Done => "done",
            ActivityState::Failed => "failed",
        }
    }

    /// Parse a canonical SQLite `slots.osc_state` token.
    pub fn parse_db_str(raw: &str) -> Option<Self> {
        match raw {
            "idle" => Some(ActivityState::Idle),
            "working" => Some(ActivityState::Working),
            "blocked:permission" => Some(ActivityState::Blocked(AttentionReason::Permission)),
            "blocked:question" => Some(ActivityState::Blocked(AttentionReason::Question)),
            "blocked:input" => Some(ActivityState::Blocked(AttentionReason::Input)),
            "done" => Some(ActivityState::Done),
            "failed" => Some(ActivityState::Failed),
            _ => None,
        }
    }
}

/// Which evidence layer produced a [`ResolvedActivity`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StatusSource {
    Hook,
    Osc7501,
    Heuristic,
}

impl StatusSource {
    pub fn as_str(self) -> &'static str {
        match self {
            StatusSource::Hook => "hook",
            StatusSource::Osc7501 => "osc7501",
            StatusSource::Heuristic => "heuristic",
        }
    }
}

/// Resolved activity state plus its provenance layer.
///
/// Serializes as:
/// - `Idle`/`Working`/`Done`/`Failed`: `{"state":"working","source":"hook"}`
/// - `Blocked(Permission)`: `{"state":"blocked","reason":"permission","source":"hook"}`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResolvedActivity {
    pub state: ActivityState,
    pub source: StatusSource,
}

impl Serialize for ResolvedActivity {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        use serde::ser::SerializeMap;
        let len = if self.state.blocked_reason().is_some() {
            3
        } else {
            2
        };
        let mut map = serializer.serialize_map(Some(len))?;
        map.serialize_entry("state", self.state.as_str())?;
        if let Some(reason) = self.state.blocked_reason() {
            map.serialize_entry("reason", reason.as_str())?;
        }
        map.serialize_entry("source", &self.source)?;
        map.end()
    }
}

impl<'de> Deserialize<'de> for ResolvedActivity {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        struct Raw {
            state: String,
            reason: Option<String>,
            source: StatusSource,
        }
        let raw = Raw::deserialize(deserializer)?;
        let state = match raw.state.as_str() {
            "idle" if raw.reason.is_none() => ActivityState::Idle,
            "working" if raw.reason.is_none() => ActivityState::Working,
            "done" if raw.reason.is_none() => ActivityState::Done,
            "failed" if raw.reason.is_none() => ActivityState::Failed,
            "blocked" => {
                let reason = raw
                    .reason
                    .as_deref()
                    .and_then(AttentionReason::parse)
                    .ok_or_else(|| {
                        serde::de::Error::custom("blocked activity requires a valid reason")
                    })?;
                ActivityState::Blocked(reason)
            }
            _ => {
                return Err(serde::de::Error::custom(
                    "invalid activity state or unexpected reason",
                ))
            }
        };
        Ok(Self {
            state,
            source: raw.source,
        })
    }
}

/// Strictly validated result of parsing an OSC 7501 status sequence or payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedOsc7501 {
    pub state: ActivityState,
    pub detail: Option<String>,
    pub program: Option<String>,
}

/// Fail-closed validation errors for OSC 7501 parsing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OscParseError {
    TooLong,
    InvalidFraming,
    ControlCharacter,
    TooManyPairs,
    MalformedPair,
    InvalidKey,
    DuplicateKey,
    UnknownKey,
    MissingState,
    UnknownState,
    InvalidReason,
    InvalidValue,
    InvalidBase64,
    InvalidUtf8,
}

impl fmt::Display for OscParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let msg = match self {
            OscParseError::TooLong => "OSC 7501 sequence or field exceeds size limit",
            OscParseError::InvalidFraming => "OSC 7501 framing is missing or has trailing data",
            OscParseError::ControlCharacter => {
                "OSC 7501 contains forbidden control or BiDi character"
            }
            OscParseError::TooManyPairs => "OSC 7501 exceeds maximum key-value pairs",
            OscParseError::MalformedPair => {
                "OSC 7501 contains an empty or malformed key-value pair"
            }
            OscParseError::InvalidKey => "OSC 7501 key has invalid format",
            OscParseError::DuplicateKey => "OSC 7501 contains duplicate keys",
            OscParseError::UnknownKey => "OSC 7501 contains an unknown key",
            OscParseError::MissingState => "OSC 7501 payload is missing required `state` key",
            OscParseError::UnknownState => "OSC 7501 contains an unknown `state` value",
            OscParseError::InvalidReason => "OSC 7501 contains an invalid or incompatible `reason`",
            OscParseError::InvalidValue => "OSC 7501 contains an invalid field value",
            OscParseError::InvalidBase64 => "OSC 7501 contains malformed RFC 4648 base64",
            OscParseError::InvalidUtf8 => "OSC 7501 base64 payload is not valid UTF-8",
        };
        f.write_str(msg)
    }
}

impl std::error::Error for OscParseError {}

/// Parse a complete framed OSC 7501 escape sequence (`\x1b]7501;<payload>(\x07|\x1b\\)`).
pub fn parse_osc7501_sequence(raw: &str) -> Result<ParsedOsc7501, OscParseError> {
    if raw.len() > MAX_OSC7501_BYTES {
        return Err(OscParseError::TooLong);
    }
    let Some(rest) = raw.strip_prefix("\x1b]7501;") else {
        return Err(OscParseError::InvalidFraming);
    };
    let payload = if let Some(p) = rest.strip_suffix('\x07') {
        p
    } else if let Some(p) = rest.strip_suffix("\x1b\\") {
        p
    } else {
        return Err(OscParseError::InvalidFraming);
    };
    parse_osc7501_payload(payload)
}

/// Parse an unframed OSC 7501 `key=value;...` payload (e.g. from `rex events`).
pub fn parse_osc7501_payload(payload: &str) -> Result<ParsedOsc7501, OscParseError> {
    if payload.len() > MAX_OSC7501_BYTES {
        return Err(OscParseError::TooLong);
    }
    if payload.is_empty() {
        return Err(OscParseError::MissingState);
    }
    if payload.chars().any(is_forbidden_control_or_bidi) {
        return Err(OscParseError::ControlCharacter);
    }

    let segments: Vec<&str> = payload.split(';').collect();
    if segments.len() > MAX_OSC7501_PAIRS {
        return Err(OscParseError::TooManyPairs);
    }

    let mut seen = HashSet::new();
    let mut raw_state: Option<&str> = None;
    let mut raw_reason: Option<AttentionReason> = None;
    let mut detail: Option<String> = None;
    let mut program: Option<String> = None;

    for segment in segments {
        if segment.is_empty() {
            return Err(OscParseError::MalformedPair);
        }
        let Some((key, val)) = segment.split_once('=') else {
            return Err(OscParseError::MalformedPair);
        };
        if !is_valid_key(key) {
            return Err(OscParseError::InvalidKey);
        }
        if !seen.insert(key) {
            return Err(OscParseError::DuplicateKey);
        }

        match key {
            "v" => {
                if val != "1" {
                    return Err(OscParseError::InvalidValue);
                }
            }
            "state" => {
                raw_state = Some(val);
            }
            "reason" => {
                let parsed = AttentionReason::parse(val).ok_or(OscParseError::InvalidReason)?;
                raw_reason = Some(parsed);
            }
            "detail" | "message" => {
                if detail.is_some() {
                    return Err(OscParseError::DuplicateKey);
                }
                if val.is_empty() {
                    return Err(OscParseError::InvalidValue);
                }
                if val.len() > MAX_OSC7501_DETAIL_BYTES {
                    return Err(OscParseError::TooLong);
                }
                detail = Some(val.to_string());
            }
            "detail_b64" | "message_b64" => {
                if detail.is_some() {
                    return Err(OscParseError::DuplicateKey);
                }
                let decoded = decode_osc_detail_b64(val)?;
                detail = Some(decoded);
            }
            "program" => {
                if !is_valid_program(val) {
                    return Err(OscParseError::InvalidValue);
                }
                program = Some(val.to_string());
            }
            _ => return Err(OscParseError::UnknownKey),
        }
    }

    let state_token = raw_state.ok_or(OscParseError::MissingState)?;
    let state = resolve_osc_state(state_token, raw_reason)?;

    Ok(ParsedOsc7501 {
        state,
        detail,
        program,
    })
}

fn is_forbidden_control_or_bidi(c: char) -> bool {
    // `char::is_control` covers C0 (U+0000..=U+001F), DEL (U+007F), and C1 (U+0080..=U+009F).
    // Also reject Unicode line/paragraph separators (U+2028..=U+2029) and BiDi controls
    // (ALM, LRM, RLM, embeddings/overrides U+202A..=U+202E, isolates U+2066..=U+2069).
    c.is_control()
        || matches!(
            c,
            '\u{061C}'
                | '\u{200E}'
                | '\u{200F}'
                | '\u{2028}'..='\u{2029}'
                | '\u{202A}'..='\u{202E}'
                | '\u{2066}'..='\u{2069}'
        )
}

fn is_valid_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= MAX_OSC7501_KEY_BYTES
        && key
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

fn is_valid_program(val: &str) -> bool {
    !val.is_empty()
        && val.len() <= MAX_OSC7501_PROGRAM_BYTES
        && val.bytes().all(|b| {
            b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'/' | b':' | b'+' | b'@')
        })
}

fn resolve_osc_state(
    raw_state: &str,
    raw_reason: Option<AttentionReason>,
) -> Result<ActivityState, OscParseError> {
    match raw_state {
        "idle" | "waiting" | "ready" => {
            if raw_reason.is_some() {
                return Err(OscParseError::InvalidReason);
            }
            Ok(ActivityState::Idle)
        }
        "working" | "busy" | "running" | "thinking" => {
            if raw_reason.is_some() {
                return Err(OscParseError::InvalidReason);
            }
            Ok(ActivityState::Working)
        }
        "blocked" => Ok(ActivityState::Blocked(
            raw_reason.unwrap_or(AttentionReason::Input),
        )),
        "permission" => match raw_reason {
            None | Some(AttentionReason::Permission) => {
                Ok(ActivityState::Blocked(AttentionReason::Permission))
            }
            Some(_) => Err(OscParseError::InvalidReason),
        },
        "question" => match raw_reason {
            None | Some(AttentionReason::Question) => {
                Ok(ActivityState::Blocked(AttentionReason::Question))
            }
            Some(_) => Err(OscParseError::InvalidReason),
        },
        "input" => match raw_reason {
            None | Some(AttentionReason::Input) => {
                Ok(ActivityState::Blocked(AttentionReason::Input))
            }
            Some(_) => Err(OscParseError::InvalidReason),
        },
        "done" | "completed" | "finished" => {
            if raw_reason.is_some() {
                return Err(OscParseError::InvalidReason);
            }
            Ok(ActivityState::Done)
        }
        "failed" | "error" => {
            if raw_reason.is_some() {
                return Err(OscParseError::InvalidReason);
            }
            Ok(ActivityState::Failed)
        }
        _ => Err(OscParseError::UnknownState),
    }
}

fn decode_osc_detail_b64(encoded: &str) -> Result<String, OscParseError> {
    if encoded.is_empty() {
        return Err(OscParseError::InvalidBase64);
    }
    if encoded.len() > MAX_OSC7501_B64_BYTES {
        return Err(OscParseError::TooLong);
    }
    let bytes = decode_rfc4648_base64(encoded)?;
    if bytes.len() > MAX_OSC7501_DETAIL_BYTES {
        return Err(OscParseError::TooLong);
    }
    let text = String::from_utf8(bytes).map_err(|_| OscParseError::InvalidUtf8)?;
    if text.chars().any(is_forbidden_control_or_bidi) {
        return Err(OscParseError::ControlCharacter);
    }
    Ok(text)
}

/// Strict RFC 4648 standard-alphabet base64 decoder with canonical padding checks.
fn decode_rfc4648_base64(input: &str) -> Result<Vec<u8>, OscParseError> {
    let bytes = input.as_bytes();
    let (chunks, remainder) = bytes.as_chunks::<4>();
    if chunks.is_empty() || !remainder.is_empty() {
        return Err(OscParseError::InvalidBase64);
    }

    let mut out = Vec::with_capacity(chunks.len() * 3);
    let total_chunks = chunks.len();

    for (idx, chunk) in chunks.iter().enumerate() {
        let is_last = idx + 1 == total_chunks;
        let a = b64_val(chunk[0]).ok_or(OscParseError::InvalidBase64)?;
        let b = b64_val(chunk[1]).ok_or(OscParseError::InvalidBase64)?;

        match (chunk[2], chunk[3]) {
            (b'=', b'=') => {
                if !is_last || (b & 0x0F) != 0 {
                    return Err(OscParseError::InvalidBase64);
                }
                out.push((a << 2) | (b >> 4));
            }
            (c_byte, b'=') => {
                if !is_last {
                    return Err(OscParseError::InvalidBase64);
                }
                let c = b64_val(c_byte).ok_or(OscParseError::InvalidBase64)?;
                if (c & 0x03) != 0 {
                    return Err(OscParseError::InvalidBase64);
                }
                out.push((a << 2) | (b >> 4));
                out.push((b << 4) | (c >> 2));
            }
            (b'=', _) => {
                return Err(OscParseError::InvalidBase64);
            }
            (c_byte, d_byte) => {
                let c = b64_val(c_byte).ok_or(OscParseError::InvalidBase64)?;
                let d = b64_val(d_byte).ok_or(OscParseError::InvalidBase64)?;
                out.push((a << 2) | (b >> 4));
                out.push((b << 4) | (c >> 2));
                out.push((c << 6) | d);
            }
        }
    }

    Ok(out)
}

fn b64_val(byte: u8) -> Option<u8> {
    match byte {
        b'A'..=b'Z' => Some(byte - b'A'),
        b'a'..=b'z' => Some(byte - b'a' + 26),
        b'0'..=b'9' => Some(byte - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

/// Signal originating from explicit agent lifecycle hooks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookSignal {
    Blocked(AttentionReason),
    Working { updated_at_ms: i64 },
    Idle { updated_at_ms: i64 },
}

/// Signal originating from a validated OSC 7501 terminal sequence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OscSignal {
    pub state: ActivityState,
    pub updated_at_ms: i64,
}

/// Pure input snapshot for [`resolve`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolveInput {
    pub lifecycle: Status,
    pub end_reason: Option<String>,
    /// Whether the session ended intentionally (e.g., user-initiated exit).
    /// Reserved per contract for future non-running (`Done`/`Failed`) refinements.
    pub ended_on_purpose: bool,
    pub hook: Option<HookSignal>,
    pub osc7501: Option<OscSignal>,
    pub heuristic: Option<ActivityState>,
    pub now_ms: i64,
}

/// Whether an OSC 7501 timestamp falls within the fresh window around `now_ms`:
/// at most [`OSC7501_MAX_AGE_MS`] in the past and at most [`OSC7501_MAX_FUTURE_SKEW_MS`]
/// ahead of `now_ms`.
///
/// Tolerates small cross-process millisecond jitter while rejecting far-future
/// timestamps (or large backward clock jumps) that would otherwise pin state.
pub fn is_fresh_osc(osc_ts: i64, now_ms: i64) -> bool {
    let age = now_ms.saturating_sub(osc_ts);
    (-OSC7501_MAX_FUTURE_SKEW_MS..=OSC7501_MAX_AGE_MS).contains(&age)
}

/// Pure, side-effect-free resolver implementing `Hook > Osc7501 > Heuristic`
/// plus stale `Hook::Working` demotion.
pub fn resolve(input: &ResolveInput) -> ResolvedActivity {
    match input.lifecycle {
        Status::Closed => {
            let source = if input.end_reason.as_deref() == Some("process-gone") {
                StatusSource::Heuristic
            } else {
                StatusSource::Hook
            };
            return ResolvedActivity {
                state: ActivityState::Done,
                source,
            };
        }
        Status::Interrupted => {
            let source = match input.end_reason.as_deref() {
                None | Some("process-gone") => StatusSource::Heuristic,
                Some(_) => StatusSource::Hook,
            };
            return ResolvedActivity {
                state: ActivityState::Failed,
                source,
            };
        }
        Status::Running => {}
    }

    let fresh_osc = input
        .osc7501
        .filter(|o| is_fresh_osc(o.updated_at_ms, input.now_ms));

    match input.hook {
        Some(HookSignal::Blocked(reason)) => ResolvedActivity {
            state: ActivityState::Blocked(reason),
            source: StatusSource::Hook,
        },
        Some(HookSignal::Working { updated_at_ms }) => {
            if input.now_ms.saturating_sub(updated_at_ms) < STALE_HOOK_WORKING_MS {
                ResolvedActivity {
                    state: ActivityState::Working,
                    source: StatusSource::Hook,
                }
            } else if let Some(osc) = fresh_osc.filter(|o| o.updated_at_ms > updated_at_ms) {
                ResolvedActivity {
                    state: osc.state,
                    source: StatusSource::Osc7501,
                }
            } else if let Some(h) = input.heuristic {
                ResolvedActivity {
                    state: h,
                    source: StatusSource::Heuristic,
                }
            } else {
                ResolvedActivity {
                    state: ActivityState::Working,
                    source: StatusSource::Hook,
                }
            }
        }
        Some(HookSignal::Idle { updated_at_ms }) => {
            if let Some(osc) = fresh_osc.filter(|o| o.updated_at_ms > updated_at_ms) {
                ResolvedActivity {
                    state: osc.state,
                    source: StatusSource::Osc7501,
                }
            } else {
                ResolvedActivity {
                    state: ActivityState::Idle,
                    source: StatusSource::Hook,
                }
            }
        }
        None => {
            if let Some(osc) = fresh_osc {
                ResolvedActivity {
                    state: osc.state,
                    source: StatusSource::Osc7501,
                }
            } else if let Some(h) = input.heuristic {
                ResolvedActivity {
                    state: h,
                    source: StatusSource::Heuristic,
                }
            } else {
                ResolvedActivity {
                    state: ActivityState::Idle,
                    source: StatusSource::Heuristic,
                }
            }
        }
    }
}

fn slot_osc_signal(slot: &Slot) -> Option<OscSignal> {
    let state = slot
        .osc_state
        .as_deref()
        .and_then(ActivityState::parse_db_str)?;
    let updated_at_ms = slot.osc_updated_at_ms?;
    Some(OscSignal {
        state,
        updated_at_ms,
    })
}

/// Whether `slot` needs a heuristic transcript read before calling [`resolve_slot`].
/// Avoids disk I/O for non-running slots and fresh active Hook signals.
pub fn needs_heuristic(slot: &Slot, lifecycle: Status, now_ms: i64) -> bool {
    if lifecycle != Status::Running {
        return false;
    }
    if slot.transcript_path.as_deref().is_none_or(str::is_empty) {
        return false;
    }
    if slot.attention.as_deref().is_some_and(|s| !s.is_empty()) {
        return false;
    }
    let newer_fresh_osc = slot_osc_signal(slot).is_some_and(|o| {
        is_fresh_osc(o.updated_at_ms, now_ms) && o.updated_at_ms > slot.last_active_at_ms
    });
    if slot.busy {
        if now_ms.saturating_sub(slot.last_active_at_ms) < STALE_HOOK_WORKING_MS {
            return false;
        }
        return !newer_fresh_osc;
    }
    !newer_fresh_osc
}

/// Convenience adapter resolving a [`Slot`] with an optional precomputed heuristic.
pub fn resolve_slot(
    slot: &Slot,
    lifecycle: Status,
    heuristic: Option<ActivityState>,
    now_ms: i64,
) -> ResolvedActivity {
    let hook = if lifecycle != Status::Running {
        None
    } else if let Some(raw_attention) = slot.attention.as_deref().filter(|s| !s.is_empty()) {
        let reason = AttentionReason::parse(raw_attention).unwrap_or(AttentionReason::Input);
        Some(HookSignal::Blocked(reason))
    } else if slot.busy {
        Some(HookSignal::Working {
            updated_at_ms: slot.last_active_at_ms,
        })
    } else if matches!(
        heuristic,
        None | Some(ActivityState::Idle | ActivityState::Done)
    ) {
        Some(HookSignal::Idle {
            updated_at_ms: slot.last_active_at_ms,
        })
    } else {
        None
    };

    let osc7501 = if hook.is_none() {
        slot_osc_signal(slot).filter(|o| o.updated_at_ms > slot.last_active_at_ms)
    } else {
        slot_osc_signal(slot)
    };

    let input = ResolveInput {
        lifecycle,
        end_reason: slot.end_reason.clone(),
        ended_on_purpose: slot.ended_on_purpose(),
        hook,
        osc7501,
        heuristic,
        now_ms,
    };
    resolve(&input)
}

/// Heuristic layer reusing [`crate::transcript::latest_activity`] and
/// [`crate::transcript::turn_open`].
pub fn heuristic_from_transcript(path: &Path) -> Option<ActivityState> {
    match crate::transcript::latest_activity(path)? {
        TranscriptActivity::Thinking | TranscriptActivity::Tool(_) => {
            if crate::transcript::turn_open(path) == Some(false) {
                Some(ActivityState::Idle)
            } else {
                Some(ActivityState::Working)
            }
        }
        TranscriptActivity::Error(_) => Some(ActivityState::Failed),
        TranscriptActivity::Done => Some(ActivityState::Idle),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::slot::Notes;

    fn encode_b64(raw: &[u8]) -> String {
        const TABLE: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::with_capacity(raw.len().div_ceil(3) * 4);
        for chunk in raw.chunks(3) {
            let b0 = chunk[0];
            let b1 = *chunk.get(1).unwrap_or(&0);
            let b2 = *chunk.get(2).unwrap_or(&0);
            out.push(TABLE[(b0 >> 2) as usize] as char);
            out.push(TABLE[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
            if chunk.len() > 1 {
                out.push(TABLE[(((b1 & 0x0F) << 2) | (b2 >> 6)) as usize] as char);
            } else {
                out.push('=');
            }
            if chunk.len() > 2 {
                out.push(TABLE[(b2 & 0x3F) as usize] as char);
            } else {
                out.push('=');
            }
        }
        out
    }

    fn test_slot(status: Status) -> Slot {
        Slot {
            slot_id: "01JSTATUS00000000000000001".into(),
            agent: "claude".into(),
            session_id: "sess-status-1".into(),
            session_ids: vec!["sess-status-1".into()],
            name: Some("worker".into()),
            cwd: "/work/demo".into(),
            pid: Some(4242),
            pid_start: None,
            tmux: None,
            status,
            end_reason: None,
            notes: Notes::default(),
            launch_args: vec![],
            transcript_path: None,
            busy: false,
            attention: None,
            last_prompt: None,
            restore_started_at_ms: None,
            role: None,
            created_at_ms: 1_000,
            last_active_at_ms: 10_000,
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
        }
    }

    #[test]
    fn osc7501_parses_valid_framed_and_payload_variants() {
        // Framed BEL and ST terminators + state aliases.
        let cases: &[(&str, ActivityState)] = &[
            ("\x1b]7501;v=1;state=idle\x07", ActivityState::Idle),
            ("\x1b]7501;state=waiting\x1b\\", ActivityState::Idle),
            ("\x1b]7501;state=ready\x07", ActivityState::Idle),
            ("\x1b]7501;state=working\x07", ActivityState::Working),
            ("\x1b]7501;state=busy\x1b\\", ActivityState::Working),
            ("\x1b]7501;state=running\x07", ActivityState::Working),
            ("\x1b]7501;state=thinking\x1b\\", ActivityState::Working),
            (
                "\x1b]7501;state=blocked;reason=permission\x07",
                ActivityState::Blocked(AttentionReason::Permission),
            ),
            (
                "\x1b]7501;state=blocked;reason=question\x1b\\",
                ActivityState::Blocked(AttentionReason::Question),
            ),
            (
                "\x1b]7501;state=blocked;reason=input\x07",
                ActivityState::Blocked(AttentionReason::Input),
            ),
            (
                "\x1b]7501;state=blocked\x07",
                ActivityState::Blocked(AttentionReason::Input),
            ),
            (
                "\x1b]7501;state=permission\x07",
                ActivityState::Blocked(AttentionReason::Permission),
            ),
            (
                "\x1b]7501;state=question\x1b\\",
                ActivityState::Blocked(AttentionReason::Question),
            ),
            (
                "\x1b]7501;state=input\x07",
                ActivityState::Blocked(AttentionReason::Input),
            ),
            ("\x1b]7501;state=done\x07", ActivityState::Done),
            ("\x1b]7501;state=completed\x1b\\", ActivityState::Done),
            ("\x1b]7501;state=finished\x07", ActivityState::Done),
            ("\x1b]7501;state=failed\x07", ActivityState::Failed),
            ("\x1b]7501;state=error\x1b\\", ActivityState::Failed),
        ];
        for (seq, want) in cases {
            let parsed = parse_osc7501_sequence(seq).unwrap_or_else(|e| {
                panic!("expected valid OSC 7501 `{seq:?}`, got error {e:?}");
            });
            assert_eq!(parsed.state, *want, "sequence: {seq:?}");
        }

        // Plain detail + program + version.
        let plain = parse_osc7501_payload(
            "v=1;state=working;detail=Running cargo test;program=claude-code",
        )
        .unwrap();
        assert_eq!(
            plain,
            ParsedOsc7501 {
                state: ActivityState::Working,
                detail: Some("Running cargo test".into()),
                program: Some("claude-code".into()),
            }
        );

        // Base64 UTF-8 detail with Chinese characters, spaces, and `=` padding.
        let zh_msg = "等待审批：执行 cargo test";
        let b64 = encode_b64(zh_msg.as_bytes());
        let seq = format!(
            "\x1b]7501;v=1;state=blocked;reason=permission;detail_b64={b64};program=claude\x1b\\"
        );
        let parsed = parse_osc7501_sequence(&seq).unwrap();
        assert_eq!(
            parsed,
            ParsedOsc7501 {
                state: ActivityState::Blocked(AttentionReason::Permission),
                detail: Some(zh_msg.into()),
                program: Some("claude".into()),
            }
        );

        // message_b64 with all padding lengths (0, 1, 2 `=` chars).
        for sample in ["abc", "ab", "a", "完成 100%"] {
            let payload = format!("state=done;message_b64={}", encode_b64(sample.as_bytes()));
            let p = parse_osc7501_payload(&payload).unwrap();
            assert_eq!(p.detail.as_deref(), Some(sample));
        }

        // Exact 256-byte decoded detail succeeds.
        let max_detail = "x".repeat(MAX_OSC7501_DETAIL_BYTES);
        let max_payload = format!(
            "state=working;detail_b64={}",
            encode_b64(max_detail.as_bytes())
        );
        let parsed = parse_osc7501_payload(&max_payload).unwrap();
        assert_eq!(parsed.detail.as_deref(), Some(max_detail.as_str()));

        // Canonical DB string roundtrip for every ActivityState variant.
        for state in [
            ActivityState::Idle,
            ActivityState::Working,
            ActivityState::Blocked(AttentionReason::Permission),
            ActivityState::Blocked(AttentionReason::Question),
            ActivityState::Blocked(AttentionReason::Input),
            ActivityState::Done,
            ActivityState::Failed,
        ] {
            assert_eq!(ActivityState::parse_db_str(state.as_db_str()), Some(state));
        }
        assert_eq!(ActivityState::parse_db_str("blocked"), None);
        assert_eq!(ActivityState::parse_db_str("unknown"), None);
    }

    #[test]
    fn osc7501_rejects_malformed_and_control_injection() {
        // 1. Over-length sequences & payloads (> 1024 bytes).
        let huge_payload = format!("state=working;detail={}", "a".repeat(MAX_OSC7501_BYTES));
        assert_eq!(
            parse_osc7501_payload(&huge_payload),
            Err(OscParseError::TooLong)
        );
        let huge_seq = format!("\x1b]7501;state=working;detail={}\x07", "a".repeat(1025));
        assert_eq!(
            parse_osc7501_sequence(&huge_seq),
            Err(OscParseError::TooLong)
        );
        // Framed total length exactly 1025 bytes.
        let seq_1025 = format!(
            "\x1b]7501;state=working;detail={}\x07",
            "a".repeat(1025 - "\x1b]7501;state=working;detail=\x07".len())
        );
        assert_eq!(seq_1025.len(), 1025);
        assert_eq!(
            parse_osc7501_sequence(&seq_1025),
            Err(OscParseError::TooLong)
        );

        // 2. Framing errors: wrong prefix, missing terminator, half ST, trailing garbage.
        for bad_frame in [
            "state=idle\x07",
            "\x1b]7502;state=idle\x07",
            "\x1b]7501;state=idle",
            "\x1b]7501;state=idle\x1b",
            "\x1b]7501;state=idle\x07trailing",
            "\x1b]7501;state=idle\x1b\\trailing",
        ] {
            assert_eq!(
                parse_osc7501_sequence(bad_frame),
                Err(OscParseError::InvalidFraming),
                "bad frame: {bad_frame:?}"
            );
        }

        // 2b. Concatenated / double-framed OSC sequences rejected (contain inner BEL/ESC controls).
        for concatenated in [
            "\x1b]7501;state=idle\x07\x1b]7501;state=working\x07",
            "\x1b]7501;state=idle\x1b\\\x1b]7501;state=working\x1b\\",
            "\x1b]7501;state=idle\x07\x1b]0;spoof\x07",
            "\x1b]7501;state=idle\x07\x1b]7501;state=working\x1b\\",
        ] {
            assert_eq!(
                parse_osc7501_sequence(concatenated),
                Err(OscParseError::ControlCharacter),
                "concatenated frame: {concatenated:?}"
            );
        }

        // 3. Raw control characters (C0, DEL, C1), Unicode line/paragraph separators, & BiDi controls.
        for bad_char in [
            '\x1b', '\x07', '\x00', '\n', '\r', '\t', '\x7f', '\u{0085}', '\u{009b}', '\u{061c}',
            '\u{200e}', '\u{200f}', '\u{2028}', '\u{2029}', '\u{202a}', '\u{202e}', '\u{2066}',
            '\u{2069}',
        ] {
            let payload = format!("state=working;detail=hi{bad_char}there");
            assert_eq!(
                parse_osc7501_payload(&payload),
                Err(OscParseError::ControlCharacter),
                "bad char: U+{:04X}",
                bad_char as u32
            );
        }

        // 4. Structural errors: empty payload, empty segments, missing `=`, bad keys, duplicates, unknown keys, >16 pairs.
        assert_eq!(parse_osc7501_payload(""), Err(OscParseError::MissingState));
        assert_eq!(
            parse_osc7501_sequence("\x1b]7501;\x07"),
            Err(OscParseError::MissingState)
        );
        for malformed in [
            "state=idle;",
            ";state=idle",
            "state=idle;;v=1",
            "state",
            "state=idle;noval",
        ] {
            assert_eq!(
                parse_osc7501_payload(malformed),
                Err(OscParseError::MalformedPair),
                "malformed: {malformed:?}"
            );
        }
        let long_key = format!("{}=1;state=idle", "k".repeat(33));
        for bad_key in [
            "=idle",
            "State=idle",
            "bad key=1",
            "a.b=1",
            long_key.as_str(),
        ] {
            assert_eq!(
                parse_osc7501_payload(bad_key),
                Err(OscParseError::InvalidKey),
                "bad key: {bad_key:?}"
            );
        }
        assert_eq!(
            parse_osc7501_payload("state=idle;state=working"),
            Err(OscParseError::DuplicateKey)
        );
        assert_eq!(
            parse_osc7501_payload("state=working;detail=a;detail_b64=YQ=="),
            Err(OscParseError::DuplicateKey)
        );
        assert_eq!(
            parse_osc7501_payload("state=working;evil_key=1"),
            Err(OscParseError::UnknownKey)
        );
        let too_many_pairs = (0..17)
            .map(|i| format!("k{i}=1"))
            .collect::<Vec<_>>()
            .join(";");
        assert_eq!(
            parse_osc7501_payload(&too_many_pairs),
            Err(OscParseError::TooManyPairs)
        );

        // 5. Missing/unknown state & invalid/mismatched reason & invalid values.
        assert_eq!(
            parse_osc7501_payload("v=1;program=claude"),
            Err(OscParseError::MissingState)
        );
        assert_eq!(
            parse_osc7501_payload("state=sleeping"),
            Err(OscParseError::UnknownState)
        );
        assert_eq!(
            parse_osc7501_payload("state=blocked;reason=bogus"),
            Err(OscParseError::InvalidReason)
        );
        assert_eq!(
            parse_osc7501_payload("state=working;reason=permission"),
            Err(OscParseError::InvalidReason)
        );
        assert_eq!(
            parse_osc7501_payload("state=permission;reason=question"),
            Err(OscParseError::InvalidReason)
        );
        assert_eq!(
            parse_osc7501_payload("v=2;state=idle"),
            Err(OscParseError::InvalidValue)
        );
        assert_eq!(
            parse_osc7501_payload("state=idle;program="),
            Err(OscParseError::InvalidValue)
        );
        assert_eq!(
            parse_osc7501_payload("state=idle;program=bad space"),
            Err(OscParseError::InvalidValue)
        );
        assert_eq!(
            parse_osc7501_payload("state=idle;detail="),
            Err(OscParseError::InvalidValue)
        );

        // 6. Malformed RFC 4648 base64: non-multiple of 4, URL-safe chars, invalid `=`, non-canonical pad bits.
        for bad_b64 in [
            "", "abc", "ab_=", "ab-=", "a=aa", "===a", "a===", "AA=A",
            "AB==",     // non-zero trailing pad bits (0x01 & 0x0F != 0)
            "AAB=",     // non-zero trailing pad bits (0x01 & 0x03 != 0)
            "YQ==YQ==", // padding in non-final quantum
        ] {
            let payload = format!("state=working;detail_b64={bad_b64}");
            assert_eq!(
                parse_osc7501_payload(&payload),
                Err(OscParseError::InvalidBase64),
                "bad b64: {bad_b64:?}"
            );
        }

        // 7. Base64-smuggled control/escape/line-separator/BiDi sequences rejected after decoding.
        for smuggled in [
            "\x1b[31mred\x1b[0m",
            "\x1b]0;pwn\x07",
            "hello\x07world",
            "null\x00byte",
            "line1\nline2",
            "cr\rspoof",
            "tab\tchar",
            "del\x7fchar",
            "c1\u{009b}csi",
            "alm\u{061c}spoof",
            "lrm\u{200e}spoof",
            "rlm\u{200f}spoof",
            "lsep\u{2028}break",
            "psep\u{2029}break",
            "lre\u{202a}spoof",
            "bidi\u{202e}spoof",
            "lri\u{2066}spoof",
            "pdi\u{2069}spoof",
        ] {
            let payload = format!(
                "state=working;detail_b64={}",
                encode_b64(smuggled.as_bytes())
            );
            assert_eq!(
                parse_osc7501_payload(&payload),
                Err(OscParseError::ControlCharacter),
                "smuggled: {smuggled:?}"
            );
        }

        // 8. Base64 decoding to invalid UTF-8 rejected.
        let invalid_utf8 = format!(
            "state=working;detail_b64={}",
            encode_b64(&[0xFF, 0xFE, 0xFD])
        );
        assert_eq!(
            parse_osc7501_payload(&invalid_utf8),
            Err(OscParseError::InvalidUtf8)
        );

        // 9. Detail length > 256 bytes rejected (plain and base64).
        let over_plain = format!(
            "state=working;detail={}",
            "a".repeat(MAX_OSC7501_DETAIL_BYTES + 1)
        );
        assert_eq!(
            parse_osc7501_payload(&over_plain),
            Err(OscParseError::TooLong)
        );
        let over_b64 = format!(
            "state=working;detail_b64={}",
            encode_b64(&vec![b'a'; MAX_OSC7501_DETAIL_BYTES + 1])
        );
        assert_eq!(
            parse_osc7501_payload(&over_b64),
            Err(OscParseError::TooLong)
        );
    }

    #[test]
    fn resolve_priority_matrix() {
        let now = 1_000_000;

        // 1. Hook::Blocked unconditionally beats Osc7501::Working and Heuristic::Idle.
        let r = resolve(&ResolveInput {
            lifecycle: Status::Running,
            end_reason: None,
            ended_on_purpose: false,
            hook: Some(HookSignal::Blocked(AttentionReason::Permission)),
            osc7501: Some(OscSignal {
                state: ActivityState::Working,
                updated_at_ms: now - 100,
            }),
            heuristic: Some(ActivityState::Idle),
            now_ms: now,
        });
        assert_eq!(
            r,
            ResolvedActivity {
                state: ActivityState::Blocked(AttentionReason::Permission),
                source: StatusSource::Hook,
            }
        );

        // 2. Fresh Hook::Working beats newer Osc7501::Idle and Heuristic::Idle.
        let r = resolve(&ResolveInput {
            lifecycle: Status::Running,
            end_reason: None,
            ended_on_purpose: false,
            hook: Some(HookSignal::Working {
                updated_at_ms: now - 5_000,
            }),
            osc7501: Some(OscSignal {
                state: ActivityState::Idle,
                updated_at_ms: now - 100,
            }),
            heuristic: Some(ActivityState::Idle),
            now_ms: now,
        });
        assert_eq!(
            r,
            ResolvedActivity {
                state: ActivityState::Working,
                source: StatusSource::Hook,
            }
        );

        // 3. Hook::Idle beats older or equal-timestamp Osc7501::Working and Heuristic::Working.
        for osc_ts in [now - 10_000, now - 5_000] {
            let r = resolve(&ResolveInput {
                lifecycle: Status::Running,
                end_reason: None,
                ended_on_purpose: false,
                hook: Some(HookSignal::Idle {
                    updated_at_ms: now - 5_000,
                }),
                osc7501: Some(OscSignal {
                    state: ActivityState::Working,
                    updated_at_ms: osc_ts,
                }),
                heuristic: Some(ActivityState::Working),
                now_ms: now,
            });
            assert_eq!(
                r,
                ResolvedActivity {
                    state: ActivityState::Idle,
                    source: StatusSource::Hook,
                }
            );
        }

        // 4. Hook::Idle yields to strictly newer fresh Osc7501.
        for osc_state in [
            ActivityState::Working,
            ActivityState::Blocked(AttentionReason::Question),
            ActivityState::Done,
            ActivityState::Failed,
        ] {
            let r = resolve(&ResolveInput {
                lifecycle: Status::Running,
                end_reason: None,
                ended_on_purpose: false,
                hook: Some(HookSignal::Idle {
                    updated_at_ms: now - 5_000,
                }),
                osc7501: Some(OscSignal {
                    state: osc_state,
                    updated_at_ms: now - 4_999,
                }),
                heuristic: Some(ActivityState::Idle),
                now_ms: now,
            });
            assert_eq!(
                r,
                ResolvedActivity {
                    state: osc_state,
                    source: StatusSource::Osc7501,
                }
            );
        }

        // 5. Fresh Osc7501 (boundary == OSC7501_MAX_AGE_MS) beats Heuristic when no Hook.
        let r = resolve(&ResolveInput {
            lifecycle: Status::Running,
            end_reason: None,
            ended_on_purpose: false,
            hook: None,
            osc7501: Some(OscSignal {
                state: ActivityState::Working,
                updated_at_ms: now - OSC7501_MAX_AGE_MS,
            }),
            heuristic: Some(ActivityState::Idle),
            now_ms: now,
        });
        assert_eq!(
            r,
            ResolvedActivity {
                state: ActivityState::Working,
                source: StatusSource::Osc7501,
            }
        );

        // 6. Expired Osc7501 (age > OSC7501_MAX_AGE_MS) is ignored and falls back to Heuristic.
        let r = resolve(&ResolveInput {
            lifecycle: Status::Running,
            end_reason: None,
            ended_on_purpose: false,
            hook: None,
            osc7501: Some(OscSignal {
                state: ActivityState::Working,
                updated_at_ms: now - OSC7501_MAX_AGE_MS - 1,
            }),
            heuristic: Some(ActivityState::Failed),
            now_ms: now,
        });
        assert_eq!(
            r,
            ResolvedActivity {
                state: ActivityState::Failed,
                source: StatusSource::Heuristic,
            }
        );

        // 7. No signals at all defaults to Idle (Heuristic).
        let r = resolve(&ResolveInput {
            lifecycle: Status::Running,
            end_reason: None,
            ended_on_purpose: false,
            hook: None,
            osc7501: None,
            heuristic: None,
            now_ms: now,
        });
        assert_eq!(
            r,
            ResolvedActivity {
                state: ActivityState::Idle,
                source: StatusSource::Heuristic,
            }
        );

        // 8. Non-running lifecycles override residual Hook::Working and Osc7501::Working.
        let closed_hook = resolve(&ResolveInput {
            lifecycle: Status::Closed,
            end_reason: Some("prompt_input_exit".into()),
            ended_on_purpose: true,
            hook: Some(HookSignal::Working { updated_at_ms: now }),
            osc7501: Some(OscSignal {
                state: ActivityState::Working,
                updated_at_ms: now,
            }),
            heuristic: Some(ActivityState::Working),
            now_ms: now,
        });
        assert_eq!(
            closed_hook,
            ResolvedActivity {
                state: ActivityState::Done,
                source: StatusSource::Hook,
            }
        );

        let closed_heuristic = resolve(&ResolveInput {
            lifecycle: Status::Closed,
            end_reason: Some("process-gone".into()),
            ended_on_purpose: false,
            hook: None,
            osc7501: None,
            heuristic: None,
            now_ms: now,
        });
        assert_eq!(
            closed_heuristic,
            ResolvedActivity {
                state: ActivityState::Done,
                source: StatusSource::Heuristic,
            }
        );

        let interrupted_no_reason = resolve(&ResolveInput {
            lifecycle: Status::Interrupted,
            end_reason: None,
            ended_on_purpose: false,
            hook: Some(HookSignal::Working { updated_at_ms: now }),
            osc7501: Some(OscSignal {
                state: ActivityState::Working,
                updated_at_ms: now,
            }),
            heuristic: Some(ActivityState::Working),
            now_ms: now,
        });
        assert_eq!(
            interrupted_no_reason,
            ResolvedActivity {
                state: ActivityState::Failed,
                source: StatusSource::Heuristic,
            }
        );

        let interrupted_process_gone = resolve(&ResolveInput {
            lifecycle: Status::Interrupted,
            end_reason: Some("process-gone".into()),
            ended_on_purpose: false,
            hook: None,
            osc7501: None,
            heuristic: None,
            now_ms: now,
        });
        assert_eq!(
            interrupted_process_gone,
            ResolvedActivity {
                state: ActivityState::Failed,
                source: StatusSource::Heuristic,
            }
        );

        let interrupted_hook = resolve(&ResolveInput {
            lifecycle: Status::Interrupted,
            end_reason: Some("other".into()),
            ended_on_purpose: false,
            hook: None,
            osc7501: None,
            heuristic: None,
            now_ms: now,
        });
        assert_eq!(
            interrupted_hook,
            ResolvedActivity {
                state: ActivityState::Failed,
                source: StatusSource::Hook,
            }
        );
    }

    #[test]
    fn stale_hook_working_yields_to_osc_and_heuristic() {
        let now = 2_000_000;

        // Just below threshold (119_999 ms): stays Working (Hook).
        let fresh = resolve(&ResolveInput {
            lifecycle: Status::Running,
            end_reason: None,
            ended_on_purpose: false,
            hook: Some(HookSignal::Working {
                updated_at_ms: now - (STALE_HOOK_WORKING_MS - 1),
            }),
            osc7501: Some(OscSignal {
                state: ActivityState::Idle,
                updated_at_ms: now - 10,
            }),
            heuristic: Some(ActivityState::Idle),
            now_ms: now,
        });
        assert_eq!(
            fresh,
            ResolvedActivity {
                state: ActivityState::Working,
                source: StatusSource::Hook,
            }
        );

        // At threshold (120_000 ms): yields to newer fresh Osc7501::Idle.
        let hook_ts = now - STALE_HOOK_WORKING_MS;
        let stale_osc = resolve(&ResolveInput {
            lifecycle: Status::Running,
            end_reason: None,
            ended_on_purpose: false,
            hook: Some(HookSignal::Working {
                updated_at_ms: hook_ts,
            }),
            osc7501: Some(OscSignal {
                state: ActivityState::Idle,
                updated_at_ms: hook_ts + 1,
            }),
            heuristic: Some(ActivityState::Working),
            now_ms: now,
        });
        assert_eq!(
            stale_osc,
            ResolvedActivity {
                state: ActivityState::Idle,
                source: StatusSource::Osc7501,
            }
        );

        // Stale Hook::Working with older OSC ignores OSC and uses Heuristic::Idle.
        let stale_heur_idle = resolve(&ResolveInput {
            lifecycle: Status::Running,
            end_reason: None,
            ended_on_purpose: false,
            hook: Some(HookSignal::Working {
                updated_at_ms: hook_ts,
            }),
            osc7501: Some(OscSignal {
                state: ActivityState::Working,
                updated_at_ms: hook_ts,
            }),
            heuristic: Some(ActivityState::Idle),
            now_ms: now,
        });
        assert_eq!(
            stale_heur_idle,
            ResolvedActivity {
                state: ActivityState::Idle,
                source: StatusSource::Heuristic,
            }
        );

        // Stale Hook::Working with Heuristic::Failed.
        let stale_heur_failed = resolve(&ResolveInput {
            lifecycle: Status::Running,
            end_reason: None,
            ended_on_purpose: false,
            hook: Some(HookSignal::Working {
                updated_at_ms: hook_ts,
            }),
            osc7501: None,
            heuristic: Some(ActivityState::Failed),
            now_ms: now,
        });
        assert_eq!(
            stale_heur_failed,
            ResolvedActivity {
                state: ActivityState::Failed,
                source: StatusSource::Heuristic,
            }
        );

        // Stale Hook::Working with no contradicting evidence conservatively stays Working (Hook).
        let stale_no_evidence = resolve(&ResolveInput {
            lifecycle: Status::Running,
            end_reason: None,
            ended_on_purpose: false,
            hook: Some(HookSignal::Working {
                updated_at_ms: hook_ts,
            }),
            osc7501: None,
            heuristic: None,
            now_ms: now,
        });
        assert_eq!(
            stale_no_evidence,
            ResolvedActivity {
                state: ActivityState::Working,
                source: StatusSource::Hook,
            }
        );
    }

    #[test]
    fn heuristic_from_transcript_reuses_latest_activity() {
        let dir = tempfile::tempdir().unwrap();

        // Claude tool_use -> Working.
        let claude_tool = dir.path().join("claude_tool.jsonl");
        std::fs::write(
            &claude_tool,
            concat!(
                r#"{"type":"user","message":{"role":"user","content":"run tests"}}"#,
                "\n",
                r#"{"type":"assistant","message":{"role":"assistant","stop_reason":"tool_use","content":[{"type":"tool_use","name":"Bash"}]}}"#,
                "\n",
            ),
        )
        .unwrap();
        assert_eq!(
            heuristic_from_transcript(&claude_tool),
            Some(ActivityState::Working)
        );

        // Claude turn_duration -> Idle.
        let claude_done = dir.path().join("claude_done.jsonl");
        std::fs::write(
            &claude_done,
            concat!(
                r#"{"type":"assistant","message":{"role":"assistant","stop_reason":"end_turn","content":[{"type":"text","text":"ok"}]}}"#,
                "\n",
                r#"{"type":"system","subtype":"turn_duration","durationMs":420}"#,
                "\n",
            ),
        )
        .unwrap();
        assert_eq!(
            heuristic_from_transcript(&claude_done),
            Some(ActivityState::Idle)
        );

        // Claude API error -> Failed.
        let claude_err = dir.path().join("claude_err.jsonl");
        std::fs::write(
            &claude_err,
            r#"{"type":"assistant","isApiErrorMessage":true,"message":{"content":[{"type":"text","text":"429 rate limit"}]}}"#,
        )
        .unwrap();
        assert_eq!(
            heuristic_from_transcript(&claude_err),
            Some(ActivityState::Failed)
        );

        // AGY PLANNER_RESPONSE RUNNING -> Working.
        let agy_run = dir.path().join("agy_run.jsonl");
        std::fs::write(
            &agy_run,
            r#"{"type":"PLANNER_RESPONSE","status":"RUNNING","tool_calls":[{"name":"run_command"}]}"#,
        )
        .unwrap();
        assert_eq!(
            heuristic_from_transcript(&agy_run),
            Some(ActivityState::Working)
        );

        // AGY PLANNER_RESPONSE DONE (no pending tool_calls) -> Idle.
        let agy_done = dir.path().join("agy_done.jsonl");
        std::fs::write(&agy_done, r#"{"type":"PLANNER_RESPONSE","status":"DONE"}"#).unwrap();
        assert_eq!(
            heuristic_from_transcript(&agy_done),
            Some(ActivityState::Idle)
        );

        // AGY ERROR_MESSAGE -> Failed.
        let agy_err = dir.path().join("agy_err.jsonl");
        std::fs::write(
            &agy_err,
            r#"{"type":"ERROR_MESSAGE","error":"upstream timeout"}"#,
        )
        .unwrap();
        assert_eq!(
            heuristic_from_transcript(&agy_err),
            Some(ActivityState::Failed)
        );
    }

    #[test]
    fn resolved_activity_json_omits_reason_unless_blocked() {
        for (state, want_state) in [
            (ActivityState::Idle, "idle"),
            (ActivityState::Working, "working"),
            (ActivityState::Done, "done"),
            (ActivityState::Failed, "failed"),
        ] {
            let val = serde_json::to_value(ResolvedActivity {
                state,
                source: StatusSource::Hook,
            })
            .unwrap();
            let obj = val.as_object().unwrap();
            assert_eq!(obj.len(), 2, "unexpected keys in {val}");
            assert_eq!(obj.get("state").and_then(|v| v.as_str()), Some(want_state));
            assert_eq!(obj.get("source").and_then(|v| v.as_str()), Some("hook"));
            assert!(!obj.contains_key("reason"));
        }

        for (reason, want_reason) in [
            (AttentionReason::Permission, "permission"),
            (AttentionReason::Question, "question"),
            (AttentionReason::Input, "input"),
        ] {
            let val = serde_json::to_value(ResolvedActivity {
                state: ActivityState::Blocked(reason),
                source: StatusSource::Osc7501,
            })
            .unwrap();
            let obj = val.as_object().unwrap();
            assert_eq!(obj.len(), 3, "unexpected keys in {val}");
            assert_eq!(obj.get("state").and_then(|v| v.as_str()), Some("blocked"));
            assert_eq!(
                obj.get("reason").and_then(|v| v.as_str()),
                Some(want_reason)
            );
            assert_eq!(obj.get("source").and_then(|v| v.as_str()), Some("osc7501"));
            // Roundtrip Deserialize check.
            let back: ResolvedActivity = serde_json::from_value(val).unwrap();
            assert_eq!(
                back,
                ResolvedActivity {
                    state: ActivityState::Blocked(reason),
                    source: StatusSource::Osc7501,
                }
            );
        }
    }

    #[test]
    fn resolve_slot_and_needs_heuristic_behavior() {
        let now = 500_000;
        let mut s = test_slot(Status::Running);
        s.transcript_path = Some("/tmp/fake-transcript.jsonl".into());
        s.last_active_at_ms = now - 10_000;

        // Non-running never needs heuristic.
        assert!(!needs_heuristic(&s, Status::Closed, now));
        assert!(!needs_heuristic(&s, Status::Interrupted, now));

        // Fresh Hook::Working short-circuits heuristic disk read.
        s.busy = true;
        assert!(!needs_heuristic(&s, Status::Running, now));

        // Stale Hook::Working needs heuristic unless newer fresh OSC exists.
        s.last_active_at_ms = now - STALE_HOOK_WORKING_MS;
        assert!(needs_heuristic(&s, Status::Running, now));
        s.osc_state = Some("idle".into());
        s.osc_updated_at_ms = Some(now - 5_000);
        assert!(!needs_heuristic(&s, Status::Running, now));

        // Hook::Blocked short-circuits heuristic even with unknown attention string (mapped to Input).
        s.osc_state = None;
        s.osc_updated_at_ms = None;
        s.attention = Some("custom_prompt".into());
        assert!(!needs_heuristic(&s, Status::Running, now));
        let resolved = resolve_slot(&s, Status::Running, Some(ActivityState::Idle), now);
        assert_eq!(
            resolved,
            ResolvedActivity {
                state: ActivityState::Blocked(AttentionReason::Input),
                source: StatusSource::Hook,
            }
        );

        // Unhooked adopt slot (!busy, no attention, no OSC) lets active heuristic Working show through.
        s.attention = None;
        s.busy = false;
        s.last_active_at_ms = now - 10_000;
        assert!(needs_heuristic(&s, Status::Running, now));
        let resolved = resolve_slot(&s, Status::Running, Some(ActivityState::Working), now);
        assert_eq!(
            resolved,
            ResolvedActivity {
                state: ActivityState::Working,
                source: StatusSource::Heuristic,
            }
        );
    }

    #[test]
    fn resolve_slot_does_not_revive_superseded_osc_when_heuristic_returns_failed_or_working() {
        // t=1500 OSC working -> t=2000 Stop (busy=false, last_active_at=2000) -> t=2500 heuristic=Failed.
        // Older or equal-timestamp OSC must never be revived when hook becomes None.
        for osc_ts in [1_500, 2_000] {
            let mut s = test_slot(Status::Running);
            s.transcript_path = Some("/tmp/fake-transcript.jsonl".into());
            s.busy = false;
            s.attention = None;
            s.last_active_at_ms = 2_000;
            s.osc_state = Some("working".into());
            s.osc_updated_at_ms = Some(osc_ts);

            assert!(needs_heuristic(&s, Status::Running, 2_500));

            let resolved_failed =
                resolve_slot(&s, Status::Running, Some(ActivityState::Failed), 2_500);
            assert_eq!(
                resolved_failed,
                ResolvedActivity {
                    state: ActivityState::Failed,
                    source: StatusSource::Heuristic,
                },
                "superseded OSC at t={osc_ts} must not override Failed heuristic"
            );

            let resolved_working =
                resolve_slot(&s, Status::Running, Some(ActivityState::Working), 2_500);
            assert_eq!(
                resolved_working,
                ResolvedActivity {
                    state: ActivityState::Working,
                    source: StatusSource::Heuristic,
                },
                "superseded OSC at t={osc_ts} must not claim Osc7501 source over Working heuristic"
            );
        }

        // Conversely, a strictly newer fresh OSC (t=2100 > last_active_at=2000) still wins.
        let mut s = test_slot(Status::Running);
        s.transcript_path = Some("/tmp/fake-transcript.jsonl".into());
        s.busy = false;
        s.attention = None;
        s.last_active_at_ms = 2_000;
        s.osc_state = Some("working".into());
        s.osc_updated_at_ms = Some(2_100);
        assert!(!needs_heuristic(&s, Status::Running, 2_500));
        let resolved_newer = resolve_slot(&s, Status::Running, Some(ActivityState::Failed), 2_500);
        assert_eq!(
            resolved_newer,
            ResolvedActivity {
                state: ActivityState::Working,
                source: StatusSource::Osc7501,
            }
        );
    }

    #[test]
    fn is_fresh_osc_enforces_future_skew_and_saturation_bounds() {
        let now = 10_000_000;

        // Past freshness boundary.
        assert!(is_fresh_osc(now, now));
        assert!(is_fresh_osc(now - OSC7501_MAX_AGE_MS, now));
        assert!(!is_fresh_osc(now - OSC7501_MAX_AGE_MS - 1, now));

        // Tolerated small forward skew (cross-process jitter) vs rejected excess future timestamp.
        assert!(is_fresh_osc(now + 500, now));
        assert!(is_fresh_osc(now + OSC7501_MAX_FUTURE_SKEW_MS, now));
        assert!(!is_fresh_osc(now + OSC7501_MAX_FUTURE_SKEW_MS + 1, now));
        assert!(!is_fresh_osc(now + 3_600_000, now)); // now + 1h

        // Large backward clock jump (wall clock moved back by 2 minutes after OSC write).
        let osc_before_rollback = 10_200_000;
        let now_after_rollback = osc_before_rollback - 120_000;
        assert!(!is_fresh_osc(osc_before_rollback, now_after_rollback));

        // i64::MIN / i64::MAX saturation boundaries must never panic or spuriously accept.
        assert!(!is_fresh_osc(i64::MAX, now));
        assert!(!is_fresh_osc(i64::MIN, now));
        assert!(!is_fresh_osc(i64::MAX, i64::MIN));
        assert!(!is_fresh_osc(i64::MIN, i64::MAX));
        assert!(is_fresh_osc(i64::MAX, i64::MAX));
        assert!(is_fresh_osc(i64::MIN, i64::MIN));
        assert!(is_fresh_osc(i64::MAX - OSC7501_MAX_AGE_MS, i64::MAX));
        assert!(!is_fresh_osc(i64::MAX - OSC7501_MAX_AGE_MS - 1, i64::MAX));
        assert!(is_fresh_osc(
            i64::MIN + OSC7501_MAX_FUTURE_SKEW_MS,
            i64::MIN
        ));
        assert!(!is_fresh_osc(
            i64::MIN + OSC7501_MAX_FUTURE_SKEW_MS + 1,
            i64::MIN
        ));

        // End-to-end through resolve() and needs_heuristic(): far-future OSC (+1h) cannot pin state.
        let far_future = resolve(&ResolveInput {
            lifecycle: Status::Running,
            end_reason: None,
            ended_on_purpose: false,
            hook: Some(HookSignal::Idle {
                updated_at_ms: now - 5_000,
            }),
            osc7501: Some(OscSignal {
                state: ActivityState::Working,
                updated_at_ms: now + 3_600_000,
            }),
            heuristic: Some(ActivityState::Idle),
            now_ms: now,
        });
        assert_eq!(
            far_future,
            ResolvedActivity {
                state: ActivityState::Idle,
                source: StatusSource::Hook,
            }
        );

        let extreme_max = resolve(&ResolveInput {
            lifecycle: Status::Running,
            end_reason: None,
            ended_on_purpose: false,
            hook: None,
            osc7501: Some(OscSignal {
                state: ActivityState::Working,
                updated_at_ms: i64::MAX,
            }),
            heuristic: Some(ActivityState::Failed),
            now_ms: now,
        });
        assert_eq!(
            extreme_max,
            ResolvedActivity {
                state: ActivityState::Failed,
                source: StatusSource::Heuristic,
            }
        );

        let mut s = test_slot(Status::Running);
        s.transcript_path = Some("/tmp/fake-transcript.jsonl".into());
        s.busy = false;
        s.last_active_at_ms = now - 5_000;
        s.osc_state = Some("working".into());
        // Within skew tolerance: fresh OSC suppresses heuristic read.
        s.osc_updated_at_ms = Some(now + OSC7501_MAX_FUTURE_SKEW_MS);
        assert!(!needs_heuristic(&s, Status::Running, now));
        // Beyond skew tolerance (+1h): rejected, so heuristic read is still needed.
        s.osc_updated_at_ms = Some(now + 3_600_000);
        assert!(needs_heuristic(&s, Status::Running, now));
        // Clock rollback leaving OSC 2 min ahead of now: rejected, falls back to Hook::Idle / Heuristic.
        s.last_active_at_ms = now_after_rollback - 5_000;
        s.osc_updated_at_ms = Some(osc_before_rollback);
        assert!(needs_heuristic(&s, Status::Running, now_after_rollback));
        assert_eq!(
            resolve_slot(
                &s,
                Status::Running,
                Some(ActivityState::Idle),
                now_after_rollback
            ),
            ResolvedActivity {
                state: ActivityState::Idle,
                source: StatusSource::Hook,
            }
        );
    }
}
