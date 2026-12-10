//! Non-destructive management of Antigravity CLI's `~/.gemini/config/hooks.json`.
//!
//! `agy` organises global hooks as a top-level map of named hook groups, so
//! cc-moss owns only the `"cc-moss"` key and preserves every other top-level
//! entry and its key order (`serde_json` is built with `preserve_order`).

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde_json::{json, Map, Value};

use crate::agent::{agy, HookKind};
use crate::settings_json::to_claude_string;

/// Top-level key cc-moss manages inside `~/.gemini/config/hooks.json`.
pub const HOOK_KEY: &str = "cc-moss";

/// Seconds `agy` waits for one cc-moss hook invocation.
pub const HOOK_TIMEOUT_SECS: u64 = 10;

/// Default path to Antigravity's global `hooks.json`.
pub fn hooks_path() -> Option<PathBuf> {
    agy::config_dir().map(|d| d.join("config").join("hooks.json"))
}

/// `agy` event name for an AGY hook kind.
pub fn event_name(kind: HookKind) -> Option<&'static str> {
    match kind {
        HookKind::SessionStart => Some("SessionStart"),
        HookKind::PreInvocation => Some("PreInvocation"),
        HookKind::PostInvocation => Some("PostInvocation"),
        HookKind::PreToolUse => Some("PreToolUse"),
        HookKind::PostToolUse => Some("PostToolUse"),
        HookKind::Stop => Some("Stop"),
        _ => None,
    }
}

/// Matcher string for grouped AGY tool hooks (`PreToolUse` / `PostToolUse`).
fn matcher(kind: HookKind) -> Option<&'static str> {
    match kind {
        HookKind::PreToolUse => Some(agy::ASK_TOOL),
        HookKind::PostToolUse => Some("*"),
        _ => None,
    }
}

/// Shell command written into `hooks.json` for `kind`.
///
/// Guarded with `[ -x … ] && … || true` so an uninstalled or upgraded binary
/// never turns into a hook error on every prompt.
pub fn hook_command(exe: &str, kind: HookKind) -> String {
    let exe = shell_quote(exe);
    format!(
        "[ -x {exe} ] && {exe} hook --agent agy {} || true",
        kind.cli_name()
    )
}

fn shell_quote(s: &str) -> String {
    let plain = !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "/._-+@%,:=".contains(c));
    if plain {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
}

fn shell_unquote(word: &str) -> Option<String> {
    let mut out = String::new();
    let mut chars = word.chars();
    while let Some(c) = chars.next() {
        match c {
            '\'' => loop {
                match chars.next()? {
                    '\'' => break,
                    c => out.push(c),
                }
            },
            '"' => loop {
                match chars.next()? {
                    '"' => break,
                    '\\' => out.push(chars.next()?),
                    '$' | '`' => return None,
                    c => out.push(c),
                }
            },
            '\\' => out.push(chars.next()?),
            c if c.is_whitespace() || ";&|<>()$`*?[]#~{}!".contains(c) => return None,
            c => out.push(c),
        }
    }
    (!out.is_empty()).then_some(out)
}

fn parse_command(command: &str) -> Option<(String, HookKind)> {
    let guarded = command
        .strip_prefix("[ -x ")
        .and_then(|rest| rest.strip_suffix(" || true"));
    HookKind::AGY.into_iter().find_map(|kind| {
        let tail = format!(" hook --agent agy {}", kind.cli_name());
        let word = match guarded {
            Some(rest) => {
                let both = rest.strip_suffix(&tail)?;
                let n = both.len().checked_sub(6)? / 2;
                let (tested, run) = (both.get(..n)?, both.get(n + 6..)?);
                if both.get(n..n + 6)? != " ] && " || tested != run {
                    return None;
                }
                run
            }
            None => command.strip_suffix(&tail)?,
        };
        let path = shell_unquote(word)?;
        (path == "cc-moss" || path.ends_with("/cc-moss") || path.ends_with("/cc-moss-cli"))
            .then_some((path, kind))
    })
}

/// Whether one hook handler object (`{"type": "command", "command": ...}`) was
/// written by cc-moss for `agy`.
pub fn is_ours(hook: &Value) -> bool {
    hook_binary(hook).is_some()
}

fn hook_binary(hook: &Value) -> Option<String> {
    parse_command(hook.get("command")?.as_str()?).map(|(path, _)| path)
}

fn handler_value(exe: &str, kind: HookKind) -> Value {
    json!({
        "type": "command",
        "command": hook_command(exe, kind),
        "timeout": HOOK_TIMEOUT_SECS,
    })
}

fn build_group(exe: &str) -> Value {
    let mut group = Map::new();
    group.insert("enabled".into(), Value::Bool(true));
    for kind in HookKind::AGY {
        let event = event_name(kind).expect("HookKind::AGY has event names");
        let handler = handler_value(exe, kind);
        let value = match matcher(kind) {
            Some(m) => json!([{ "matcher": m, "hooks": [handler] }]),
            None => json!([handler]),
        };
        group.insert(event.into(), value);
    }
    Value::Object(group)
}

/// Install or update the `"cc-moss"` top-level hook entry, leaving all other
/// top-level entries untouched and preserving key order.
pub fn install(doc: &Value, exe: &str) -> Result<Value> {
    let mut doc = doc.clone();
    let root = doc
        .as_object_mut()
        .context("hooks.json: top level is not an object")?;
    root.insert(HOOK_KEY.into(), build_group(exe));
    Ok(doc)
}

/// Remove only the `"cc-moss"` top-level entry, leaving all other entries
/// untouched and preserving key order.
pub fn uninstall(doc: &Value) -> Result<Value> {
    let mut doc = doc.clone();
    let root = doc
        .as_object_mut()
        .context("hooks.json: top level is not an object")?;
    root.shift_remove(HOOK_KEY);
    Ok(doc)
}

/// AGY hooks in [`HookKind::AGY`] order that are missing or misconfigured under
/// `"cc-moss"`.
pub fn missing_hooks(doc: &Value) -> Vec<HookKind> {
    let Some(group) = doc.get(HOOK_KEY).and_then(Value::as_object) else {
        return HookKind::AGY.to_vec();
    };
    if group.get("enabled").and_then(Value::as_bool) != Some(true) {
        return HookKind::AGY.to_vec();
    }
    HookKind::AGY
        .into_iter()
        .filter(|&kind| !has_hook(group, kind))
        .collect()
}

fn has_hook(group: &Map<String, Value>, kind: HookKind) -> bool {
    let Some(event) = event_name(kind) else {
        return false;
    };
    let Some(entries) = group.get(event).and_then(Value::as_array) else {
        return false;
    };
    match matcher(kind) {
        Some(expected_matcher) => entries.iter().any(|item| {
            item.get("matcher").and_then(Value::as_str) == Some(expected_matcher)
                && item
                    .get("hooks")
                    .and_then(Value::as_array)
                    .is_some_and(|hooks| {
                        hooks.iter().any(|h| {
                            h.get("command")
                                .and_then(Value::as_str)
                                .and_then(parse_command)
                                .is_some_and(|(_, k)| k == kind)
                        })
                    })
        }),
        None => entries.iter().any(|h| {
            h.get("command")
                .and_then(Value::as_str)
                .and_then(parse_command)
                .is_some_and(|(_, k)| k == kind)
        }),
    }
}

/// Binary paths referenced by cc-moss's `"cc-moss"` entry in `doc`, in file order.
pub fn hook_binaries(doc: &Value) -> Vec<String> {
    let Some(group) = doc.get(HOOK_KEY).and_then(Value::as_object) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for value in group.values() {
        let Some(entries) = value.as_array() else {
            continue;
        };
        for item in entries {
            if let Some(bin) = hook_binary(item) {
                out.push(bin);
            } else if let Some(inner) = item.get("hooks").and_then(Value::as_array) {
                for h in inner {
                    if let Some(bin) = hook_binary(h) {
                        out.push(bin);
                    }
                }
            }
        }
    }
    out
}

/// Atomically install or update cc-moss hooks in `path`. Returns `true` if the
/// file was created or changed.
pub fn install_file(path: &Path, exe: &str) -> Result<bool> {
    let before = match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str::<Value>(&text)
            .with_context(|| format!("parse {}", path.display()))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Value::Object(Map::new()),
        Err(e) => return Err(e).with_context(|| format!("read {}", path.display())),
    };
    let after = install(&before, exe)?;
    if after == before && path.exists() {
        return Ok(false);
    }
    write_atomic(path, &to_claude_string(&after))?;
    Ok(true)
}

/// Atomically remove cc-moss hooks from `path`. Returns `true` if the file was
/// changed.
pub fn uninstall_file(path: &Path) -> Result<bool> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e).with_context(|| format!("read {}", path.display())),
    };
    let before: Value =
        serde_json::from_str(&text).with_context(|| format!("parse {}", path.display()))?;
    let after = uninstall(&before)?;
    if after == before {
        return Ok(false);
    }
    write_atomic(path, &to_claude_string(&after))?;
    Ok(true)
}

fn write_atomic(path: &Path, contents: &str) -> Result<()> {
    let parent = path
        .parent()
        .with_context(|| format!("no parent dir for {}", path.display()))?;
    std::fs::create_dir_all(parent).with_context(|| format!("create dir {}", parent.display()))?;
    let tmp = parent.join(format!(
        ".hooks.json.cc-moss-{}-{}.tmp",
        std::process::id(),
        ulid::Ulid::generate()
    ));
    std::fs::write(&tmp, contents).with_context(|| format!("write {}", tmp.display()))?;
    std::fs::rename(&tmp, path).with_context(|| format!("replace {}", path.display()))?;
    Ok(())
}
