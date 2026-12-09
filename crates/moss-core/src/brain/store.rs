//! Persona (`roles/`, `decisions/`) and layered memory (`journal/`, `threads/`, `memory/`) storage.

use std::path::{Path, PathBuf};

use anyhow::{bail, Result};

use crate::slot::{now_ms, rfc3339};

use super::scope::{
    effective_scope, parse_frontmatter, scope_for_channel, yaml_scalar, CallerScope, DocScope,
};
use super::{
    read_file_no_follow, validate_channel_id, validate_date, validate_month, validate_root_ts,
    validate_topic, write_file_atomic_no_follow,
};

/// Current UTC date formatted as `YYYY-MM-DD`.
pub fn today_utc() -> String {
    let ts = rfc3339(now_ms());
    ts.get(..10).unwrap_or("1970-01-01").to_string()
}

/// Current UTC month formatted as `YYYY-MM`.
pub fn current_month_utc() -> String {
    let ts = rfc3339(now_ms());
    ts.get(..7).unwrap_or("1970-01").to_string()
}

/// Write or update a channel-specific role profile at `roles/<channel_id>.md`.
///
/// Strips any incoming YAML frontmatter so callers can never inject or override
/// the canonical `scope:` for the channel.
pub fn set_channel_role(home: &Path, channel_id: &str, content: &str) -> Result<PathBuf> {
    let cid = validate_channel_id(channel_id)?;
    let mut body = content.trim();
    loop {
        let (_, next) = parse_frontmatter(body);
        if next.len() == body.len() {
            break;
        }
        body = next.trim();
    }
    if body.is_empty() {
        bail!("channel role content must not be empty");
    }
    let rel = PathBuf::from("roles").join(format!("{cid}.md"));
    let scope = scope_for_channel(cid);
    let now = rfc3339(now_ms());
    let text = format!(
        "---\nscope: {}\ntitle: {}\nupdated_at: {}\n---\n\n{}\n",
        scope.as_str(),
        yaml_scalar(&format!("Role for {cid}")),
        now,
        body
    );
    write_file_atomic_no_follow(home, &rel, &text)
}

/// Read a channel role profile at `roles/<channel_id>.md`, enforcing `caller_scope`.
pub fn get_channel_role(
    home: &Path,
    channel_id: &str,
    caller_scope: &CallerScope,
) -> Result<Option<String>> {
    let cid = validate_channel_id(channel_id)?;
    let rel_str = format!("roles/{cid}.md");
    let rel = Path::new(&rel_str);
    let Some(raw) = read_file_no_follow(home, rel)? else {
        return Ok(None);
    };
    let (fm, _) = parse_frontmatter(&raw);
    let doc_scope = effective_scope(&rel_str, &fm);
    if !caller_scope.allows(&doc_scope) {
        return Ok(None);
    }
    Ok(Some(raw))
}

/// Append a decision/commitment entry to `decisions/YYYY-MM.md` (`owner-private`).
pub fn append_decision(home: &Path, month: Option<&str>, entry: &str) -> Result<PathBuf> {
    let month_str = match month {
        Some(m) => validate_month(m)?.to_string(),
        None => current_month_utc(),
    };
    let entry = entry.trim();
    if entry.is_empty() {
        bail!("decision entry must not be empty");
    }
    let rel = PathBuf::from("decisions").join(format!("{month_str}.md"));
    let now = rfc3339(now_ms());
    let mut text = match read_file_no_follow(home, &rel)? {
        Some(existing) => existing,
        None => format!(
            "---\nscope: owner-private\ntitle: {}\nupdated_at: {}\n---\n\n# Decisions ({})\n\n",
            yaml_scalar(&format!("Decisions ({month_str})")),
            now,
            month_str
        ),
    };
    if !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(&format!("- [{now}] {entry}\n"));
    write_file_atomic_no_follow(home, &rel, &text)
}

/// Append a daily working memory entry to `journal/YYYY-MM-DD.md` (`owner-private`).
pub fn append_journal(home: &Path, date: Option<&str>, entry: &str) -> Result<PathBuf> {
    let date_str = match date {
        Some(d) => validate_date(d)?.to_string(),
        None => today_utc(),
    };
    let entry = entry.trim();
    if entry.is_empty() {
        bail!("journal entry must not be empty");
    }
    let rel = PathBuf::from("journal").join(format!("{date_str}.md"));
    let now = rfc3339(now_ms());
    let mut text = match read_file_no_follow(home, &rel)? {
        Some(existing) => existing,
        None => format!("# Journal ({date_str})\n\n"),
    };
    if !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(&format!("- [{now}] {entry}\n"));
    write_file_atomic_no_follow(home, &rel, &text)
}

/// Append a thread memory entry to `threads/<channel_id>/<root_ts>.md`.
///
/// DM channels (`D...`) are automatically scoped `owner-private`; public/private
/// Slack channels (`C...` / `G...`) are scoped `channel:<channel_id>`.
pub fn append_thread(
    home: &Path,
    channel_id: &str,
    root_ts: &str,
    author: Option<&str>,
    entry: &str,
) -> Result<PathBuf> {
    let cid = validate_channel_id(channel_id)?;
    let rts = validate_root_ts(root_ts)?;
    let entry = entry.trim();
    if entry.is_empty() {
        bail!("thread entry must not be empty");
    }
    let rel = PathBuf::from("threads").join(cid).join(format!("{rts}.md"));
    let scope = scope_for_channel(cid);
    let now = rfc3339(now_ms());
    let mut text = match read_file_no_follow(home, &rel)? {
        Some(existing) => existing,
        None => format!(
            "---\nscope: {}\ntitle: {}\nupdated_at: {}\n---\n\n# Thread {cid}/{rts}\n\n",
            scope.as_str(),
            yaml_scalar(&format!("Thread {cid}/{rts}")),
            now
        ),
    };
    if !text.ends_with('\n') {
        text.push('\n');
    }
    let line = match author.map(str::trim).filter(|a| !a.is_empty()) {
        Some(a) => format!("- [{now}] {a}: {entry}\n"),
        None => format!("- [{now}] {entry}\n"),
    };
    text.push_str(&line);
    write_file_atomic_no_follow(home, &rel, &text)
}

/// Write a long-term distilled memory document to `memory/<topic>.md` with explicit `scope`.
pub fn write_memory(
    home: &Path,
    topic: &str,
    scope: DocScope,
    title: Option<&str>,
    tags: &[String],
    body: &str,
) -> Result<PathBuf> {
    let topic = validate_topic(topic)?;
    let body = body.trim();
    if body.is_empty() {
        bail!("memory body must not be empty");
    }
    let rel = PathBuf::from("memory").join(format!("{topic}.md"));
    let now = rfc3339(now_ms());
    let title_str = title
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .unwrap_or(topic);
    let mut out = String::new();
    out.push_str("---\n");
    out.push_str(&format!("scope: {}\n", scope.as_str()));
    out.push_str(&format!("title: {}\n", yaml_scalar(title_str)));
    if !tags.is_empty() {
        let rendered: Vec<String> = tags
            .iter()
            .map(|t| t.trim())
            .filter(|t| !t.is_empty())
            .map(yaml_scalar)
            .collect();
        if !rendered.is_empty() {
            out.push_str(&format!("tags: [{}]\n", rendered.join(", ")));
        }
    }
    out.push_str(&format!("updated_at: {now}\n"));
    out.push_str("---\n\n");
    if !body.starts_with("# ") {
        out.push_str(&format!("# {title_str}\n\n"));
    }
    out.push_str(body);
    out.push('\n');
    write_file_atomic_no_follow(home, &rel, &out)
}
